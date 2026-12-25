//! Custom Rune `canvas()` + text/image overlay painting routines for the strict-grid
//! swimlane flowchart viewport and Pan & Zoom minimap.

mod connectors;
mod frame;
mod pagination;
mod rulers;
mod shapes;

use std::collections::{HashMap, HashSet};

use flow_core::{
    ComputedLayout, Flow, Frame, Hop, OffPageConnector, Point, Rect, SOP_TEMPLATE, Side, StepKind,
};
use rune::{Align, Color, El, LineCap, Path, Shape, StrokeStyle, el, text};

use self::connectors::{paint_connector, paint_connector_label, paint_preview_line};
pub(crate) use self::frame::LogoImageCache;
pub(crate) use self::frame::{
    BoundedLru, MAX_LOGO_CACHE_ENTRIES, lane_header_svg_spec, quantize_lane_header_extent,
};
use self::frame::{paint_frame, paint_swimlane_overlays};
use self::pagination::{opc_gutters, paint_minimap, paint_off_page_connectors, paint_page_breaks};
pub(crate) use self::rulers::GapIndicator;
use self::rulers::{
    paint_alignment_guides, paint_connect_source_ring, paint_drop_target_preview,
    paint_gap_indicator, paint_page_sheet,
};
use self::shapes::{PortDisplay, StepPaintFlags, paint_autoconnect, paint_step};
use crate::camera::{Camera, snap_px};
use crate::canvas_geom::GridDropTarget;
use crate::theme::{self, diagram_text_style, rgb, rgba};

/// Palette of colors matching `flow-core::style` and shared semantic tokens in `crate::theme`.
pub(crate) fn color_ink() -> Color {
    rgb(0x000000)
}
pub(crate) fn color_paper() -> Color {
    rgb(theme::CARD)
}
pub(crate) fn color_frame_line() -> Color {
    rgb(0xD9D9D9)
}
pub(crate) fn color_lane_divider() -> Color {
    rgb(0x808080)
}
pub(crate) fn color_accent() -> Color {
    rgb(theme::PRIMARY)
}
pub(crate) fn color_accent_soft() -> Color {
    rgba((theme::PRIMARY << 8) | 0x22)
}
pub(crate) fn color_danger() -> Color {
    rgb(theme::DESTRUCTIVE)
}
pub(crate) fn color_muted_border() -> Color {
    rgb(theme::PAGE_BORDER)
}

/// Viewport-local rectangle `[x, y, w, h]` in logical points.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LocalRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl LocalRect {
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) const fn as_array(self) -> [f32; 4] {
        [self.x, self.y, self.w, self.h]
    }
}

/// Accumulated vector `Shape` + pointer-transparent text/image overlay elements for one frame.
pub(crate) struct CanvasOut {
    pub shape: Shape,
    pub overlays: Vec<El>,
}

impl CanvasOut {
    pub(crate) fn new() -> Self {
        Self {
            shape: Shape::with_capacity(256),
            overlays: Vec::with_capacity(64),
        }
    }

    pub(crate) fn fill_rect(&mut self, r: LocalRect, fill: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let s = std::mem::take(&mut self.shape);
        self.shape = s.rect(r.as_array(), fill);
    }

    pub(crate) fn fill_rounded_rect(&mut self, r: LocalRect, radius: f32, fill: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let s = std::mem::take(&mut self.shape);
        self.shape = s.rounded_rect(r.as_array(), radius, fill);
    }

    pub(crate) fn stroke_rect(&mut self, r: LocalRect, stroke_w: f32, stroke: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let path = Path::new()
            .move_to([r.x, r.y])
            .line_to([r.x + r.w, r.y])
            .line_to([r.x + r.w, r.y + r.h])
            .line_to([r.x, r.y + r.h])
            .close();
        self.stroke_path(&path, stroke_w, stroke);
    }

    pub(crate) fn fill_stroke_rect(
        &mut self,
        r: LocalRect,
        fill: Color,
        stroke_w: f32,
        stroke: Color,
    ) {
        self.fill_rect(r, fill);
        if stroke_w > 0.0 {
            self.stroke_rect(r, stroke_w, stroke);
        }
    }

    pub(crate) fn fill_stroke_rounded_rect(
        &mut self,
        r: LocalRect,
        radius: f32,
        fill: Color,
        stroke_w: f32,
        stroke: Color,
    ) {
        self.fill_rounded_rect(r, radius, fill);
        if stroke_w > 0.0 {
            let path = rounded_rect_path(r, radius);
            self.stroke_path(&path, stroke_w, stroke);
        }
    }

