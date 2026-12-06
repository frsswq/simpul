//! Connector label anchor and box placement shared by the canvas and the SVG/PDF exports.

use crate::model::Point;

/// Position of a line label a little way along the first segment (max 24 px or half segment).
pub fn line_label_point(points: &[Point]) -> Option<Point> {
    let [a, b, ..] = points else {
        return None;
    };
    let length = (b.x - a.x).hypot(b.y - a.y);
    let denom = if length > 1e-6 { length } else { 1.0 };
    let along = 24.0_f64.min(denom / 2.0);
    Some(Point::new(
        a.x + ((b.x - a.x) / denom) * along,
        a.y + ((b.y - a.y) / denom) * along,
    ))
}

/// Center of a connector label box of `box_w x box_h`. It starts at [`line_label_point`] and moves
/// along the first segment by the part of the box that would reach back over the source shape,
/// so wrapped (tall or wide) labels grow away from the shape instead of covering it.
pub fn line_label_center(points: &[Point], box_w: f64, box_h: f64) -> Option<Point> {
    let anchor = line_label_point(points)?;
    let [a, b, ..] = points else {
        return Some(anchor);
    };
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx.hypot(dy);
    if length <= 1e-6 {
        return Some(anchor);
    }
    let reach = if dy.abs() > dx.abs() {
        (box_h / 2.0 - 12.0).max(0.0)
    } else {
        (box_w / 2.0 - 20.0).max(0.0)
    };
    Some(Point::new(
        anchor.x + dx / length * reach,
        anchor.y + dy / length * reach,
    ))
}
