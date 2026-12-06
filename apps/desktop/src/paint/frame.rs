//! Template frame, swimlanes, vertical lane headers, and Visio-style lane selection/container overlays.

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex};

use flow_core::{
    FRAME_STROKE, Flow, FlowLogo, Frame, LANE_FONT, LANE_FONT_SIZE, Point, Rect,
    compute_header_metrics, decode_logo_png_base64, fit_lane_header_lines, logo_fit_rect_scaled,
};
use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, Edges, FontWeight, Image, ImageFormat,
    PathBuilder, Pixels, RenderImage, SharedString, TextAlign, TransformationMatrix, Window, fill,
    point, px, quad, radians, rgb, rgba, size,
};

use super::{
    color_frame_line, color_ink, color_lane_divider, color_paper, paint_wrapped_text,
    rect_to_screen, to_screen, xml_escape,
};
use crate::camera::Camera;
use crate::canvas_geom::header_text_rects;
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, CONTAINER_ACTIVE, DISABLED_FOREGROUND,
    LANE_INSERT, LANE_SELECTED, PRIMARY, RADIUS_SM, SLIDER_TRACK, UI_FONT_FAMILY,
};

/// Maximum cached GPU `RenderImage` textures kept per window for custom logos.
pub(crate) const MAX_LOGO_CACHE_ENTRIES: usize = 8;

/// Small bounded LRU cache that returns evicted values so callers can release GPU resources.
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

/// Per-window bounded GPU texture cache for custom PNG logos.
///
/// Stored in `FlowchartEditor::slots` so switching between sheets with different logos reuses warm
/// GPU textures without re-uploading, and evicted textures are explicitly released from the window's
/// GPU sprite atlas via `window.drop_image`.
#[derive(Clone)]
pub(crate) struct LogoImageCache {
    inner: Arc<Mutex<BoundedLru<Arc<str>, Arc<RenderImage>>>>,
}

impl Default for LogoImageCache {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(BoundedLru::new(MAX_LOGO_CACHE_ENTRIES))),
        }
    }
}

impl LogoImageCache {
    fn get_or_insert(
        &self,
        data_base64: &Arc<str>,
        window: &mut Window,
        cx: &App,
    ) -> Option<Arc<RenderImage>> {
        if let Ok(mut guard) = self.inner.lock()
            && let Some(hit) = guard.get_cloned(|k| Arc::ptr_eq(k, data_base64) || k == data_base64)
        {
            return Some(hit);
        }

        let (png_bytes, _, _) = decode_logo_png_base64(data_base64)?;
        let image = Image::from_bytes(ImageFormat::Png, png_bytes);
        let rendered = image.to_image_data(cx.svg_renderer()).ok()?;

        let mut evicted = None;
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(hit) = guard.get_cloned(|k| Arc::ptr_eq(k, data_base64) || k == data_base64)
            {
                return Some(hit);
            }
            evicted = guard.insert(Arc::clone(data_base64), Arc::clone(&rendered));
        }
        if let Some(old_img) = evicted {
            let _ = window.drop_image(old_img);
        }
        Some(rendered)
    }
}

/// Quantize a world-space lane header extent to coarse buckets so continuous lane-height drags
/// touch only a small finite set of SVG atlas entries and zooming mints zero new keys.
pub(crate) fn quantize_lane_header_extent(raw: f64, step: f64, min_val: f64, max_val: f64) -> f32 {
    if !raw.is_finite() {
        return min_val as f32;
    }
    let clamped = raw.clamp(min_val, max_val);
    let snapped = (clamped / step).ceil() * step;
    snapped.clamp(min_val, max_val) as f32
}

/// Canonical zoom-independent specification for a vertical lane header SVG sprite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaneHeaderSvgSpec {
    pub width: u32,
    pub height: u32,
    pub font_size_centipt: u32,
    pub cache_key: SharedString,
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
        cache_key: SharedString::from(format!("lane-hdr-{:x}", hasher.finish())),
    }
}

