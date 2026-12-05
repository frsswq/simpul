//! Custom GPUI `canvas()` painting routines for the swimlane flowchart viewport and minimap.

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use std::hash::{Hash as _, Hasher as _};

use flow_core::style::{
    ARROW_SIZE, CODE_FONT_SIZE, DOCUMENT_FONT_SIZE, FONT, FRAME_STROKE, LANE_FONT, LANE_FONT_SIZE,
    LINE_FONT_SIZE, NUMBER_FONT_SIZE, STEP_FONT_SIZE, STROKE, SUBPROCESS_BAR, TEXT_SPACING,
    TITLE_FONT, TITLE_FONT_SIZE,
};
use flow_core::{
    End, Flow, Frame, HOP_RADIUS, Hop, Point, Rect, Side, Step, StepKind, document_box, end_point,
    frame_of, line_hops, line_label_point, logo_place, logo_svg, number_box, route_all_lines,
    shows_number, step_by_id, template_for,
};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, Font, FontFeatures, FontStyle, FontWeight, Hsla,
    PathBuilder, Pixels, Point as GpuiPoint, SharedString, TextAlign, TextRun,
    TransformationMatrix, Window, fill, point, px, quad, radians, rgb, rgba, size,
};

use crate::camera::{Camera, snap_px};
use crate::canvas_geom::{
    AutoConnectGeometry, ResizeHandle, autoconnect_geometry, autoconnect_menu_items, segment_grips,
};

/// Palette of colors matching `flow-core::style` and Visio-inspired editor accents.
pub fn color_ink() -> Hsla {
    rgb(0x000000).into()
}
pub fn color_paper() -> Hsla {
    rgb(0xFFFFFF).into()
}
pub fn color_canvas_bg() -> Hsla {
    rgb(0xF5F7FA).into()
}
pub fn color_grid_dot() -> Hsla {
    rgb(0xD5DCE6).into()
}
pub fn color_frame_line() -> Hsla {
    rgb(0xD9D9D9).into()
}
pub fn color_lane_divider() -> Hsla {
    rgb(0x808080).into()
}
pub fn color_logo() -> Hsla {
    rgb(0x1D3863).into()
}
pub fn color_accent() -> Hsla {
    rgb(0x2563EB).into()
}
pub fn color_accent_soft() -> Hsla {
    rgba(0x2563EB24).into()
}
pub fn color_danger() -> Hsla {
    rgb(0xDC2626).into()
}
pub fn color_muted_border() -> Hsla {
    rgb(0xCBD5E1).into()
}