    pub(crate) fn fill_stroke_circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: Color,
        stroke_w: f32,
        stroke: Color,
    ) {
        let rect = LocalRect::new(cx - r, cy - r, r * 2.0, r * 2.0);
        if fill.a > 0.0 {
            self.fill_rounded_rect(rect, r, fill);
        }
        if stroke_w > 0.0 {
            let path = circle_path(cx, cy, r);
            self.stroke_path(&path, stroke_w, stroke);
        }
    }

    pub(crate) fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Color) {
        let s = std::mem::take(&mut self.shape);
        self.shape = s.line(a, b, width, LineCap::Butt, color);
    }

    pub(crate) fn fill_path(&mut self, path: &Path, color: Color) {
        let s = std::mem::take(&mut self.shape);
        self.shape = s.fill_path(path, color);
    }

    pub(crate) fn stroke_path(&mut self, path: &Path, width: f32, color: Color) {
        let s = std::mem::take(&mut self.shape);
        self.shape = s.stroke_path(path, width, LineCap::Butt, color);
    }

    pub(crate) fn stroke_path_dashed(
        &mut self,
        path: &Path,
        width: f32,
        dashes: &[f32],
        color: Color,
    ) {
        let style = StrokeStyle::new()
            .with_cap(LineCap::Butt)
            .with_dash_array(dashes);
        let s = std::mem::take(&mut self.shape);
        self.shape = s.stroke_path_styled(path, width, &style, color);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_text(
        &mut self,
        r: LocalRect,
        content: &str,
        family: &str,
        size_px: f32,
        weight: f32,
        color: Color,
        align: Align,
    ) {
        if content.is_empty() || r.w <= 1.0 || r.h <= 1.0 {
            return;
        }
        let clamped_size = size_px.max(5.5);
        let style = diagram_text_style(family, clamped_size, weight, clamped_size * 1.18);
        let node = el().absolute(r.x, r.y).size(r.w, r.h).clip_soft(0.0).child(
            text(content.to_owned())
                .font(style)
                .color(color)
                .wrap()
                .align(align)
                .align_y(Align::Center)
                .w_full()
                .h_full(),
        );
        self.overlays.push(node);
    }
}

/// Build an approximate circle [`Path`] using 4 cubic Bezier quadrants.
pub(crate) fn circle_path(cx: f32, cy: f32, r: f32) -> Path {
    let k = r * 0.552_284_8;
    Path::new()
        .move_to([cx + r, cy])
        .cubic_to([cx + r, cy + k], [cx + k, cy + r], [cx, cy + r])
        .cubic_to([cx - k, cy + r], [cx - r, cy + k], [cx - r, cy])
        .cubic_to([cx - r, cy - k], [cx - k, cy - r], [cx, cy - r])
        .cubic_to([cx + k, cy - r], [cx + r, cy - k], [cx + r, cy])
        .close()
}

/// Build a closed rounded-rectangle [`Path`].
pub(crate) fn rounded_rect_path(r: LocalRect, radius: f32) -> Path {
    let rad = radius.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
    if rad <= 0.25 {
        return Path::new()
            .move_to([r.x, r.y])
            .line_to([r.x + r.w, r.y])
            .line_to([r.x + r.w, r.y + r.h])
            .line_to([r.x, r.y + r.h])
            .close();
    }
    let k = rad * 0.552_284_8;
    let x0 = r.x;
    let y0 = r.y;
    let x1 = r.x + r.w;
    let y1 = r.y + r.h;
    Path::new()
        .move_to([x0 + rad, y0])
        .line_to([x1 - rad, y0])
        .cubic_to([x1 - rad + k, y0], [x1, y0 + rad - k], [x1, y0 + rad])
        .line_to([x1, y1 - rad])
        .cubic_to([x1, y1 - rad + k], [x1 - rad + k, y1], [x1 - rad, y1])
        .line_to([x0 + rad, y1])
        .cubic_to([x0 + rad - k, y1], [x0, y1 - rad + k], [x0, y1 - rad])
        .line_to([x0, y0 + rad])
        .cubic_to([x0, y0 + rad - k], [x0 + rad - k, y0], [x0 + rad, y0])
        .close()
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
    pub dynamic_target_step: Option<String>,
    pub snapped_port: Option<(String, Side, Option<u16>)>,
}

pub(super) fn to_screen(camera: Camera, pt: Point) -> [f32; 2] {
    let local = camera.world_to_local(pt);
    [snap_px(local.x), snap_px(local.y)]
}

