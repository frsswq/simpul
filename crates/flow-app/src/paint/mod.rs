//! Custom GPUI `canvas()` painting routines for the swimlane flowchart viewport and minimap.

mod connectors;
mod shapes;

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use std::hash::{Hash as _, Hasher as _};

use flow_core::style::{
    CODE_FONT_SIZE, FRAME_STROKE, LANE_FONT, LANE_FONT_SIZE, TITLE_FONT, TITLE_FONT_SIZE,
};
use flow_core::{
    Flow, Frame, Point, Rect, Side, StepKind, frame_of, line_hops, logo_place, logo_svg,
    route_all_lines, step_by_id, template_for,
};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, Font, FontFeatures, FontStyle, FontWeight, Hsla,
    PathBuilder, Pixels, Point as GpuiPoint, SharedString, TextAlign, TextRun,
    TransformationMatrix, Window, fill, point, px, quad, radians, rgb, rgba, size,
};

use self::connectors::{paint_connector, paint_preview_line};
use self::shapes::{StepPaintFlags, paint_autoconnect, paint_shape_outline, paint_step};
use crate::camera::{Camera, snap_px};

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
