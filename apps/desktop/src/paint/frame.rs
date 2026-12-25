//! Template frame, swimlanes, rotated vertical lane headers, logo cache, and Visio-style
//! lane selection/container overlays.

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex};

use flow_core::{
    FRAME_STROKE, Flow, FlowLogo, Frame, LANE_FONT, LANE_FONT_SIZE, Point, Rect, Template,
    compute_header_metrics, decode_logo_png_base64, fit_lane_header_lines, logo_fit_rect_scaled,
};
use rune::{Align, Path, Pixels, SurfaceFit, el, text};

use super::{
    CanvasOut, LocalRect, color_frame_line, color_ink, color_lane_divider, rect_to_screen,
    to_screen,
};
use crate::camera::Camera;
use crate::canvas_geom::header_text_rects;
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, CONTAINER_ACTIVE, DISABLED_FOREGROUND,
    LANE_INSERT, LANE_SELECTED, PRIMARY, SLIDER_TRACK, UI_FONT_FAMILY, WEIGHT_BOLD, WEIGHT_MEDIUM,
    WEIGHT_NORMAL, diagram_text_style, rgb, rgba,
};

/// Maximum cached GPU [`Pixels`] logo textures kept per window.
pub(crate) const MAX_LOGO_CACHE_ENTRIES: usize = 8;

/// Small bounded LRU cache that returns evicted values so callers can bound memory cleanly.
#[derive(Debug)]
pub(crate) struct BoundedLru<K, V> {
    capacity: usize,
    entries: Vec<(K, V)>,
}

impl<K, V> BoundedLru<K, V> {
    pub(crate) fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            entries: Vec::with_capacity(cap),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Look up by predicate; on hit, promote the entry to most-recently-used and return a clone.
    pub(crate) fn get_cloned(&mut self, mut matches: impl FnMut(&K) -> bool) -> Option<V>
    where
        V: Clone,
    {
        let idx = self.entries.iter().position(|(k, _)| matches(k))?;
        let last = self.entries.len() - 1;
        if idx != last {
            let entry = self.entries.remove(idx);
            self.entries.push(entry);
        }
        self.entries.last().map(|(_, v)| v.clone())
    }

    /// Insert `(key, value)` as most-recently-used, returning any evicted least-recently-used value.
    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<V> {
        let evicted = if self.entries.len() >= self.capacity {
            Some(self.entries.remove(0).1)
        } else {
            None
        };
        self.entries.push((key, value));
        evicted
    }
}

/// Per-window bounded [`Pixels`] texture cache for custom PNG logos.
#[derive(Clone)]
pub(crate) struct LogoImageCache {
    inner: Arc<Mutex<BoundedLru<Arc<str>, Pixels>>>,
}

impl Default for LogoImageCache {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(BoundedLru::new(MAX_LOGO_CACHE_ENTRIES))),
        }
    }
}

impl LogoImageCache {
    fn get_or_insert(&self, data_base64: &Arc<str>) -> Option<Pixels> {
        if let Ok(mut guard) = self.inner.lock()
            && let Some(hit) = guard.get_cloned(|k| Arc::ptr_eq(k, data_base64) || k == data_base64)
        {
            return Some(hit);
        }

        let (png_bytes, _, _) = decode_logo_png_base64(data_base64)?;
        let decoded =
            image::load_from_memory_with_format(&png_bytes, image::ImageFormat::Png).ok()?;
        let rgba8 = decoded.into_rgba8();
        let pixels = Pixels::from_rgba(rgba8.width(), rgba8.height(), rgba8.into_raw());

        if let Ok(mut guard) = self.inner.lock() {
            if let Some(hit) = guard.get_cloned(|k| Arc::ptr_eq(k, data_base64) || k == data_base64)
            {
                return Some(hit);
            }
            let _ = guard.insert(Arc::clone(data_base64), pixels.clone());
        }
        Some(pixels)
    }
}

