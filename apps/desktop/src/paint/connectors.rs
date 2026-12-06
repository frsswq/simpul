//! Orthogonal connector, crossing jump arc, arrowhead, label, and grip painting.

use flow_core::style::{ARROW_SIZE, STROKE};
use flow_core::{HOP_RADIUS, Hop, Point, line_label_point};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, FontWeight, PathBuilder, Pixels, TextAlign, Window,
    fill, point, px, quad, size,
};

use super::{color_accent, color_ink, color_paper, paint_wrapped_text, to_screen};
use crate::camera::Camera;
use crate::canvas_geom::line_segment_handles;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_connector(
    viewport: Bounds<Pixels>,
    camera: Camera,
    points: &[Point],
    hops: &[Hop],
    label: Option<&str>,
    label_font: &str,
    label_font_size: f64,
    label_bold: bool,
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
        let font_size = (label_font_size * camera.zoom).max(7.0) as f32;
        let pill_w = px((text.len() as f32 * font_size * 0.55 + 10.0).max(20.0));
        let pill_h = px(font_size * 1.35 + 2.0);
        let pill = Bounds::new(
            point(sp.x - pill_w * 0.5, sp.y - pill_h * 0.5),
            size(pill_w, pill_h),
        );
        let weight = if label_bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        window.paint_quad(fill(pill, color_paper()));
        paint_wrapped_text(
            pill,
            text,
            label_font,
            font_size,
            weight,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Selected line endpoint handles (reconnect) and segment midpoint handles (manual pathing)
    if selected {
        for handle in line_segment_handles(points) {
            let sp = to_screen(viewport, camera, handle.midpoint);
            let half = px(3.5);
            window.paint_quad(quad(
                Bounds::new(
                    point(sp.x - half, sp.y - half),
                    size(half * 2.0, half * 2.0),
                ),
                Corners::all(px(1.5)),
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

pub(super) fn paint_preview_line(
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

fn signum_zero(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}