/// Snapshot of editor overlay state painted onto the canvas in one pass.
pub struct CanvasPaintState<'a> {
    pub flow: &'a Flow,
    pub camera: Camera,
    pub selection: &'a HashSet<String>,
    pub editing_step: Option<&'a str>,
    pub hovered_step: Option<&'a str>,
    pub hovered_arrow: Option<(&'a str, Side)>,
    pub autoconnect_target: Option<&'a str>,
    pub connection_preview: Option<ConnectionPreview>,
    pub marquee_world: Option<Rect>,
    pub palette_ghost: Option<(StepKind, Point)>,
    pub live_bend_drag: Option<(&'a str, Vec<Point>)>,
    pub show_minimap: bool,
}

#[derive(Debug, Clone)]
pub struct ConnectionPreview {
    pub path: Vec<Point>,
    pub target_step: Option<String>,
}

/// Minimap rectangle in viewport-local coordinates, used for both painting and pointer hit-testing.
pub fn minimap_bounds(viewport: Bounds<Pixels>) -> Bounds<Pixels> {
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
pub struct MinimapTransform {
    pub bounds: Bounds<Pixels>,
    pub world_min: Point,
    pub scale: f64,
    pub pad: f64,
}

pub fn minimap_transform(viewport: Bounds<Pixels>, frame: &Frame) -> MinimapTransform {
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
    pub fn world_to_screen(self, pt: Point) -> GpuiPoint<Pixels> {
        let ox = f64::from(self.bounds.origin.x) + self.pad;
        let oy = f64::from(self.bounds.origin.y) + self.pad;
        point(
            px((ox + (pt.x - self.world_min.x) * self.scale) as f32),
            px((oy + (pt.y - self.world_min.y) * self.scale) as f32),
        )
    }

    pub fn screen_to_world(self, screen: GpuiPoint<Pixels>) -> Point {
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

fn rect_to_screen(viewport: Bounds<Pixels>, camera: Camera, rect: Rect) -> Bounds<Pixels> {
    let tl = to_screen(viewport, camera, Point::new(rect.x, rect.y));
    let br = to_screen(viewport, camera, Point::new(rect.right(), rect.bottom()));
    Bounds::new(
        tl,
        size((br.x - tl.x).max(px(1.0)), (br.y - tl.y).max(px(1.0))),
    )
}

/// Paint the entire flowchart canvas, including template frame, shapes, connectors, overlays, and minimap.
pub fn paint_canvas(
    viewport: Bounds<Pixels>,
    state: &CanvasPaintState<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    // 1. Canvas background and subtle dot grid
    window.paint_quad(fill(viewport, color_canvas_bg()));
    paint_grid(viewport, state.camera, window);

    let frame = frame_of(state.flow);
    let template = template_for(&state.flow.template);

    // 2. Template frame (title bar, logo box, vector logo, code, swimlanes, vertical headers, dashed dividers)
    paint_frame(
        viewport,
        state.camera,
        state.flow,
        &frame,
        template,
        window,
        cx,
    );

    // 3. Connectors with obstacle avoidance, crossing jump arcs, arrowheads, labels, and grips
    let steps_map = step_by_id(state.flow);
    let mut paths = route_all_lines(state.flow);
    if let Some((drag_id, ref drag_path)) = state.live_bend_drag
        && let Some(idx) = state.flow.lines.iter().position(|l| l.id == drag_id)
    {
        paths[idx].clone_from(drag_path);
    }
    let hops = if state.live_bend_drag.is_some() {
        vec![Vec::new(); paths.len()]
    } else {
        line_hops(&paths)
    };

    for (index, line) in state.flow.lines.iter().enumerate() {
        let selected = state.selection.contains(&line.id);
        paint_connector(
            viewport,
            state.camera,
            &paths[index],
            &hops[index],
            line.label.as_deref(),
            selected,
            window,
            cx,
        );
    }

    // 4. Steps (shapes, text, number boxes, documents, selection handles, connection points, pins)
    for step in &state.flow.steps {
        let selected = state.selection.contains(&step.id);
        let editing = state.editing_step == Some(step.id.as_str());
        let is_target = state.autoconnect_target == Some(step.id.as_str())
            || state
                .connection_preview
                .as_ref()
                .and_then(|p| p.target_step.as_deref())
                == Some(step.id.as_str());
        let show_ports = selected
            || state.hovered_step == Some(step.id.as_str())
            || state.connection_preview.is_some();

        paint_step(
            viewport,
            state.camera,
            step,
            StepPaintFlags {
                selected,
                editing,
                is_target,
                show_ports,
            },
            window,
            cx,
        );
    }

    // 5. AutoConnect hover arrows and 4-shape mini menu
    if let Some(hovered_id) = state.hovered_step
        && state.editing_step != Some(hovered_id)
        && let Some(step) = steps_map.get(hovered_id)
    {
        let active_side = state
            .hovered_arrow
            .and_then(|(id, side)| (id == hovered_id).then_some(side));
        paint_autoconnect(viewport, state.camera, step, active_side, window);
    }

    // 6. Live connection drag preview
    if let Some(ref preview) = state.connection_preview {
        paint_preview_line(viewport, state.camera, &preview.path, window);
    }

    // 7. Palette drag ghost preview
    if let Some((kind, world_center)) = state.palette_ghost {
        let (w, h) = kind.default_size();
        let rect = Rect::new(world_center.x - w / 2.0, world_center.y - h / 2.0, w, h);
        paint_shape_outline(
            viewport,
            state.camera,
            rect,
            kind,
            color_accent_soft(),
            color_accent(),
            1.5,
            window,
        );
    }

    // 8. Marquee selection box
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

    // 9. Overview minimap overlay (Rule F5: hidden by default)
    if state.show_minimap {
        paint_minimap(viewport, state.camera, state.flow, &frame, &paths, window);
    }
}

fn paint_grid(viewport: Bounds<Pixels>, camera: Camera, window: &mut Window) {
    let mut step = 20.0 * camera.zoom;
    while step < 12.0 {
        step *= 2.0;
    }
    if step < 8.0 {
        return;
    }
    let ox = f64::from(viewport.origin.x);
    let oy = f64::from(viewport.origin.y);
    let w = f64::from(viewport.size.width);
    let h = f64::from(viewport.size.height);

    let start_x = camera.offset.x.rem_euclid(step);
    let start_y = camera.offset.y.rem_euclid(step);
    let dot_color = color_grid_dot();
    let dot_size = px(1.5);

    let mut y = start_y;
    while y < h {
        let mut x = start_x;
        while x < w {
            let dot_bounds = Bounds::new(
                point(px((ox + x).round() as f32), px((oy + y).round() as f32)),
                size(dot_size, dot_size),
            );
            window.paint_quad(fill(dot_bounds, dot_color));
            x += step;
        }
        y += step;
    }
}

fn paint_frame(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    frame: &Frame,
    template: &flow_core::Template,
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

    // vector logo rendered via SVG
    let mark = logo_place(frame.logo, &template.logo);
    let mark_bounds = rect_to_screen(viewport, camera, mark);
    let logo_xml = logo_svg(&template.logo);
    let _ = window.paint_svg(
        mark_bounds,
        SharedString::from("brand-template-logo"),
        Some(logo_xml.as_bytes()),
        TransformationMatrix::unit(),
        color_logo(),
        cx,
    );

    // Title text (Georgia 18 px bold centered)
    let title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    if !title.is_empty() {
        let pad_left = (frame.logo.width + 40.0) * camera.zoom;
        let pad_right = (frame.code.width + 40.0) * camera.zoom;
        let text_bounds = Bounds::new(
            point(
                title_bounds.origin.x + px(pad_left as f32),
                title_bounds.origin.y,
            ),
            size(
                (title_bounds.size.width - px((pad_left + pad_right) as f32)).max(px(10.0)),
                title_bounds.size.height,
            ),
        );
        paint_wrapped_text(
            text_bounds,
            title,
            TITLE_FONT,
            (TITLE_FONT_SIZE * camera.zoom) as f32,
            FontWeight::BOLD,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Code text (Georgia 17 px bold right-aligned, no border)
    let code = flow
        .fields
        .get(template.code_field)
        .map_or("", String::as_str);
    if !code.is_empty() {
        let code_bounds = rect_to_screen(viewport, camera, frame.code);
        let pad_right = px((20.0 * camera.zoom) as f32);
        let text_bounds = Bounds::new(
            code_bounds.origin,
            size(
                (code_bounds.size.width - pad_right).max(px(10.0)),
                code_bounds.size.height,
            ),
        );
        paint_wrapped_text(
            text_bounds,
            code,
            TITLE_FONT,
            (CODE_FONT_SIZE * camera.zoom) as f32,
            FontWeight::BOLD,
            color_ink(),
            TextAlign::Right,
            window,
            cx,
        );
    }

    // Swimlanes
    for lane in &frame.lanes {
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

        // Bottom-to-top vertical lane header via rotated SVG (`paint_svg` + `TransformationMatrix::rotate`)
        if !lane.name.is_empty() {
            paint_vertical_lane_header(header_bounds, &lane.name, camera.zoom, window, cx);
        }

        // 1 px dashed grey divider at the top of the lane body (Rule A6)
        let div_start = to_screen(
            viewport,
            camera,
            Point::new(lane.header.right(), lane.rect.y),
        );
        let div_end = to_screen(viewport, camera, Point::new(lane.rect.right(), lane.rect.y));
        let dash_on = px((5.0 * camera.zoom).max(2.0) as f32);
        let dash_off = px((3.5 * camera.zoom).max(2.0) as f32);
        let mut pb = PathBuilder::stroke(px((1.0 * camera.zoom).max(1.0) as f32))
            .dash_array(&[dash_on, dash_off]);
        pb.move_to(div_start);
        pb.line_to(div_end);
        if let Ok(path) = pb.build() {
            window.paint_path(path, color_lane_divider());
        }
    }
}

/// Render a lane name reading bottom-to-top using an inline SVG rotated -90 degrees.
fn paint_vertical_lane_header(
    header_bounds: Bounds<Pixels>,
    name: &str,
    zoom: f64,
    window: &mut Window,
    cx: &mut App,
) {
    let w_screen = f32::from(header_bounds.size.width);
    let h_screen = f32::from(header_bounds.size.height);
    if w_screen < 6.0 || h_screen < 6.0 {
        return;
    }

    // Render upright SVG sized (h_screen x w_screen) centered at header center, then rotate -90 deg.
    let svg_w = (h_screen - (12.0 * zoom as f32)).max(12.0);
    let svg_h = (w_screen - (8.0 * zoom as f32)).max(12.0);
    let font_size = (LANE_FONT_SIZE * zoom).clamp(6.0, 36.0);

    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{svg_w:.1}" height="{svg_h:.1}" viewBox="0 0 {svg_w:.1} {svg_h:.1}"><text x="{cx:.1}" y="{cy:.1}" fill="black" font-family="{LANE_FONT}, Carlito, DejaVu Sans, sans-serif" font-size="{font_size:.2}" font-weight="700" text-anchor="middle" dominant-baseline="central">{text}</text></svg>"#,
        cx = svg_w / 2.0,
        cy = svg_h / 2.0,
        text = xml_escape(name),
    );

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    svg.hash(&mut hasher);
    let cache_key = SharedString::from(format!("lane-hdr-{:x}", hasher.finish()));

    let center = header_bounds.center();
    let svg_bounds = Bounds::new(
        point(center.x - px(svg_w / 2.0), center.y - px(svg_h / 2.0)),
        size(px(svg_w), px(svg_h)),
    );
    let sf = window.scale_factor();
    let transform = TransformationMatrix::unit()
        .translate(center.scale(sf))
        .rotate(radians(-FRAC_PI_2))
        .translate(point(-center.x, -center.y).scale(sf));

    let _ = window.paint_svg(
        svg_bounds,
        cache_key,
        Some(svg.as_bytes()),
        transform,
        color_ink(),
        cx,
    );
}

#[derive(Debug, Clone, Copy)]
struct StepPaintFlags {
    selected: bool,
    editing: bool,
    is_target: bool,
    show_ports: bool,
}

fn paint_step(
    viewport: Bounds<Pixels>,
    camera: Camera,
    step: &Step,
    flags: StepPaintFlags,
    window: &mut Window,
    cx: &mut App,
) {
    let StepPaintFlags {
        selected,
        editing,
        is_target,
        show_ports,
    } = flags;
    let stroke_w = if selected { STROKE + 0.5 } else { STROKE };
    let border_color = if selected {
        color_accent()
    } else {
        color_ink()
    };
    paint_shape_outline(
        viewport,
        camera,
        step.rect(),
        step.kind,
        color_paper(),
        border_color,
        stroke_w,
        window,
    );

    // Red AutoConnect target highlight box (Rule D3)
    if is_target {
        let pad = 5.0;
        let highlight = Rect::new(
            step.x - pad,
            step.y - pad,
            step.width + pad * 2.0,
            step.height + pad * 2.0,
        );
        let bounds = rect_to_screen(viewport, camera, highlight);
        window.paint_quad(quad(
            bounds,
            Corners::all(px(2.0)),
            gpui::transparent_black(),
            Edges::all(px((2.0 * camera.zoom).max(1.5) as f32)),
            color_danger(),
            BorderStyle::Solid,
        ));
    }

    // Step text (hidden while inline Textarea editor is open)
    if !editing && !step.text.is_empty() {
        let inset_rect = match step.kind {
            StepKind::Decision => Rect::new(
                step.x + step.width * 0.16,
                step.y + step.height * 0.18,
                step.width * 0.68,
                step.height * 0.64,
            ),
            StepKind::Subprocess => Rect::new(
                step.x + step.width * SUBPROCESS_BAR + 3.0,
                step.y + 3.0,
                step.width * (1.0 - 2.0 * SUBPROCESS_BAR) - 6.0,
                step.height - 6.0,
            ),
            _ => Rect::new(
                step.x + TEXT_SPACING + 2.0,
                step.y + 3.0,
                step.width - (TEXT_SPACING + 2.0) * 2.0,
                step.height - 6.0,
            ),
        };
        let text_bounds = rect_to_screen(viewport, camera, inset_rect);
        paint_wrapped_text(
            text_bounds,
            &step.text,
            FONT,
            (STEP_FONT_SIZE * camera.zoom) as f32,
            FontWeight::NORMAL,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Top-left number box (Process steps only, Rule B2)
    if shows_number(step) {
        let nb = number_box(step);
        let nb_bounds = rect_to_screen(viewport, camera, nb);
        window.paint_quad(quad(
            nb_bounds,
            Corners::all(px(0.0)),
            color_paper(),
            Edges::all(px((STROKE * camera.zoom).max(1.0) as f32)),
            color_ink(),
            BorderStyle::Solid,
        ));
        if !step.number.is_empty() {
            paint_wrapped_text(
                nb_bounds,
                &step.number,
                FONT,
                (NUMBER_FONT_SIZE * camera.zoom) as f32,
                FontWeight::BOLD,
                color_ink(),
                TextAlign::Center,
                window,
                cx,
            );
        }
    }

    // Document overlay (88 x 50 wavy-bottom sheet at bottom-right, Rule B5)
    if let Some(ref doc_text) = step.document {
        let doc = document_box(step);
        paint_document_shape(viewport, camera, doc, window);
        let text_rect = Rect::new(
            doc.x + TEXT_SPACING,
            doc.y + 2.0,
            doc.width - TEXT_SPACING * 2.0,
            doc.height - 11.0,
        );
        paint_wrapped_text(
            rect_to_screen(viewport, camera, text_rect),
            doc_text,
            FONT,
            (DOCUMENT_FONT_SIZE * camera.zoom) as f32,
            FontWeight::NORMAL,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Small pin indicator at top-right when pinned (Rule B7)
    if step.pinned {
        let pin_pos = to_screen(viewport, camera, Point::new(step.x + step.width, step.y));
        let r = px(3.5);
        window.paint_quad(quad(
            Bounds::new(point(pin_pos.x - r, pin_pos.y - r), size(r * 2.0, r * 2.0)),
            Corners::all(r),
            color_accent(),
            Edges::all(px(1.0)),
            color_paper(),
            BorderStyle::Solid,
        ));
    }

    // 4 midpoint connection dots when hovered or connecting (Rule C1)
    if show_ports && !editing {
        for side in Side::ALL {
            let pt = end_point(
                step,
                &End {
                    step: step.id.clone(),
                    side,
                    at: 0.5,
                },
            );
            let sp = to_screen(viewport, camera, pt);
            let r = px(4.0);
            window.paint_quad(quad(
                Bounds::new(point(sp.x - r, sp.y - r), size(r * 2.0, r * 2.0)),
                Corners::all(r),
                color_paper(),
                Edges::all(px(1.5)),
                color_accent(),
                BorderStyle::Solid,
            ));
        }
    }

    // 8 resize handles on selected step (Rule B6)
    if selected && !editing {
        let rect = step.rect();
        for handle in ResizeHandle::ALL {
            let pos = to_screen(viewport, camera, handle.position(rect));
            let hs = px(4.0);
            window.paint_quad(quad(
                Bounds::new(point(pos.x - hs, pos.y - hs), size(hs * 2.0, hs * 2.0)),
                Corners::all(px(1.0)),
                color_paper(),
                Edges::all(px(1.5)),
                color_accent(),
                BorderStyle::Solid,
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_shape_outline(
    viewport: Bounds<Pixels>,
    camera: Camera,
    rect: Rect,
    kind: StepKind,
    fill_color: Hsla,
    stroke_color: Hsla,
    stroke_world: f64,
    window: &mut Window,
) {
    let bounds = rect_to_screen(viewport, camera, rect);
    let x = bounds.origin.x;
    let y = bounds.origin.y;
    let w = bounds.size.width;
    let h = bounds.size.height;
    let sw = px((stroke_world * camera.zoom).max(1.0) as f32);

    match kind {
        StepKind::Process => {
            window.paint_quad(quad(
                bounds,
                Corners::all(px(0.0)),
                fill_color,
                Edges::all(sw),
                stroke_color,
                BorderStyle::Solid,
            ));
        }
        StepKind::Subprocess => {
            window.paint_quad(quad(
                bounds,
                Corners::all(px(0.0)),
                fill_color,
                Edges::all(sw),
                stroke_color,
                BorderStyle::Solid,
            ));
            let bar = px(f32::from(w) * SUBPROCESS_BAR as f32);
            let mut pb = PathBuilder::stroke(sw);
            pb.move_to(point(x + bar, y));
            pb.line_to(point(x + bar, y + h));
            pb.move_to(point(x + w - bar, y));
            pb.line_to(point(x + w - bar, y + h));
            if let Ok(path) = pb.build() {
                window.paint_path(path, stroke_color);
            }
        }
        StepKind::Decision => {
            let pts = [
                point(x + w * 0.5, y),
                point(x + w, y + h * 0.5),
                point(x + w * 0.5, y + h),
                point(x, y + h * 0.5),
            ];
            let mut fill_pb = PathBuilder::fill();
            fill_pb.add_polygon(&pts, true);
            if let Ok(path) = fill_pb.build() {
                window.paint_path(path, fill_color);
            }
            let mut stroke_pb = PathBuilder::stroke(sw);
            stroke_pb.add_polygon(&pts, true);
            if let Ok(path) = stroke_pb.build() {
                window.paint_path(path, stroke_color);
            }
        }
        StepKind::Start | StepKind::End => {
            let radius = (h * 0.5).min(w * 0.5);
            let build_pill = |mut pb: PathBuilder| -> Option<gpui::Path> {
                pb.move_to(point(x + radius, y));
                pb.line_to(point(x + w - radius, y));
                pb.arc_to(
                    point(radius, radius),
                    px(0.0),
                    false,
                    true,
                    point(x + w - radius, y + h),
                );
                pb.line_to(point(x + radius, y + h));
                pb.arc_to(
                    point(radius, radius),
                    px(0.0),
                    false,
                    true,
                    point(x + radius, y),
                );
                pb.close();
                pb.build().ok()
            };
            if let Some(path) = build_pill(PathBuilder::fill()) {
                window.paint_path(path, fill_color);
            }
            if let Some(path) = build_pill(PathBuilder::stroke(sw)) {
                window.paint_path(path, stroke_color);
            }
        }
    }
}

fn paint_document_shape(viewport: Bounds<Pixels>, camera: Camera, doc: Rect, window: &mut Window) {
    let bounds = rect_to_screen(viewport, camera, doc);
    let x = bounds.origin.x;
    let y = bounds.origin.y;
    let w = bounds.size.width;
    let h = bounds.size.height;
    let base = y + h * 0.85;
    let bulge = h * 0.12;
    let sw = px((STROKE * camera.zoom).max(1.0) as f32);

    let build_doc = |mut pb: PathBuilder| -> Option<gpui::Path> {
        pb.move_to(point(x, y));
        pb.line_to(point(x + w, y));
        pb.line_to(point(x + w, base));
        pb.curve_to(
            point(x + w * 0.5, base),
            point(x + w * 0.75, base - bulge * 2.0),
        );
        pb.curve_to(point(x, base), point(x + w * 0.25, base + bulge * 2.0));
        pb.close();
        pb.build().ok()
    };

    if let Some(path) = build_doc(PathBuilder::fill()) {
        window.paint_path(path, color_paper());
    }
    if let Some(path) = build_doc(PathBuilder::stroke(sw)) {
        window.paint_path(path, color_ink());
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_connector(
    viewport: Bounds<Pixels>,
    camera: Camera,
    points: &[Point],
    hops: &[Hop],
    label: Option<&str>,
    selected: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if points.len() < 2 {
        return;
    }

    let stroke_color = if selected {
        color_accent()
    } else {
        color_ink()
    };
    let sw = px(((if selected { STROKE + 0.8 } else { STROKE }) * camera.zoom).max(1.2) as f32);
    let mut pb = PathBuilder::stroke(sw);

    for (index, &pt) in points.iter().enumerate() {
        let sp = to_screen(viewport, camera, pt);
        if index == 0 {
            pb.move_to(sp);
            continue;
        }
        let prev = points[index - 1];
        let dx = signum_zero(pt.x - prev.x);
        let dy = signum_zero(pt.y - prev.y);
        for hop in hops.iter().filter(|h| h.segment == index - 1) {
            let before = Point::new(hop.at.x - dx * HOP_RADIUS, hop.at.y - dy * HOP_RADIUS);
            let after = Point::new(hop.at.x + dx * HOP_RADIUS, hop.at.y + dy * HOP_RADIUS);
            let r = px((HOP_RADIUS * camera.zoom) as f32);
            let sweep = dx > 0.0 || dy > 0.0;
            pb.line_to(to_screen(viewport, camera, before));
            pb.arc_to(
                point(r, r),
                px(0.0),
                false,
                sweep,
                to_screen(viewport, camera, after),
            );
        }
        pb.line_to(sp);
    }

    if let Ok(path) = pb.build() {
        window.paint_path(path, stroke_color);
    }

    // Open V-shaped arrowhead at the end of the line (Rule A8)
    let tip_world = points[points.len() - 1];
    let prev_world = points[points.len() - 2];
    let vx = tip_world.x - prev_world.x;
    let vy = tip_world.y - prev_world.y;
    let len = vx.hypot(vy);
    if len > 1e-3 {
        let ux = vx / len;
        let uy = vy / len;
        let px_perp = -uy;
        let py_perp = ux;
        let arrow_len = ARROW_SIZE;
        let wing = ARROW_SIZE * 0.55;
        let left_wing = Point::new(
            tip_world.x - ux * arrow_len + px_perp * wing,
            tip_world.y - uy * arrow_len + py_perp * wing,
        );
        let right_wing = Point::new(
            tip_world.x - ux * arrow_len - px_perp * wing,
            tip_world.y - uy * arrow_len - py_perp * wing,
        );
        let mut arrow_pb = PathBuilder::stroke(sw);
        arrow_pb.move_to(to_screen(viewport, camera, left_wing));
        arrow_pb.line_to(to_screen(viewport, camera, tip_world));
        arrow_pb.line_to(to_screen(viewport, camera, right_wing));
        if let Ok(arrow_path) = arrow_pb.build() {
            window.paint_path(arrow_path, stroke_color);
        }
    }

    // Line label along the first segment (Rule C7)
    if let Some(text) = label
        && !text.is_empty()
        && let Some(anchor) = line_label_point(points)
    {
        let sp = to_screen(viewport, camera, anchor);
        let font_size = (LINE_FONT_SIZE * camera.zoom).max(7.0) as f32;
        let pill_w = px((text.len() as f32 * font_size * 0.55 + 10.0).max(20.0));
        let pill_h = px(font_size * 1.35 + 2.0);
        let pill = Bounds::new(
            point(sp.x - pill_w * 0.5, sp.y - pill_h * 0.5),
            size(pill_w, pill_h),
        );
        window.paint_quad(fill(pill, color_paper()));
        paint_wrapped_text(
            pill,
            text,
            FONT,
            font_size,
            FontWeight::NORMAL,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Selected line middle-segment grips & endpoint dots (Rule C6)
    if selected {
        for grip in segment_grips(points) {
            let sp = to_screen(viewport, camera, grip.center);
            let (gw, gh) = if grip.vertical {
                (px(8.0), px(18.0))
            } else {
                (px(18.0), px(8.0))
            };
            window.paint_quad(quad(
                Bounds::new(point(sp.x - gw * 0.5, sp.y - gh * 0.5), size(gw, gh)),
                Corners::all(px(4.0)),
                color_paper(),
                Edges::all(px(1.5)),
                color_accent(),
                BorderStyle::Solid,
            ));
        }

        for end_pt in [points[0], points[points.len() - 1]] {
            let sp = to_screen(viewport, camera, end_pt);
            let r = px(4.5);
            window.paint_quad(quad(
                Bounds::new(point(sp.x - r, sp.y - r), size(r * 2.0, r * 2.0)),
                Corners::all(r),
                color_accent(),
                Edges::all(px(1.5)),
                color_paper(),
                BorderStyle::Solid,
            ));
        }
    }
}

fn paint_preview_line(
    viewport: Bounds<Pixels>,
    camera: Camera,
    points: &[Point],
    window: &mut Window,
) {
    if points.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::stroke(px(2.0)).dash_array(&[px(6.0), px(4.0)]);
    for (idx, &pt) in points.iter().enumerate() {
        let sp = to_screen(viewport, camera, pt);
        if idx == 0 {
            pb.move_to(sp);
        } else {
            pb.line_to(sp);
        }
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color_accent());
    }
}

/// Paint Visio `AutoConnect` hover arrows around `step` and the 4-shape mini menu on `active_side`.
fn paint_autoconnect(
    viewport: Bounds<Pixels>,
    camera: Camera,
    step: &Step,
    active_side: Option<Side>,
    window: &mut Window,
) {
    for side in Side::ALL {
        let geom = autoconnect_geometry(step, side, camera.zoom);
        let arrow_bounds = rect_to_screen(viewport, camera, geom.arrow_rect);
        let x = arrow_bounds.origin.x;
        let y = arrow_bounds.origin.y;
        let w = arrow_bounds.size.width;
        let h = arrow_bounds.size.height;

        let tri = match side {
            Side::Right => [
                point(x + w * 0.2, y + h * 0.15),
                point(x + w * 0.85, y + h * 0.5),
                point(x + w * 0.2, y + h * 0.85),
            ],
            Side::Left => [
                point(x + w * 0.8, y + h * 0.15),
                point(x + w * 0.15, y + h * 0.5),
                point(x + w * 0.8, y + h * 0.85),
            ],
            Side::Bottom => [
                point(x + w * 0.15, y + h * 0.2),
                point(x + w * 0.85, y + h * 0.2),
                point(x + w * 0.5, y + h * 0.85),
            ],
            Side::Top => [
                point(x + w * 0.15, y + h * 0.8),
                point(x + w * 0.85, y + h * 0.8),
                point(x + w * 0.5, y + h * 0.15),
            ],
        };

        let mut pb = PathBuilder::fill();
        pb.add_polygon(&tri, true);
        if let Ok(path) = pb.build() {
            let color = if active_side == Some(side) {
                rgb(0x1D4ED8).into()
            } else {
                color_accent()
            };
            window.paint_path(path, color);
        }

        if active_side == Some(side) {
            paint_autoconnect_menu(viewport, camera, geom, window);
        }
    }
}

fn paint_autoconnect_menu(
    viewport: Bounds<Pixels>,
    camera: Camera,
    geom: AutoConnectGeometry,
    window: &mut Window,
) {
    let menu_bounds = rect_to_screen(viewport, camera, geom.menu_rect);
    window.paint_quad(quad(
        menu_bounds,
        Corners::all(px(6.0)),
        color_paper(),
        Edges::all(px(1.0)),
        color_muted_border(),
        BorderStyle::Solid,
    ));

    for (kind, item_world) in autoconnect_menu_items(geom, camera.zoom) {
        let item_bounds = rect_to_screen(viewport, camera, item_world);
        let pad = px(4.0);
        let icon_rect = Bounds::new(
            point(item_bounds.origin.x + pad, item_bounds.origin.y + pad),
            size(
                (item_bounds.size.width - pad * 2.0).max(px(4.0)),
                (item_bounds.size.height - pad * 2.0).max(px(4.0)),
            ),
        );
        paint_mini_shape_icon(icon_rect, kind, window);
    }
}

fn paint_mini_shape_icon(bounds: Bounds<Pixels>, kind: StepKind, window: &mut Window) {
    let x = bounds.origin.x;
    let y = bounds.origin.y;
    let w = bounds.size.width;
    let h = bounds.size.height;
    let sw = px(1.4);

    match kind {
        StepKind::Process => {
            let box_rect = Bounds::new(point(x, y + h * 0.18), size(w, h * 0.64));
            window.paint_quad(quad(
                box_rect,
                Corners::all(px(0.0)),
                color_paper(),
                Edges::all(sw),
                color_ink(),
                BorderStyle::Solid,
            ));
        }
        StepKind::Decision => {
            let pts = [
                point(x + w * 0.5, y),
                point(x + w, y + h * 0.5),
                point(x + w * 0.5, y + h),
                point(x, y + h * 0.5),
            ];
            let mut pb = PathBuilder::stroke(sw);
            pb.add_polygon(&pts, true);
            if let Ok(path) = pb.build() {
                window.paint_path(path, color_ink());
            }
        }
        StepKind::Subprocess => {
            let box_rect = Bounds::new(point(x, y + h * 0.18), size(w, h * 0.64));
            window.paint_quad(quad(
                box_rect,
                Corners::all(px(0.0)),
                color_paper(),
                Edges::all(sw),
                color_ink(),
                BorderStyle::Solid,
            ));
            let bar = w * 0.18;
            let mut pb = PathBuilder::stroke(sw);
            pb.move_to(point(x + bar, box_rect.origin.y));
            pb.line_to(point(x + bar, box_rect.origin.y + box_rect.size.height));
            pb.move_to(point(x + w - bar, box_rect.origin.y));
            pb.line_to(point(x + w - bar, box_rect.origin.y + box_rect.size.height));
            if let Ok(path) = pb.build() {
                window.paint_path(path, color_ink());
            }
        }
        StepKind::Start | StepKind::End => {
            let pill_h = h * 0.55;
            let pill_y = y + (h - pill_h) * 0.5;
            let radius = pill_h * 0.5;
            let mut pb = PathBuilder::stroke(sw);
            pb.move_to(point(x + radius, pill_y));
            pb.line_to(point(x + w - radius, pill_y));
            pb.arc_to(
                point(radius, radius),
                px(0.0),
                false,
                true,
                point(x + w - radius, pill_y + pill_h),
            );
            pb.line_to(point(x + radius, pill_y + pill_h));
            pb.arc_to(
                point(radius, radius),
                px(0.0),
                false,
                true,
                point(x + radius, pill_y),
            );
            pb.close();
            if let Ok(path) = pb.build() {
                window.paint_path(path, color_ink());
            }
        }
    }
}

fn paint_minimap(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    frame: &Frame,
    paths: &[Vec<Point>],
    window: &mut Window,
) {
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
    for path in paths {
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
        let tl = tf.world_to_screen(Point::new(step.x, step.y));
        let br = tf.world_to_screen(Point::new(step.x + step.width, step.y + step.height));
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

#[allow(clippy::too_many_arguments)]
fn paint_wrapped_text(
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

    let mut y = bounds.origin.y + (bounds.size.height - total_height) * 0.5;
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
}

fn xml_escape(text: &str) -> String {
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

fn signum_zero(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}
