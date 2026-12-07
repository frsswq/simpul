//! Orthogonal connector, crossing jump arc, arrowhead, label, and grip painting.

use flow_core::{
    ARROW_SIZE, HOP_RADIUS, Hop, Point, STROKE, Waypoint, label_overlaps_path,
    line_label_center_with_offset, wrap_connector_label,
};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, Font, FontFeatures, FontStyle, FontWeight,
    PathBuilder, Pixels, SharedString, TextAlign, TextRun, Window, fill, point, px, quad, size,
};

use super::{
    color_accent, color_accent_soft, color_ink, color_paper, paint_wrapped_text, to_screen,
};
use crate::camera::Camera;
use crate::canvas_geom::line_segment_handles;

pub(super) fn paint_connector(
    viewport: Bounds<Pixels>,
    camera: Camera,
    points: &[Point],
    hops: &[Hop],
    selected: bool,
    window: &mut Window,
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

/// Paint a connector's label text in a second pass after all connector strokes.
///
/// Labels placed cleanly beside the connector render with a transparent background so the
/// stroke stays unbroken; a tight white knockout pill is painted only when the label overlaps
/// the connector path (or a subtle accent frame is shown while dragging the label).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_connector_label(
    viewport: Bounds<Pixels>,
    camera: Camera,
    points: &[Point],
    label: &str,
    label_offset: Option<Waypoint>,
    label_font: &str,
    label_font_size: f64,
    label_bold: bool,
    dragging: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if label.is_empty() || points.len() < 2 {
        return;
    }
    let font_size = (label_font_size * camera.zoom).max(6.5) as f32;
    let zoom = camera.zoom.max(1e-6);
    let zoom_f32 = zoom as f32;
    // Same wrapping as the SVG/PDF exports, so a long label never runs across the lane.
    let lines = wrap_connector_label(label, label_font_size, label_bold);
    let line_count = lines.len().max(1);
    let weight = if label_bold {
        FontWeight::BOLD
    } else {
        FontWeight::NORMAL
    };
    let font = Font {
        family: SharedString::from(label_font.to_owned()),
        features: FontFeatures::default(),
        fallbacks: None,
        weight,
        style: FontStyle::Normal,
    };
    let measured_w: f32 = lines
        .iter()
        .map(|line| {
            let run = TextRun {
                len: line.len(),
                font: font.clone(),
                color: color_ink(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .shape_line(
                        SharedString::from(line.clone()),
                        px(font_size),
                        &[run],
                        None,
                    )
                    .width,
            )
        })
        .fold(0.0_f32, f32::max);
    let pad_x = (2.5 * zoom_f32).clamp(1.5, 4.0);
    let pad_y = (1.0 * zoom_f32).clamp(0.5, 1.5);
    let pill_w = px((measured_w + pad_x * 2.0).max(10.0));
    let pill_h = px(line_count as f32 * font_size * 1.12 + pad_y * 2.0);
    let pill_w_world = f64::from(f32::from(pill_w)) / zoom;
    let pill_h_world = f64::from(f32::from(pill_h)) / zoom;
    // Beside-the-line default plus optional user drag offset (shared with all exporters).
    let Some(anchor) =
        line_label_center_with_offset(points, pill_w_world, pill_h_world, label_offset)
    else {
        return;
    };
    let overlaps = label_overlaps_path(points, anchor, pill_w_world, pill_h_world);
    let sp = to_screen(viewport, camera, anchor);
    let pill = Bounds::new(
        point(sp.x - pill_w * 0.5, sp.y - pill_h * 0.5),
        size(pill_w, pill_h),
    );
    let text_w = pill_w + px(4.0);
    let text_bounds = Bounds::new(
        point(sp.x - text_w * 0.5, sp.y - pill_h * 0.5),
        size(text_w, pill_h),
    );
    let joined = lines.join("\n");
    if dragging {
        let bg = if overlaps {
            color_paper()
        } else {
            color_accent_soft()
        };
        window.paint_quad(quad(
            pill,
            Corners::all(px(3.0)),
            bg,
            Edges::all(px(1.0)),
            color_accent(),
            BorderStyle::Solid,
        ));
    } else if overlaps {
        window.paint_quad(fill(pill, color_paper()));
    }
    paint_wrapped_text(
        text_bounds,
        &joined,
        label_font,
        font_size,
        weight,
        color_ink(),
        TextAlign::Center,
        window,
        cx,
    );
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