pub(super) fn rect_to_screen(camera: Camera, rect: Rect) -> LocalRect {
    let local = camera.world_rect_to_local(rect);
    let x0 = snap_px(local.x);
    let y0 = snap_px(local.y);
    let x1 = snap_px(local.x + local.width);
    let y1 = snap_px(local.y + local.height);
    LocalRect::new(x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0))
}

/// Layout rectangle of the overview minimap in canvas-local coordinates.
pub(crate) fn minimap_bounds(viewport_w: f32, viewport_h: f32) -> LocalRect {
    let w = 216.0_f32;
    let h = 136.0_f32;
    let pad = 14.0_f32;
    LocalRect::new(
        (viewport_w - w - pad).max(pad),
        (viewport_h - h - pad).max(pad),
        w,
        h,
    )
}

#[derive(Clone, Copy)]
struct MinimapTransform {
    bounds: LocalRect,
    inner_x: f32,
    inner_y: f32,
    scale: f32,
}

impl MinimapTransform {
    fn world_to_screen(self, pt: Point) -> [f32; 2] {
        [
            self.inner_x + pt.x as f32 * self.scale,
            self.inner_y + pt.y as f32 * self.scale,
        ]
    }
}

fn minimap_transform(viewport_w: f32, viewport_h: f32, frame: &Frame) -> MinimapTransform {
    let bounds = minimap_bounds(viewport_w, viewport_h);
    let pad = 10.0_f32;
    let avail_w = (bounds.w - pad * 2.0).max(1.0);
    let avail_h = (bounds.h - pad * 2.0).max(1.0);
    let scale = (avail_w / frame.width.max(1.0) as f32).min(avail_h / frame.height.max(1.0) as f32);
    let drawn_w = frame.width as f32 * scale;
    let drawn_h = frame.height as f32 * scale;
    let inner_x = bounds.x + (bounds.w - drawn_w) * 0.5;
    let inner_y = bounds.y + (bounds.h - drawn_h) * 0.5;
    MinimapTransform {
        bounds,
        inner_x,
        inner_y,
        scale,
    }
}

/// Map a canvas-local pointer position inside the minimap to world coordinates.
pub(crate) fn minimap_screen_to_world(
    viewport_w: f32,
    viewport_h: f32,
    frame: &Frame,
    local_x: f32,
    local_y: f32,
) -> Point {
    let tf = minimap_transform(viewport_w, viewport_h, frame);
    let wx = f64::from((local_x - tf.inner_x) / tf.scale.max(1e-6));
    let wy = f64::from((local_y - tf.inner_y) / tf.scale.max(1e-6));
    Point::new(wx.clamp(0.0, frame.width), wy.clamp(0.0, frame.height))
}

fn visible_world_rect(viewport_w: f32, viewport_h: f32, camera: Camera) -> Rect {
    let tl = camera.local_to_world(Point::ZERO);
    let br = camera.local_to_world(Point::new(f64::from(viewport_w), f64::from(viewport_h)));
    let pad = 160.0 / camera.zoom.max(0.25);
    Rect::new(
        tl.x - pad,
        tl.y - pad,
        (br.x - tl.x) + pad * 2.0,
        (br.y - tl.y) + pad * 2.0,
    )
}

fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && a.right() >= b.x && a.y <= b.bottom() && a.bottom() >= b.y
}

