//! Connector label anchor, beside-the-line default placement, custom offset handling,
//! and path-overlap detection shared across canvas, Visio, draw.io, SVG, and PDF renderers.

use crate::header_layout::wrap_connector_label;
use crate::model::{Point, Waypoint};

/// Base anchor point along the first connector segment (`20 px` or half the first segment).
pub(crate) fn line_label_point(points: &[Point]) -> Option<Point> {
    let [a, b, ..] = points else {
        return None;
    };
    let length = (b.x - a.x).hypot(b.y - a.y);
    let denom = if length > 1e-6 { length } else { 1.0 };
    let along = 20.0_f64.min(denom / 2.0);
    Some(Point::new(
        a.x + ((b.x - a.x) / denom) * along,
        a.y + ((b.y - a.y) / denom) * along,
    ))
}

/// Estimate the tight bounding box `(width, height)` of a wrapped connector label in CSS px.
pub fn estimate_line_label_box(label: &str, font_size: f64, bold: bool) -> (f64, f64) {
    let lines = wrap_connector_label(label, font_size, bold);
    let line_h = font_size * 1.15;
    let widest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let factor = if bold { 0.52 } else { 0.48 };
    let est_w = (widest as f64 * font_size * factor + 4.0).max(12.0);
    let est_h = lines.len().max(1) as f64 * line_h + 2.0;
    (est_w, est_h)
}

/// Default beside-the-line center of a connector label box (`box_w x box_h`).
///
/// Places labels cleanly beside the first segment near the source shape (just **above** horizontal
/// segments and just **right** of vertical segments), keeping the connector stroke unbroken like
/// Visio and reference SOP flowcharts. Wrapped labels grow away from the source shape.
pub(crate) fn line_label_center(points: &[Point], box_w: f64, box_h: f64) -> Option<Point> {
    let anchor = line_label_point(points)?;
    let [a, b, ..] = points else {
        return Some(anchor);
    };
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx.hypot(dy);
    if length <= 1e-6 {
        return Some(anchor);
    }
    let along = 20.0_f64.min(length / 2.0);
    if dy.abs() > dx.abs() {
        let reach = (box_h / 2.0 - along + 4.0).max(0.0);
        let perp_x = box_w / 2.0 + 5.0;
        Some(Point::new(
            anchor.x + perp_x,
            anchor.y + (dy / length) * reach,
        ))
    } else {
        let reach = (box_w / 2.0 - along + 4.0).max(0.0);
        let perp_y = -(box_h / 2.0 + 4.0);
        Some(Point::new(
            anchor.x + (dx / length) * reach,
            anchor.y + perp_y,
        ))
    }
}

/// Center of a connector label box applying an optional user-dragged `(dx, dy)` offset.
pub fn line_label_center_with_offset(
    points: &[Point],
    box_w: f64,
    box_h: f64,
    offset: Option<Waypoint>,
) -> Option<Point> {
    let base = line_label_center(points, box_w, box_h)?;
    match offset {
        Some(off) => Some(Point::new(
            base.x + f64::from(off.x),
            base.y + f64::from(off.y),
        )),
        None => Some(base),
    }
}

/// True when the label box centered at `center` intersects any segment of `points` (padded by
/// half the stroke width), indicating that a white knockout backing pill is needed for legibility.
pub fn label_overlaps_path(points: &[Point], center: Point, box_w: f64, box_h: f64) -> bool {
    let pad = 1.5;
    let x0 = center.x - box_w / 2.0 - pad;
    let x1 = center.x + box_w / 2.0 + pad;
    let y0 = center.y - box_h / 2.0 - pad;
    let y1 = center.y + box_h / 2.0 + pad;
    points.windows(2).any(|seg| {
        let (a, b) = (seg[0], seg[1]);
        let smin_x = a.x.min(b.x);
        let smax_x = a.x.max(b.x);
        let smin_y = a.y.min(b.y);
        let smax_y = a.y.max(b.y);
        smax_x >= x0 && smin_x <= x1 && smax_y >= y0 && smin_y <= y1
    })
}