pub(super) fn paint_frame(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    frame: &Frame,
    template: &flow_core::Template,
    logo_cache: &LogoImageCache,
    editing_lane: Option<&str>,
    editing_field: Option<&str>,
    selected_header_field: Option<&str>,
    hovered_logo: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let stroke = px((FRAME_STROKE * camera.zoom).max(1.0) as f32);

    // Title bar box
    let title_bounds = rect_to_screen(viewport, camera, frame.title);
    window.paint_quad(quad(
        title_bounds,
        Corners::all(px(0.0)),
        color_paper(),
        Edges::all(stroke),
        color_frame_line(),
        BorderStyle::Solid,
    ));

    // Logo frame box
    let logo_box_bounds = rect_to_screen(viewport, camera, frame.logo);
    window.paint_quad(quad(
        logo_box_bounds,
        Corners::all(px(0.0)),
        gpui::transparent_black(),
        Edges::all(stroke),
        color_frame_line(),
        BorderStyle::Solid,
    ));

    // Optional custom raster PNG logo or subtle click-to-add placeholder
    let logo_scale = flow.effective_logo_scale();
    match &flow.logo {
        None => {
            paint_empty_logo_placeholder(logo_box_bounds, camera.zoom, hovered_logo, window, cx);
        }
        Some(FlowLogo::Png {
            width,
            height,
            data_base64,
        }) => {
            if let Some(render_img) = logo_cache.get_or_insert(data_base64, window, cx) {
                let mark = logo_fit_rect_scaled(
                    frame.logo,
                    f64::from(*width),
                    f64::from(*height),
                    logo_scale,
                );
                let mark_bounds = rect_to_screen(viewport, camera, mark);
                let _ = window.paint_image(
                    mark_bounds,
                    mark_bounds,
                    Corners::all(px(0.0)),
                    render_img,
                    0,
                    false,
                );
            }
            if hovered_logo {
                window.paint_quad(quad(
                    logo_box_bounds,
                    Corners::all(px(0.0)),
                    gpui::transparent_black(),
                    Edges::all(px(1.5)),
                    rgb(ACCENT_BORDER),
                    BorderStyle::Solid,
                ));
            }
        }
    }

    let header_metrics = compute_header_metrics(flow, frame.width, None);

    // Title text (editable font/size/bold, wrapped cleanly; hidden while editing inline)
    if editing_field != Some(template.title_field) {
        let title_empty = header_metrics.title_lines.is_empty();
        let display_title = if title_empty {
            "Click to add title".to_owned()
        } else {
            header_metrics.title_lines.join("\n")
        };
        let title_color = if title_empty {
            rgb(DISABLED_FOREGROUND).into()
        } else {
            color_ink()
        };
        let text_bounds = rect_to_screen(viewport, camera, header_text_rects(frame).0);
        if selected_header_field == Some(template.title_field) {
            window.paint_quad(quad(
                Bounds::new(
                    point(
                        text_bounds.origin.x - px(4.0),
                        text_bounds.origin.y + px(4.0),
                    ),
                    size(
                        text_bounds.size.width + px(8.0),
                        (text_bounds.size.height - px(8.0)).max(px(12.0)),
                    ),
                ),
                Corners::all(px(4.0)),
                rgba((PRIMARY << 8) | 0x10),
                Edges::all(px(1.5)),
                rgb(PRIMARY),
                BorderStyle::Solid,
            ));
        }
        paint_wrapped_text(
            text_bounds,
            &display_title,
            flow.effective_title_font(),
            (flow.effective_title_font_size() * camera.zoom) as f32,
            if flow.effective_title_bold() {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            title_color,
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Code text (editable font/size/bold, right-aligned & wrapped; hidden while editing inline)
    if editing_field != Some(template.code_field) {
        let code_empty = header_metrics.code_lines.is_empty();
        let display_code = if code_empty {
            "Code".to_owned()
        } else {
            header_metrics.code_lines.join("\n")
        };
        let code_color = if code_empty {
            rgb(DISABLED_FOREGROUND).into()
        } else {
            color_ink()
        };
        let code_bounds = rect_to_screen(viewport, camera, frame.code);
        let text_bounds = rect_to_screen(viewport, camera, header_text_rects(frame).1);
        if selected_header_field == Some(template.code_field) {
            window.paint_quad(quad(
                Bounds::new(
                    point(
                        code_bounds.origin.x + px(4.0),
                        code_bounds.origin.y + px(4.0),
                    ),
                    size(
                        (code_bounds.size.width - px(8.0)).max(px(12.0)),
                        (code_bounds.size.height - px(8.0)).max(px(12.0)),
                    ),
                ),
                Corners::all(px(4.0)),
                rgba((PRIMARY << 8) | 0x10),
                Edges::all(px(1.5)),
                rgb(PRIMARY),
                BorderStyle::Solid,
            ));
        }
        paint_wrapped_text(
            text_bounds,
            &display_code,
            flow.effective_code_font(),
            (flow.effective_code_font_size() * camera.zoom) as f32,
            if flow.effective_code_bold() {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            code_color,
            TextAlign::Right,
            window,
            cx,
        );
    }

    // Swimlanes
    for (idx, lane) in frame.lanes.iter().enumerate() {
        let lane_bounds = rect_to_screen(viewport, camera, lane.rect);
        window.paint_quad(quad(
            lane_bounds,
            Corners::all(px(0.0)),
            color_paper(),
            Edges::all(stroke),
            color_frame_line(),
            BorderStyle::Solid,
        ));

        // Lane header box
        let header_bounds = rect_to_screen(viewport, camera, lane.header);
        window.paint_quad(quad(
            header_bounds,
            Corners::all(px(0.0)),
            color_paper(),
            Edges::all(stroke),
            color_frame_line(),
            BorderStyle::Solid,
        ));

        // Bottom-to-top vertical lane header via rotated SVG (hidden during horizontal inline edit)
        if editing_lane != Some(lane.id.as_str()) && !lane.name.is_empty() {
            let (font, size, bold) =
                flow.lanes
                    .get(idx)
                    .map_or((LANE_FONT, LANE_FONT_SIZE, true), |l| {
                        (
                            l.effective_font(),
                            l.effective_font_size(),
                            l.effective_bold(),
                        )
                    });
            paint_vertical_lane_header(
                header_bounds,
                lane.header,
                &lane.name,
                font,
                size,
                bold,
                camera.zoom,
                window,
                cx,
            );
        }

        // Dashed grey divider at the top of the lane body (matching Visio/draw.io FRAME_STROKE)
        let div_start = to_screen(
            viewport,
            camera,
            Point::new(lane.header.right(), lane.rect.y),
        );
        let div_end = to_screen(viewport, camera, Point::new(lane.rect.right(), lane.rect.y));
        let dash_on = px((5.0 * camera.zoom).max(2.0) as f32);
        let dash_off = px((3.5 * camera.zoom).max(2.0) as f32);
        let mut pb = PathBuilder::stroke(px((FRAME_STROKE * camera.zoom).max(1.25) as f32))
            .dash_array(&[dash_on, dash_off]);
        pb.move_to(div_start);
        pb.line_to(div_end);
        if let Ok(path) = pb.build() {
            window.paint_path(path, color_lane_divider());
        }
    }
}

/// Paint Visio-style swimlane ownership/drop-target green borders, selected-lane grey border
/// with bottom divider resize pill, and orange horizontal lane insertion bar during drag.
pub(super) fn paint_swimlane_overlays(
    viewport: Bounds<Pixels>,
    camera: Camera,
    frame: &Frame,
    selected_lane: Option<&str>,
    active_container_lanes: &HashSet<String>,
    dragging_over_lane: bool,
    lane_insert_index: Option<usize>,
    window: &mut Window,
) {
    // 1. Visio green container-membership / drag-target highlight border
    for lane in &frame.lanes {
        if !active_container_lanes.contains(&lane.id) {
            continue;
        }
        let lane_bounds = rect_to_screen(viewport, camera, lane.rect);
        let fill_tint = if dragging_over_lane {
            rgba((CONTAINER_ACTIVE << 8) | 0x14).into()
        } else {
            gpui::transparent_black()
        };
        window.paint_quad(quad(
            lane_bounds,
            Corners::all(px(0.0)),
            fill_tint,
            Edges::all(px(2.5)),
            rgb(CONTAINER_ACTIVE),
            BorderStyle::Solid,
        ));
    }

    // 2. Selected swimlane bold neutral-grey border (lane height is auto-computed from grid tracks)
    if let Some(sel_id) = selected_lane
        && let Some(lane) = frame.lanes.iter().find(|l| l.id == sel_id)
    {
        let lane_bounds = rect_to_screen(viewport, camera, lane.rect);
        window.paint_quad(quad(
            lane_bounds,
            Corners::all(px(0.0)),
            gpui::transparent_black(),
            Edges::all(px(2.5)),
            rgb(LANE_SELECTED),
            BorderStyle::Solid,
        ));
    }

    // 3. Visio-style horizontal orange insertion bar when reordering or inserting a swimlane
    if let Some(insert_idx) = lane_insert_index
        && !frame.lanes.is_empty()
    {
        let seam_y = if insert_idx >= frame.lanes.len() {
            frame.lanes[frame.lanes.len() - 1].rect.bottom()
        } else {
            frame.lanes[insert_idx].rect.y
        };
        let left = to_screen(viewport, camera, Point::new(0.0, seam_y));
        let right = to_screen(viewport, camera, Point::new(frame.width, seam_y));
        let bar_h = px(3.0);
        window.paint_quad(fill(
            Bounds::new(
                point(left.x, left.y - bar_h * 0.5),
                size((right.x - left.x).max(px(4.0)), bar_h),
            ),
            rgb(LANE_INSERT),
        ));
        let cap_r = px(4.5);
        for cap_pt in [left, right] {
            window.paint_quad(quad(
                Bounds::new(
                    point(cap_pt.x - cap_r, cap_pt.y - cap_r),
                    size(cap_r * 2.0, cap_r * 2.0),
                ),
                Corners::all(cap_r),
                rgb(LANE_INSERT),
                Edges::all(px(1.0)),
                color_paper(),
                BorderStyle::Solid,
            ));
        }
    }
}

/// Smallest on-screen font size for a vertical lane name on the canvas.
const LANE_LABEL_MIN_SCREEN_PX: f64 = 9.0;

/// Raster scale bucket for lane header sprites: the smallest step of a `sqrt(2)` ladder from
/// 0.25 to 2.0 that is at least `zoom` (2.0 above that).
fn lane_header_raster_bucket(zoom: f64) -> f32 {
    const BUCKETS: [f32; 7] = [0.25, 0.354, 0.5, 0.707, 1.0, 1.414, 2.0];
    BUCKETS
        .iter()
        .copied()
        .find(|&b| f64::from(b) >= zoom - 1e-6)
        .unwrap_or(2.0)
}

/// Largest step of the raster ladder that is at most `zoom` (0.25 below that). Dividing a screen
/// size by it gives a world size that is at least that large on screen.
fn lane_header_floor_bucket(zoom: f64) -> f64 {
    const BUCKETS: [f64; 7] = [0.25, 0.354, 0.5, 0.707, 1.0, 1.414, 2.0];
    BUCKETS
        .iter()
        .copied()
        .rev()
        .find(|&b| b <= zoom + 1e-6)
        .unwrap_or(0.25)
}

/// Render a lane name reading bottom-to-top using a zoom-invariant canonical inline SVG rotated
/// -90 degrees and scaled via `TransformationMatrix` so zooming never leaks new GPU atlas tiles.
fn paint_vertical_lane_header(
    header_bounds: Bounds<Pixels>,
    header_world: Rect,
    name: &str,
    font: &str,
    base_font_size: f64,
    bold: bool,
    zoom: f64,
    window: &mut Window,
    cx: &mut App,
) {
    let w_screen = f32::from(header_bounds.size.width);
    let h_screen = f32::from(header_bounds.size.height);
    if w_screen < 6.0 || h_screen < 6.0 || !zoom.is_finite() || zoom <= 0.0 {
        return;
    }

    // Raster the sprite at a zoom bucket near the current zoom: the GPU then never shrinks it
    // below about 71%, so small zoom levels stay legible instead of aliasing into squiggles.
    // Buckets are fixed, so each lane keeps a bounded number of atlas entries.
    let raster = lane_header_raster_bucket(zoom);
    // At low zoom, draw the name at no less than `LANE_LABEL_MIN_SCREEN_PX` on screen (still
    // fitted to the header). The boost steps with the bucket, keeping cache keys bounded.
    let label_size = base_font_size.max(LANE_LABEL_MIN_SCREEN_PX / lane_header_floor_bucket(zoom));
    let spec = lane_header_svg_spec(
        name,
        font,
        label_size,
        bold,
        header_world.width,
        header_world.height,
    );
    let canon_w = spec.width as f32;
    let canon_h = spec.height as f32;
    let base_size = f64::from(spec.font_size_centipt) / 100.0;
    let weight = if bold { "700" } else { "400" };
    let (lines, fitted_size) = fit_lane_header_lines(
        name,
        (f64::from(canon_w) - 6.0).max(24.0),
        (f64::from(canon_h) - 2.0).max(12.0),
        base_size,
        bold,
    );
    if lines.is_empty() {
        return;
    }
    let cx_pos = canon_w / 2.0;
    let line_h = fitted_size * 1.15;
    let total_h = (lines.len() as f64) * line_h;
    let start_y = f64::from(canon_h) / 2.0 - total_h / 2.0 + line_h / 2.0;
    let mut tspans = String::new();
    for (idx, line) in lines.iter().enumerate() {
        let ly = start_y + (idx as f64) * line_h;
        let _ = std::fmt::Write::write_fmt(
            &mut tspans,
            format_args!(
                r#"<tspan x="{cx_pos:.1}" y="{ly:.2}">{}</tspan>"#,
                xml_escape(line)
            ),
        );
    }

    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{raster_w:.0}" height="{raster_h:.0}" viewBox="0 0 {canon_w:.0} {canon_h:.0}"><text x="{cx_pos:.1}" y="{cy:.1}" fill="black" font-family="{font_esc}, Carlito, DejaVu Sans, sans-serif" font-size="{fitted_size:.2}" font-weight="{weight}" text-anchor="middle" dominant-baseline="central">{tspans}</text></svg>"#,
        cy = canon_h / 2.0,
        font_esc = xml_escape(font),
        raster_w = (canon_w * raster).round(),
        raster_h = (canon_h * raster).round(),
    );

    // Anchor the canonical SVG at (0, 0) with exact quantized integer dimensions so GPUI's
    // `snap_bounds` computes an invariant device-pixel atlas size across every pan/zoom frame.
    let (raster_w, raster_h) = ((canon_w * raster).round(), (canon_h * raster).round());
    let svg_bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(raster_w), px(raster_h)));
    let center = header_bounds.center();
    let sf = window.scale_factor();
    let zoom_f = zoom as f32 / raster;
    let svg_center = point(px(raster_w / 2.0), px(raster_h / 2.0));
    let transform = TransformationMatrix::unit()
        .translate(center.scale(sf))
        .rotate(radians(-FRAC_PI_2))
        .scale(size(zoom_f, zoom_f))
        .translate(point(-svg_center.x, -svg_center.y).scale(sf));

    window.with_content_mask(
        Some(ContentMask {
            bounds: header_bounds,
        }),
        |window| {
            let _ = window.paint_svg(
                svg_bounds,
                SharedString::from(format!("{}-r{}", spec.cache_key, (raster * 100.0).round())),
                Some(svg.as_bytes()),
                transform,
                color_ink(),
                cx,
            );
        },
    );
}

/// Paint a subtle interactive canvas-only cue inside the empty top-left logo box so users know
/// they can click to add a custom logo (exports leave the logo box completely blank).
fn paint_empty_logo_placeholder(
    logo_box_bounds: Bounds<Pixels>,
    zoom: f64,
    hovered: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let inset = (6.0 * zoom).clamp(3.0, 10.0) as f32;
    let inner_w = f32::from(logo_box_bounds.size.width) - inset * 2.0;
    let inner_h = f32::from(logo_box_bounds.size.height) - inset * 2.0;
    if inner_w < 24.0 || inner_h < 14.0 {
        return;
    }

    let inner = Bounds::new(
        point(
            logo_box_bounds.origin.x + px(inset),
            logo_box_bounds.origin.y + px(inset),
        ),
        size(px(inner_w), px(inner_h)),
    );
    let bg = if hovered {
        rgb(ACCENT).into()
    } else {
        gpui::transparent_black()
    };
    let border = if hovered {
        rgb(ACCENT_BORDER)
    } else {
        rgb(BORDER)
    };
    window.paint_quad(quad(
        inner,
        Corners::all(px((RADIUS_SM * zoom as f32).clamp(2.0, 6.0))),
        bg,
        Edges::all(px(1.0)),
        border,
        BorderStyle::Dashed,
    ));

    let text_color = if hovered {
        rgb(ACCENT_FOREGROUND).into()
    } else {
        rgb(SLIDER_TRACK).into()
    };
    let font_size = (11.0 * zoom as f32).clamp(8.5, 13.5);
    paint_wrapped_text(
        inner,
        "Add logo",
        UI_FONT_FAMILY,
        font_size,
        FontWeight::MEDIUM,
        text_color,
        TextAlign::Center,
        window,
        cx,
    );
}