/// Quantize a world-space lane header extent to coarse buckets so continuous lane-height drags
/// stay deterministic and cache-friendly.
pub(crate) fn quantize_lane_header_extent(raw: f64, step: f64, min_val: f64, max_val: f64) -> f32 {
    if !raw.is_finite() {
        return min_val as f32;
    }
    let clamped = raw.clamp(min_val, max_val);
    let snapped = (clamped / step).ceil() * step;
    snapped.clamp(min_val, max_val) as f32
}

/// Canonical zoom-independent specification for a vertical lane header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaneHeaderSvgSpec {
    pub width: u32,
    pub height: u32,
    pub font_size_centipt: u32,
    pub cache_key: String,
}

pub(crate) fn lane_header_svg_spec(
    name: &str,
    font: &str,
    base_font_size: f64,
    bold: bool,
    header_world_w: f64,
    header_world_h: f64,
) -> LaneHeaderSvgSpec {
    let canon_w = quantize_lane_header_extent(header_world_h - 12.0, 32.0, 32.0, 2048.0) as u32;
    let canon_h = quantize_lane_header_extent(header_world_w - 8.0, 8.0, 16.0, 256.0) as u32;
    let clamped_font = if base_font_size.is_finite() {
        base_font_size.clamp(6.0, 96.0)
    } else {
        LANE_FONT_SIZE
    };
    let font_size_centipt = (clamped_font * 100.0).round() as u32;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    font.hash(&mut hasher);
    font_size_centipt.hash(&mut hasher);
    bold.hash(&mut hasher);
    canon_w.hash(&mut hasher);
    canon_h.hash(&mut hasher);
    LaneHeaderSvgSpec {
        width: canon_w,
        height: canon_h,
        font_size_centipt,
        cache_key: format!("lane-hdr-{:x}", hasher.finish()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_frame(
    camera: Camera,
    flow: &Flow,
    frame: &Frame,
    template: &Template,
    logo_cache: &LogoImageCache,
    editing_lane: Option<&str>,
    editing_field: Option<&str>,
    selected_header_field: Option<&str>,
    hovered_logo: bool,
    out: &mut CanvasOut,
) {
    let stroke_w = ((FRAME_STROKE * camera.zoom).max(1.0)) as f32;
    let outer_rect = Rect::new(0.0, 0.0, frame.width, frame.height);
    let outer = rect_to_screen(camera, outer_rect);
    out.stroke_rect(outer, stroke_w, color_frame_line());

    // Header band bottom rule & vertical logo divider
    let title_box = rect_to_screen(camera, frame.title);
    out.stroke_rect(title_box, stroke_w, color_frame_line());

    let logo_box = rect_to_screen(camera, frame.logo);
    out.stroke_rect(logo_box, stroke_w, color_frame_line());

    // Top-left logo box (custom PNG or subtle dashed "Add logo" placeholder cue)
    if let Some(FlowLogo::Png {
        width,
        height,
        ref data_base64,
    }) = flow.logo
    {
        if let Some(pixels) = logo_cache.get_or_insert(data_base64) {
            let fit_world = logo_fit_rect_scaled(
                frame.logo,
                f64::from(width),
                f64::from(height),
                flow.effective_logo_scale(),
            );
            let fit = rect_to_screen(camera, fit_world);
            out.overlays.push(
                el().absolute(fit.x, fit.y)
                    .size(fit.w, fit.h)
                    .pixels_fit(&pixels, SurfaceFit::Fit),
            );
        }
        if hovered_logo {
            out.fill_stroke_rounded_rect(
                logo_box,
                3.0,
                rgba((PRIMARY << 8) | 0x10),
                1.2,
                rgb(PRIMARY),
            );
        }
    } else if logo_box.w >= 28.0 && logo_box.h >= 18.0 {
        let inset = 4.0_f32.min(logo_box.w * 0.12).min(logo_box.h * 0.14);
        let cue = LocalRect::new(
            logo_box.x + inset,
            logo_box.y + inset,
            (logo_box.w - inset * 2.0).max(8.0),
            (logo_box.h - inset * 2.0).max(8.0),
        );
        let cue_path = Path::new()
            .move_to([cue.x, cue.y])
            .line_to([cue.x + cue.w, cue.y])
            .line_to([cue.x + cue.w, cue.y + cue.h])
            .line_to([cue.x, cue.y + cue.h])
            .close();
        if hovered_logo {
            out.fill_rounded_rect(cue, 3.0, rgb(ACCENT));
        }
        out.stroke_path_dashed(
            &cue_path,
            1.0,
            &[4.0, 3.0],
            rgb(if hovered_logo { ACCENT_BORDER } else { BORDER }),
        );
        if cue.w >= 34.0 && cue.h >= 14.0 {
            let label = if cue.w >= 54.0 { "Add logo" } else { "Logo" };
            out.push_text(
                cue,
                label,
                UI_FONT_FAMILY,
                (10.0 * camera.zoom as f32).clamp(8.5, 11.5),
                WEIGHT_MEDIUM,
                rgb(if hovered_logo {
                    ACCENT_FOREGROUND
                } else {
                    DISABLED_FOREGROUND
                }),
                Align::Center,
            );
        }
    }

    // Header Title & Code (wrapped identically to Visio/draw.io/PDF via compute_header_metrics)
    let header_metrics = compute_header_metrics(flow, frame.width, None);
    let (title_world, code_world) = header_text_rects(frame);
    let title_rect = rect_to_screen(camera, title_world);
    let code_rect = rect_to_screen(camera, code_world);
    if selected_header_field == Some(template.title_field)
        && editing_field != Some(template.title_field)
    {
        let pad = 3.0_f32;
        out.fill_stroke_rounded_rect(
            LocalRect::new(
                title_rect.x - pad,
                title_rect.y - pad,
                title_rect.w + pad * 2.0,
                title_rect.h + pad * 2.0,
            ),
            3.0,
            rgba((PRIMARY << 8) | 0x10),
            1.2,
            rgb(PRIMARY),
        );
    }
    if editing_field != Some(template.title_field) {
        let title_empty = header_metrics.title_lines.is_empty();
        let display = if title_empty {
            "Click to add title".to_owned()
        } else {
            header_metrics.title_lines.join("\n")
        };
        let color = if title_empty {
            rgb(SLIDER_TRACK)
        } else {
            color_ink()
        };
        out.push_text(
            title_rect,
            &display,
            flow.effective_title_font(),
            (flow.effective_title_font_size() * camera.zoom) as f32,
            if flow.effective_title_bold() {
                WEIGHT_BOLD
            } else {
                WEIGHT_NORMAL
            },
            color,
            Align::Center,
        );
    }

    if selected_header_field == Some(template.code_field)
        && editing_field != Some(template.code_field)
    {
        let pad = 3.0_f32;
        out.fill_stroke_rounded_rect(
            LocalRect::new(
                code_rect.x - pad,
                code_rect.y - pad,
                code_rect.w + pad * 2.0,
                code_rect.h + pad * 2.0,
            ),
            3.0,
            rgba((PRIMARY << 8) | 0x10),
            1.2,
            rgb(PRIMARY),
        );
    }
    if editing_field != Some(template.code_field) {
        let code_empty = header_metrics.code_lines.is_empty();
        let display = if code_empty {
            "Code".to_owned()
        } else {
            header_metrics.code_lines.join("\n")
        };
        let color = if code_empty {
            rgb(SLIDER_TRACK)
        } else {
            color_ink()
        };
        out.push_text(
            code_rect,
            &display,
            flow.effective_code_font(),
            (flow.effective_code_font_size() * camera.zoom) as f32,
            if flow.effective_code_bold() {
                WEIGHT_BOLD
            } else {
                WEIGHT_NORMAL
            },
            color,
            Align::End,
        );
    }

    // Swimlanes and vertical lane headers
    let divider_w = ((1.0 * camera.zoom).max(1.0)) as f32;
    for (idx, lane_box) in frame.lanes.iter().enumerate() {
        let hdr = rect_to_screen(camera, lane_box.header);
        let full = rect_to_screen(camera, lane_box.rect);
        if idx > 0 {
            out.line(
                [full.x, full.y],
                [full.x + full.w, full.y],
                divider_w,
                color_lane_divider(),
            );
        }
        out.line(
            [hdr.x + hdr.w, hdr.y],
            [hdr.x + hdr.w, hdr.y + hdr.h],
            divider_w,
            color_lane_divider(),
        );

        if editing_lane != Some(lane_box.id.as_str()) {
            let lane_model = flow.lanes.iter().find(|l| l.id == lane_box.id);
            let font_family = lane_model.map_or(LANE_FONT, flow_core::Lane::effective_font);
            let base_font_size =
                lane_model.map_or(LANE_FONT_SIZE, flow_core::Lane::effective_font_size);
            let bold = lane_model.is_none_or(flow_core::Lane::effective_bold);
            let (lines, fitted_font_size) = fit_lane_header_lines(
                &lane_box.name,
                lane_box.header.width,
                lane_box.header.height,
                base_font_size,
                bold,
            );
            let screen_font_size = (fitted_font_size * camera.zoom).max(9.0) as f32;
            let joined = lines.join("\n");
            let text_w = (hdr.h - 8.0).max(20.0);
            let text_h = (hdr.w - 4.0).max(14.0);
            let style = diagram_text_style(
                font_family,
                screen_font_size,
                if bold { WEIGHT_BOLD } else { WEIGHT_NORMAL },
                screen_font_size * 1.15,
            );
            let rotated = el()
                .absolute(hdr.x, hdr.y)
                .size(hdr.w, hdr.h)
                .clip_soft(0.0)
                .child(
                    text(joined)
                        .font(style)
                        .color(color_ink())
                        .wrap()
                        .align(Align::Center)
                        .align_y(Align::Center)
                        .size(text_w, text_h)
                        .absolute((hdr.w - text_w) * 0.5, (hdr.h - text_h) * 0.5)
                        .rotate(-FRAC_PI_2),
                );
            out.overlays.push(rotated);
        }
    }
}

pub(super) fn paint_swimlane_overlays(
    camera: Camera,
    frame: &Frame,
    selected_lane: Option<&str>,
    active_container_lanes: &HashSet<String>,
    dragging_over_lane: bool,
    lane_insert_index: Option<usize>,
    out: &mut CanvasOut,
) {
    if dragging_over_lane {
        for lane_box in &frame.lanes {
            if active_container_lanes.contains(&lane_box.id) {
                let full = rect_to_screen(camera, lane_box.rect);
                out.fill_stroke_rect(
                    full,
                    rgba((CONTAINER_ACTIVE << 8) | 0x10),
                    2.0,
                    rgb(CONTAINER_ACTIVE),
                );
            }
        }
    }

    if let Some(sel_id) = selected_lane
        && let Some(lane_box) = frame.lanes.iter().find(|l| l.id == sel_id)
    {
        let full = rect_to_screen(camera, lane_box.rect);
        let hdr = rect_to_screen(camera, lane_box.header);
        out.fill_rect(hdr, rgba((PRIMARY << 8) | 0x12));
        out.stroke_rect(full, 2.0, rgb(LANE_SELECTED));
    }

    if let Some(insert_idx) = lane_insert_index {
        let y_world = if insert_idx == 0 {
            frame
                .lanes
                .first()
                .map_or(frame.title.bottom(), |l| l.rect.y)
        } else if insert_idx >= frame.lanes.len() {
            frame.lanes.last().map_or(frame.height, |l| l.rect.bottom())
        } else {
            frame.lanes[insert_idx].rect.y
        };
        let left = to_screen(camera, Point::new(0.0, y_world));
        let right = to_screen(camera, Point::new(frame.width, y_world));
        out.line(left, right, 3.0, rgb(LANE_INSERT));
        out.fill_stroke_circle(
            left[0],
            left[1],
            4.5,
            rgb(LANE_INSERT),
            0.0,
            rgb(LANE_INSERT),
        );
        out.fill_stroke_circle(
            right[0],
            right[1],
            4.5,
            rgb(LANE_INSERT),
            0.0,
            rgb(LANE_INSERT),
        );
    }
}
