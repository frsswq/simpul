//! Custom GPUI `canvas()` painting routines for the strict-grid swimlane flowchart viewport
//! and minimap.

mod connectors;
mod frame;
mod pagination;
mod rulers;
mod shapes;

use std::collections::HashSet;

use flow_core::{
    ComputedLayout, Flow, Frame, Hop, OffPageConnector, Point, Rect, SOP_TEMPLATE, Side, StepKind,
    step_by_id,
};
use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, Edges, Font, FontFeatures, FontStyle,
    FontWeight, Hsla, PathBuilder, Pixels, Point as GpuiPoint, SharedString, TextAlign, TextRun,
    Window, fill, point, px, quad, rgb, rgba, size,
};

use self::connectors::{paint_connector, paint_connector_label, paint_preview_line};
pub(crate) use self::frame::LogoImageCache;
pub(crate) use self::frame::{
    BoundedLru, MAX_LOGO_CACHE_ENTRIES, lane_header_svg_spec, quantize_lane_header_extent,
};
use self::frame::{paint_frame, paint_swimlane_overlays};
use self::pagination::{opc_gutters, paint_off_page_connectors, paint_page_breaks};
pub(crate) use self::rulers::GapIndicator;
use self::rulers::{
    paint_alignment_guides, paint_connect_source_ring, paint_drop_target_preview,
    paint_gap_indicator, paint_page_sheet,
};
use self::shapes::{PortDisplay, StepPaintFlags, paint_autoconnect, paint_step};
use crate::camera::{Camera, snap_px};
use crate::canvas_geom::GridDropTarget;
use crate::theme;

/// Palette of colors matching `flow-core::style` and shared semantic tokens in `crate::theme`.
pub(crate) fn color_ink() -> Hsla {
    rgb(0x000000).into()
}
pub(crate) fn color_paper() -> Hsla {
    rgb(theme::CARD).into()
}
pub(crate) fn color_canvas_bg() -> Hsla {
    rgb(theme::PASTEBOARD).into()
}
pub(crate) fn color_frame_line() -> Hsla {
    rgb(0xD9D9D9).into()
}
pub(crate) fn color_lane_divider() -> Hsla {
    rgb(0x808080).into()
}
pub(crate) fn color_accent() -> Hsla {
    rgb(theme::PRIMARY).into()
}
pub(crate) fn color_accent_soft() -> Hsla {
    rgba((theme::PRIMARY << 8) | 0x22).into()
}
pub(crate) fn color_danger() -> Hsla {
    rgb(theme::DESTRUCTIVE).into()
}
pub(crate) fn color_muted_border() -> Hsla {
    rgb(theme::PAGE_BORDER).into()
}

/// Preview of a spatial grid drop target (existing cell, new column, or new row in same lane).
#[derive(Debug, Clone)]
pub(crate) struct SlotDropPreview {
    pub target: GridDropTarget,
    pub shape_kind: StepKind,
    pub is_swap: bool,
}

