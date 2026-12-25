//! Orthogonal connector, crossing jump arc, arrowhead, label, and grip painting.

use flow_core::{
    ARROW_SIZE, HOP_RADIUS, Hop, Point, STROKE, Waypoint, estimate_line_label_box,
    label_overlaps_path, line_label_center_with_offset, wrap_connector_label,
};
use rune::{Align, Path};

use super::{
    CanvasOut, LocalRect, color_accent, color_accent_soft, color_ink, color_paper, to_screen,
};
use crate::camera::Camera;
use crate::canvas_geom::line_segment_handles;
use crate::theme::{WEIGHT_BOLD, WEIGHT_NORMAL};

/// Append a smooth semicircular jump arc from `before` to `after` across a crossing segment.
fn push_hop_arc(
    path: Path,
    before: [f32; 2],
    after: [f32; 2],
    radius: f32,
    horizontal: bool,
) -> Path {
    // 4/3 * r cubic Bezier height produces an exact semicircle of radius `r`.
    let h = radius * 1.333_333_4;
    if horizontal {
        // Arch upward (-Y) over the crossed vertical line.
        path.cubic_to([before[0], before[1] - h], [after[0], after[1] - h], after)
    } else {
        // Arch rightward (+X) over the crossed horizontal line.
        path.cubic_to([before[0] + h, before[1]], [after[0] + h, after[1]], after)
    }
}

pub(super) fn paint_connector(
    camera: Camera,
    points: &[Point],
    hops: &[Hop],
    selected: bool,
    out: &mut CanvasOut,
) {
    if points.len() < 2 {
        return;
    }

    let stroke_color = if selected {
        color_accent()
    } else {
        color_ink()
    };
    let sw = (((if selected { STROKE + 0.8 } else { STROKE }) * camera.zoom).max(1.2)) as f32;
    let mut pb = Path::new();

    for (index, &pt) in points.iter().enumerate() {
        let sp = to_screen(camera, pt);
        if index == 0 {
            pb = pb.move_to(sp);
            continue;
        }
        let prev = points[index - 1];
        let dx = signum_zero(pt.x - prev.x);
        let dy = signum_zero(pt.y - prev.y);
        let horizontal = dy.abs() < 0.5;
        let hop_r = (HOP_RADIUS * camera.zoom) as f32;
        for hop in hops.iter().filter(|h| h.segment == index - 1) {
            let before = Point::new(hop.at.x - dx * HOP_RADIUS, hop.at.y - dy * HOP_RADIUS);
            let after = Point::new(hop.at.x + dx * HOP_RADIUS, hop.at.y + dy * HOP_RADIUS);
            let sb = to_screen(camera, before);
            let sa = to_screen(camera, after);
            pb = pb.line_to(sb);
            pb = push_hop_arc(pb, sb, sa, hop_r, horizontal);
        }
        pb = pb.line_to(sp);
    }

    out.stroke_path(&pb, sw, stroke_color);

    // Open V-shaped arrowhead at the end of the line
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
        let arrow_pb = Path::new()
            .move_to(to_screen(camera, left_wing))
            .line_to(to_screen(camera, tip_world))
            .line_to(to_screen(camera, right_wing));
        out.stroke_path(&arrow_pb, sw, stroke_color);
    }

    // Selected line endpoint handles (reconnect) and segment midpoint handles (manual pathing)
    if selected {
        for handle in line_segment_handles(points) {
            let sp = to_screen(camera, handle.midpoint);
            let half = 3.5_f32;
            out.fill_stroke_rounded_rect(
                LocalRect::new(sp[0] - half, sp[1] - half, half * 2.0, half * 2.0),
                1.5,
                color_paper(),
                1.5,
                color_accent(),
            );
        }
        for end_pt in [points[0], points[points.len() - 1]] {
            let sp = to_screen(camera, end_pt);
            out.fill_stroke_circle(sp[0], sp[1], 4.5, color_accent(), 1.5, color_paper());
        }
    }
}

/// Paint a connector's label text in a second pass after all connector strokes.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_connector_label(
    camera: Camera,
    points: &[Point],
    label: &str,
    label_offset: Option<Waypoint>,
    label_font: &str,
    label_font_size: f64,
    label_bold: bool,
    dragging: bool,
    out: &mut CanvasOut,
) {
    if label.is_empty() || points.len() < 2 {
        return;
    }
    let font_size = (label_font_size * camera.zoom).max(6.5) as f32;
    let zoom = camera.zoom.max(1e-6);
    let lines = wrap_connector_label(label, label_font_size, label_bold);
    let (pill_w_world, pill_h_world) = estimate_line_label_box(label, label_font_size, label_bold);
    let Some(anchor) =
        line_label_center_with_offset(points, pill_w_world, pill_h_world, label_offset)
    else {
        return;
    };
    let overlaps = label_overlaps_path(points, anchor, pill_w_world, pill_h_world);
    let sp = to_screen(camera, anchor);
    let pill_w = (pill_w_world * zoom).max(12.0) as f32;
    let pill_h = (pill_h_world * zoom).max(12.0) as f32;
    let pill = LocalRect::new(sp[0] - pill_w * 0.5, sp[1] - pill_h * 0.5, pill_w, pill_h);
    let text_w = pill_w + 6.0;
    let text_rect = LocalRect::new(sp[0] - text_w * 0.5, sp[1] - pill_h * 0.5, text_w, pill_h);
    let joined = lines.join("\n");

    if dragging {
        let bg = if overlaps {
            color_paper()
        } else {
            color_accent_soft()
        };
        out.fill_stroke_rounded_rect(pill, 3.0, bg, 1.0, color_accent());
    } else if overlaps {
        out.fill_rect(pill, color_paper());
    }

    out.push_text(
        text_rect,
        &joined,
        label_font,
        font_size,
        if label_bold {
            WEIGHT_BOLD
        } else {
            WEIGHT_NORMAL
        },
        color_ink(),
        Align::Center,
    );
}

pub(super) fn paint_preview_line(camera: Camera, points: &[Point], out: &mut CanvasOut) {
    if points.len() < 2 {
        return;
    }
    let mut pb = Path::new();
    for (idx, &pt) in points.iter().enumerate() {
        let sp = to_screen(camera, pt);
        if idx == 0 {
            pb = pb.move_to(sp);
        } else {
            pb = pb.line_to(sp);
        }
    }
    out.stroke_path_dashed(&pb, 2.0, &[6.0, 4.0], color_accent());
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