fn path_intersects(points: &[Point], view: Rect) -> bool {
    if points.is_empty() {
        return false;
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for pt in points {
        min_x = min_x.min(pt.x);
        min_y = min_y.min(pt.y);
        max_x = max_x.max(pt.x);
        max_y = max_y.max(pt.y);
    }
    let margin = 48.0;
    rect_intersects(
        Rect::new(
            min_x - margin,
            min_y - margin,
            (max_x - min_x) + margin * 2.0,
            (max_y - min_y) + margin * 2.0,
        ),
        view,
    )
}

/// Build the vector [`Shape`] and pointer-transparent overlay elements for the flowchart canvas.
pub(crate) fn paint_canvas(
    viewport_w: f32,
    viewport_h: f32,
    state: &CanvasPaintState<'_>,
) -> CanvasOut {
    let mut out = CanvasOut::new();
    let layout = state.layout;
    let (left_gutter, right_gutter) = opc_gutters(state.off_page_connectors);
    let extra_w = left_gutter + right_gutter;
    let frame = Frame {
        width: layout.frame.width + extra_w,
        height: layout.frame.height,
        title: Rect::new(
            layout.frame.title.x,
            layout.frame.title.y,
            layout.frame.title.width + extra_w,
            layout.frame.title.height,
        ),
        logo: layout.frame.logo,
        code: Rect::new(
            layout.frame.code.x + extra_w,
            layout.frame.code.y,
            layout.frame.code.width,
            layout.frame.code.height,
        ),
        lanes: layout
            .frame
            .lanes
            .iter()
            .map(|l| flow_core::LaneBox {
                id: l.id.clone(),
                name: l.name.clone(),
                header: l.header,
                rect: Rect::new(l.rect.x, l.rect.y, l.rect.width + extra_w, l.rect.height),
            })
            .collect(),
    };
    let content_camera = Camera {
        offset: Point::new(
            state.camera.offset.x + left_gutter * state.camera.zoom,
            state.camera.offset.y,
        ),
        zoom: state.camera.zoom,
    };
    let visible_world = visible_world_rect(viewport_w, viewport_h, content_camera);
    let steps_map: HashMap<&str, &flow_core::Step> = state
        .flow
        .steps
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();

    // 1. Elevated white page sheet with soft drop shadow
    paint_page_sheet(state.camera, &frame, &mut out);

    // 2. Optional faint column/row alignment hairlines
    paint_alignment_guides(content_camera, layout, state.show_grid, &mut out);

    // 3. Template frame, header, and swimlanes
    paint_frame(
        state.camera,
        state.flow,
        &frame,
        &SOP_TEMPLATE,
        state.logo_cache,
        state.editing_lane,
        state.editing_field,
        state.selected_header_field,
        state.hovered_logo,
        &mut out,
    );

    // 4. Visio-style swimlane ownership, selection, and insertion feedback
    paint_swimlane_overlays(
        state.camera,
        &frame,
        state.selected_lane,
        state.active_container_lanes,
        state.dragging_over_lane,
        state.lane_insert_index,
        &mut out,
    );

    // 4b. Multi-page dashed column break lines
    paint_page_breaks(content_camera, layout, state.page_break_cols, &mut out);

    // 5. Hovered or actively dragged column/row spacing corridor highlight
    if let Some(ref gap) = state.gap_indicator {
        paint_gap_indicator(content_camera, layout, gap, &mut out);
    }

    // 6. Connectors (orthogonal routed paths + crossing jump arcs + arrowheads)
    for (idx, line) in state.flow.lines.iter().enumerate() {
        let Some(points) = layout.line_paths.get(idx) else {
            continue;
        };
        if !path_intersects(points, visible_world) {
            continue;
        }
        let selected = state.selection.contains(&line.id);
        let hops = state.hops.get(idx).map_or(&[][..], Vec::as_slice);
        paint_connector(content_camera, points, hops, selected, &mut out);
    }

    // 6b. Connector labels in a second pass
    for (idx, line) in state.flow.lines.iter().enumerate() {
        let Some(points) = layout.line_paths.get(idx) else {
            continue;
        };
        if !path_intersects(points, visible_world) {
            continue;
        }
        let Some(label) = line.label.as_deref() else {
            continue;
        };
        paint_connector_label(
            content_camera,
            points,
            label,
            line.label_offset,
            line.effective_font(),
            line.effective_font_size(),
            line.effective_bold(),
            state.dragging_line_label == Some(line.id.as_str()),
            &mut out,
        );
    }

    // 7. Steps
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
            &mut out,
        );

        if state.connect_source_step == Some(step.id.as_str()) {
            paint_connect_source_ring(content_camera, rect, &mut out);
        }
    }

    // 7b. Off-Page Connector badges
    paint_off_page_connectors(
        state.camera,
        state.flow,
        frame.width,
        left_gutter,
        layout,
        state.off_page_connectors,
        &mut out,
    );

    // 8. AutoConnect hover arrows & mini-menu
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
            state.camera,
            state.flow,
            layout,
            step,
            step_rect,
            active_side,
            &mut out,
        );
    }

    // 9. Live connection drag preview
    if let Some(ref preview) = state.connection_preview {
        paint_preview_line(state.camera, &preview.path, &mut out);
    }

    // 10. Spatial grid drop target preview
    if let Some(ref drop_preview) = state.slot_drop_preview {
        paint_drop_target_preview(
            state.camera,
            state.flow,
            layout,
            &drop_preview.target,
            drop_preview.shape_kind,
            drop_preview.is_swap,
            &mut out,
        );
    }

    // 11. Marquee selection box
    if let Some(marquee) = state.marquee_world {
        let r = rect_to_screen(state.camera, marquee);
        out.fill_stroke_rounded_rect(r, 2.0, color_accent_soft(), 1.5, color_accent());
    }

    // 12. Overview minimap overlay
    if state.show_minimap {
        paint_minimap(
            viewport_w,
            viewport_h,
            state.camera,
            state.flow,
            layout,
            &mut out,
        );
    }

    out
}