/// Snapshot of editor overlay state painted onto the canvas in one pass.
pub(crate) struct CanvasPaintState<'a> {
    pub flow: &'a Flow,
    pub layout: &'a ComputedLayout,
    pub hops: &'a [Vec<Hop>],
    pub logo_cache: &'a LogoImageCache,
    pub camera: Camera,
    pub selection: &'a HashSet<String>,
    pub selected_lane: Option<&'a str>,
    pub active_container_lanes: &'a HashSet<String>,
    pub dragging_over_lane: bool,
    pub lane_insert_index: Option<usize>,
    pub editing_step: Option<&'a str>,
    pub editing_document: Option<&'a str>,
    pub editing_lane: Option<&'a str>,
    pub editing_field: Option<&'a str>,
    pub selected_header_field: Option<&'a str>,
    pub selected_document_step: Option<&'a str>,
    pub hovered_logo: bool,
    pub doc_drop_target: Option<&'a str>,
    pub dragging_line_label: Option<&'a str>,
    pub gap_indicator: Option<GapIndicator>,
    pub hovered_step: Option<&'a str>,
    pub show_span_handles: bool,
    pub hovered_port: Option<(&'a str, Side, Option<u16>)>,
    pub hovered_arrow: Option<(&'a str, Side)>,
    pub autoconnect_target: Option<&'a str>,
    pub connect_source_step: Option<&'a str>,
    pub connection_preview: Option<ConnectionPreview>,
    pub marquee_world: Option<Rect>,
    pub slot_drop_preview: Option<SlotDropPreview>,
    pub page_break_cols: &'a [u16],
    pub off_page_connectors: &'a [OffPageConnector],
    pub show_minimap: bool,
    pub show_grid: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct ConnectionPreview {
    pub path: Vec<Point>,
    /// Whole-shape dynamic-glue target highlighted with a red outline when dropping in the center.
    pub dynamic_target_step: Option<String>,
    /// Active static glue port `(step_id, side, anchor)` highlighted distinctly from body glue.
    pub snapped_port: Option<(String, Side, Option<u16>)>,
}

/// Minimap rectangle in viewport-local coordinates, used for both painting and pointer hit-testing.
pub(crate) fn minimap_bounds(viewport: Bounds<Pixels>) -> Bounds<Pixels> {
    let w = px(210.0);
    let h = px(136.0);
    let pad = px(14.0);
    Bounds::new(
        point(
            viewport.origin.x + viewport.size.width - w - pad,
            viewport.origin.y + viewport.size.height - h - pad,
        ),
        size(w, h),
    )
}

/// World-to-minimap transform parameters for hit-testing and rendering.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MinimapTransform {
    pub bounds: Bounds<Pixels>,
    pub world_min: Point,
    pub scale: f64,
    pub pad: f64,
}

pub(crate) fn minimap_transform(viewport: Bounds<Pixels>, frame: &Frame) -> MinimapTransform {
    let bounds = minimap_bounds(viewport);
    let pad = 8.0;
    let avail_w = (f64::from(bounds.size.width) - pad * 2.0).max(10.0);
    let avail_h = (f64::from(bounds.size.height) - pad * 2.0).max(10.0);
    let world_w = frame.width.max(400.0);
    let world_h = frame.height.max(300.0);
    let scale = (avail_w / world_w).min(avail_h / world_h);
    MinimapTransform {
        bounds,
        world_min: Point::ZERO,
        scale,
        pad,
    }
}

impl MinimapTransform {
    pub(crate) fn world_to_screen(self, pt: Point) -> GpuiPoint<Pixels> {
        let ox = f64::from(self.bounds.origin.x) + self.pad;
        let oy = f64::from(self.bounds.origin.y) + self.pad;
        point(
            px((ox + (pt.x - self.world_min.x) * self.scale) as f32),
            px((oy + (pt.y - self.world_min.y) * self.scale) as f32),
        )
    }

    pub(crate) fn screen_to_world(self, screen: GpuiPoint<Pixels>) -> Point {
        let ox = f64::from(self.bounds.origin.x) + self.pad;
        let oy = f64::from(self.bounds.origin.y) + self.pad;
        Point::new(
            (f64::from(screen.x) - ox) / self.scale + self.world_min.x,
            (f64::from(screen.y) - oy) / self.scale + self.world_min.y,
        )
    }
}

/// Convert a world coordinate into window coordinates for painting inside `viewport`.
fn to_screen(viewport: Bounds<Pixels>, camera: Camera, pt: Point) -> GpuiPoint<Pixels> {
    let local = camera.world_to_local(pt);
    point(
        px(f32::from(viewport.origin.x) + snap_px(local.x)),
        px(f32::from(viewport.origin.y) + snap_px(local.y)),
    )
}

pub(super) fn rect_to_screen(
    viewport: Bounds<Pixels>,
    camera: Camera,
    rect: Rect,
) -> Bounds<Pixels> {
    let tl = to_screen(viewport, camera, Point::new(rect.x, rect.y));
    let br = to_screen(viewport, camera, Point::new(rect.right(), rect.bottom()));
    Bounds::new(
        tl,
        size((br.x - tl.x).max(px(1.0)), (br.y - tl.y).max(px(1.0))),
    )
}

fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && a.right() >= b.x && a.y <= b.bottom() && a.bottom() >= b.y
}

fn polyline_intersects(points: &[Point], bounds: Rect) -> bool {
    let Some(&first) = points.first() else {
        return false;
    };
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (first.x, first.x, first.y, first.y);
    for &p in &points[1..] {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    rect_intersects(
        Rect::new(min_x, min_y, max_x - min_x, max_y - min_y),
        bounds,
    )
}

/// Paint the entire strict-grid flowchart canvas, including elevated page sheet, template frame,
/// cell slot outlines, column headers, swimlane highlights, connectors, shapes, overlays, and minimap.
pub(crate) fn paint_canvas(
    viewport: Bounds<Pixels>,
    state: &CanvasPaintState<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let layout = state.layout;
    let (left_gutter, right_gutter) = opc_gutters(state.off_page_connectors);
    let mut expanded_frame = layout.frame.clone();
    if left_gutter > 0.0 || right_gutter > 0.0 {
        expanded_frame.width += left_gutter + right_gutter;
        expanded_frame.title.width = expanded_frame.width;
        expanded_frame.code.x = expanded_frame.width - expanded_frame.code.width;
        for lane in &mut expanded_frame.lanes {
            lane.rect.width = expanded_frame.width;
        }
    }
    let frame = &expanded_frame;
    let template = &SOP_TEMPLATE;
    let mut content_camera = state.camera;
    content_camera.offset.x += left_gutter * content_camera.zoom;

    // 1. Neutral pasteboard and elevated white page sheet
    window.paint_quad(fill(viewport, color_canvas_bg()));
    paint_page_sheet(viewport, state.camera, frame, window);

    // 2. Template frame (title bar, optional custom logo box, code, swimlanes, vertical headers)
    paint_frame(
        viewport,
        state.camera,
        state.flow,
        frame,
        template,
        state.logo_cache,
        state.editing_lane,
        state.editing_field,
        state.selected_header_field,
        state.hovered_logo,
        window,
        cx,
    );

    // 3. Optional faint alignment guides clipped inside swimlanes (off by default)
    paint_alignment_guides(viewport, content_camera, layout, state.show_grid, window);

    // 3a. Live column/row spacing corridor highlight when hovering or dragging a gap
    if let Some(ref indicator) = state.gap_indicator {
        paint_gap_indicator(viewport, content_camera, layout, indicator, window, cx);
    }

    // 3b. Print page-break guides when the flowchart spans multiple export pages
    paint_page_breaks(
        viewport,
        content_camera,
        layout,
        state.page_break_cols,
        window,
        cx,
    );

    // 4. Swimlane highlights (owning/target green border, selected grey border, insertion bar)
    paint_swimlane_overlays(
        viewport,
        state.camera,
        frame,
        state.selected_lane,
        state.active_container_lanes,
        state.dragging_over_lane,
        state.lane_insert_index,
        window,
    );

    // 5. Connectors with obstacle avoidance, crossing jump arcs, arrowheads, and labels
    // Cull off-screen connectors and steps using the visible world rectangle (+ margin for
    // document callouts, arrowheads, badges, and line labels).
    let cull_margin = 160.0;
    let vis_tl = content_camera.local_to_world(Point::ZERO);
    let vis_br = content_camera.local_to_world(Point::new(
        f64::from(viewport.size.width),
        f64::from(viewport.size.height),
    ));
    let visible_world = Rect::new(
        vis_tl.x - cull_margin,
        vis_tl.y - cull_margin,
        (vis_br.x - vis_tl.x).max(0.0) + cull_margin * 2.0,
        (vis_br.y - vis_tl.y).max(0.0) + cull_margin * 2.0,
    );

    let steps_map = step_by_id(state.flow);
    let paths = &layout.line_paths;
    let hops = state.hops;

    for (index, line) in state.flow.lines.iter().enumerate() {
        if !polyline_intersects(&paths[index], visible_world) {
            continue;
        }
        let selected = state.selection.contains(&line.id);
        paint_connector(
            viewport,
            content_camera,
            &paths[index],
            &hops[index],
            selected,
            window,
        );
    }

    // 6. Connector label pills in a second pass above all connector strokes
    for (index, line) in state.flow.lines.iter().enumerate() {
        let Some(label) = line.label.as_deref() else {
            continue;
        };
        if label.is_empty() || !polyline_intersects(&paths[index], visible_world) {
            continue;
        }
        paint_connector_label(
            viewport,
            content_camera,
            &paths[index],
            label,
            line.label_offset,
            line.effective_font(),
            line.effective_font_size(),
            line.effective_bold(),
            state.dragging_line_label == Some(line.id.as_str()),
            window,
            cx,
        );
    }

    // 7. Steps (canonical shapes, text, number boxes, single/stacked documents, connection ports)
    for step in &state.flow.steps {
        let Some(rect) = layout.step_rect(&step.id) else {
            continue;
        };
        if !rect_intersects(rect, visible_world) {
            continue;
        }
        let selected = state.selection.contains(&step.id);
        let document_selected = state.selected_document_step == Some(step.id.as_str());
        let editing = state.editing_step == Some(step.id.as_str());
        let editing_document = state.editing_document == Some(step.id.as_str());
        let is_target = state.autoconnect_target == Some(step.id.as_str())
            || state.doc_drop_target == Some(step.id.as_str())
            || state
                .connection_preview
                .as_ref()
                .and_then(|p| p.dynamic_target_step.as_deref())
                == Some(step.id.as_str());
        let snapped_on_step = state
            .connection_preview
            .as_ref()
            .and_then(|p| p.snapped_port.as_ref())
            .and_then(|(id, side, anchor)| (*id == step.id).then_some((*side, *anchor)));
        let ports = if state.connection_preview.is_some() || state.connect_source_step.is_some() {
            PortDisplay::All {
                snapped: snapped_on_step,
            }
        } else {
            match state.hovered_port {
                Some((id, side, anchor)) if id == step.id => PortDisplay::One { side, anchor },
                _ => PortDisplay::Hidden,
            }
        };

        let total_rows: usize = layout.lanes.iter().map(|l| l.track_ys.len()).sum();
        let show_span_handles = state.show_span_handles
            && selected
            && state.selection.len() == 1
            && step.kind.allows_span()
            && total_rows >= 2;

        paint_step(
            viewport,
            content_camera,
            state.flow,
            layout,
            step,
            rect,
            StepPaintFlags {
                selected,
                document_selected,
                editing,
                editing_document,
                is_target,
                ports,
                show_span_handles,
            },
            window,
            cx,
        );

        if state.connect_source_step == Some(step.id.as_str()) {
            paint_connect_source_ring(viewport, content_camera, rect, window);
        }
    }

    // 7b. Off-Page Connector badges when viewing an individual split print page
    paint_off_page_connectors(
        viewport,
        state.camera,
        state.flow,
        frame.width,
        left_gutter,
        layout,
        state.off_page_connectors,
        window,
        cx,
    );

    // 8. AutoConnect hover arrows (available sides only) and 4-shape mini menu
    if state.connect_source_step.is_none()
        && let Some(hovered_id) = state.hovered_step
        && state.editing_step != Some(hovered_id)
        && let Some(step) = steps_map.get(hovered_id)
        && let Some(step_rect) = layout.step_rect(hovered_id)
    {
        let active_side = state
            .hovered_arrow
            .and_then(|(id, side)| (id == hovered_id).then_some(side));
        paint_autoconnect(
            viewport,
            state.camera,
            state.flow,
            layout,
            step,
            step_rect,
            active_side,
            window,
            cx,
        );
    }

    // 9. Live connection drag preview
    if let Some(ref preview) = state.connection_preview {
        paint_preview_line(viewport, state.camera, &preview.path, window);
    }

    // 10. Spatial grid drop target preview (cell snap/swap, insert column, or insert row in lane)
    if let Some(ref drop_preview) = state.slot_drop_preview {
        paint_drop_target_preview(
            viewport,
            state.camera,
            state.flow,
            layout,
            &drop_preview.target,
            drop_preview.shape_kind,
            drop_preview.is_swap,
            window,
            cx,
        );
    }

    // 11. Marquee selection box
    if let Some(marquee) = state.marquee_world {
        let bounds = rect_to_screen(viewport, state.camera, marquee);
        window.paint_quad(quad(
            bounds,
            Corners::all(px(2.0)),
            color_accent_soft(),
            Edges::all(px(1.5)),
            color_accent(),
            BorderStyle::Solid,
        ));
    }

    // 12. Overview minimap overlay (hidden by default)
    if state.show_minimap {
        paint_minimap(viewport, state.camera, state.flow, layout, window);
    }
}

fn paint_minimap(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    window: &mut Window,
) {
    let frame = &layout.frame;
    let tf = minimap_transform(viewport, frame);
    window.paint_quad(quad(
        tf.bounds,
        Corners::all(px(8.0)),
        rgba(0xFFFFFFEE),
        Edges::all(px(1.0)),
        color_muted_border(),
        BorderStyle::Solid,
    ));

    // Frame outline
    let f_tl = tf.world_to_screen(Point::ZERO);
    let f_br = tf.world_to_screen(Point::new(frame.width, frame.height));
    window.paint_quad(quad(
        Bounds::new(f_tl, size(f_br.x - f_tl.x, f_br.y - f_tl.y)),
        Corners::all(px(0.0)),
        color_canvas_bg(),
        Edges::all(px(1.0)),
        color_frame_line(),
        BorderStyle::Solid,
    ));

    // Lines
    for path in &layout.line_paths {
        if path.len() < 2 {
            continue;
        }
        let mut pb = PathBuilder::stroke(px(1.0));
        for (idx, &pt) in path.iter().enumerate() {
            let sp = tf.world_to_screen(pt);
            if idx == 0 {
                pb.move_to(sp);
            } else {
                pb.line_to(sp);
            }
        }
        if let Ok(built) = pb.build() {
            window.paint_path(built, rgb(0x94A3B8));
        }
    }

    // Steps
    for step in &flow.steps {
        let Some(rect) = layout.step_rect(&step.id) else {
            continue;
        };
        let tl = tf.world_to_screen(Point::new(rect.x, rect.y));
        let br = tf.world_to_screen(Point::new(rect.right(), rect.bottom()));
        window.paint_quad(fill(
            Bounds::new(
                tl,
                size((br.x - tl.x).max(px(2.0)), (br.y - tl.y).max(px(2.0))),
            ),
            rgb(0x475569),
        ));
    }

    // Current viewport indicator clamped inside minimap
    let v_tl_world = camera.local_to_world(Point::ZERO);
    let v_br_world = camera.local_to_world(Point::new(
        f64::from(viewport.size.width),
        f64::from(viewport.size.height),
    ));
    let v_tl = tf.world_to_screen(v_tl_world);
    let v_br = tf.world_to_screen(v_br_world);
    let min_x = tf.bounds.origin.x + px(2.0);
    let min_y = tf.bounds.origin.y + px(2.0);
    let max_x = tf.bounds.origin.x + tf.bounds.size.width - px(2.0);
    let max_y = tf.bounds.origin.y + tf.bounds.size.height - px(2.0);
    let cx0 = v_tl.x.clamp(min_x, max_x);
    let cy0 = v_tl.y.clamp(min_y, max_y);
    let cx1 = v_br.x.clamp(min_x, max_x);
    let cy1 = v_br.y.clamp(min_y, max_y);
    if cx1 > cx0 && cy1 > cy0 {
        window.paint_quad(quad(
            Bounds::new(point(cx0, cy0), size(cx1 - cx0, cy1 - cy0)),
            Corners::all(px(2.0)),
            rgba(0x2563EB20),
            Edges::all(px(1.5)),
            color_accent(),
            BorderStyle::Solid,
        ));
    }
}

pub(super) fn paint_wrapped_text(
    bounds: Bounds<Pixels>,
    text: &str,
    family: &str,
    font_size_px: f32,
    weight: FontWeight,
    color: Hsla,
    align: TextAlign,
    window: &mut Window,
    cx: &mut App,
) {
    if text.is_empty() || font_size_px < 4.0 {
        return;
    }
    let font_size = px(font_size_px);
    let line_height = px(font_size_px * 1.18);
    let font = Font {
        family: SharedString::from(family.to_owned()),
        features: FontFeatures::default(),
        fallbacks: None,
        weight,
        style: FontStyle::Normal,
    };
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let wrap_width = bounds.size.width.max(px(12.0));
    let Ok(lines) = window.text_system().shape_text(
        SharedString::from(text.to_owned()),
        font_size,
        &[run],
        Some(wrap_width),
        None,
    ) else {
        return;
    };

    let total_height: Pixels = lines
        .iter()
        .map(|l| l.size(line_height).height)
        .fold(px(0.0), |acc, h| acc + h);

    // Vertically center when text fits; pin to top and clip strictly to `bounds` when overflowing
    // so extreme font sizes or long descriptions never bleed across adjacent shapes or swimlanes.
    let y_offset = ((bounds.size.height - total_height) * 0.5).max(px(0.0));
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mut y = bounds.origin.y + y_offset;
        for line in &lines {
            let _ = line.paint(
                point(bounds.origin.x, y),
                line_height,
                align,
                Some(bounds),
                window,
                cx,
            );
            y += line.size(line_height).height;
        }
    });
}

pub(super) fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}
