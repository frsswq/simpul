//! Connector port snapping, drop target classification, and connector line hit-testing.

use flow_core::{
    ComputedLayout, End, Flow, Point, Rect, Side, Step, StepKind, document_box_rect,
    estimate_line_label_box, line_label_center_with_offset, nearest_multi_lane_edge_anchor,
    step_connection_ports,
};

/// Visio-style drop classification for connector drawing and reconnecting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConnectorDropTarget {
    /// Dropped on a connection point or perimeter edge band: locks to that port (static glue).
    StaticPort {
        step_id: String,
        side: Side,
        anchor: Option<u16>,
    },
    /// Dropped inside the inner center of a shape: resolves port dynamically (Visio dynamic glue).
    DynamicBody { step_id: String },
}

impl ConnectorDropTarget {
    pub(crate) fn into_end(self) -> End {
        match self {
            Self::StaticPort {
                step_id,
                side,
                anchor,
            } => End::with_side_and_anchor(step_id, side, anchor),
            Self::DynamicBody { step_id } => End::auto(step_id),
        }
    }
}

/// Hit-test all visible connection ports on `step` (4 canonical side midpoints, plus per-row
/// ports and free edge snapping along tall multi-row steps' `Left`/`Right` edges).
pub(crate) fn hit_connection_port(
    flow: &Flow,
    layout: &ComputedLayout,
    step: &Step,
    world_pt: Point,
    zoom: f64,
) -> Option<(Side, Option<u16>)> {
    let radius = 8.0 / zoom;
    let ports = step_connection_ports(flow, layout, step);
    let mut best: Option<(f64, Side, Option<u16>)> = None;
    for port in ports {
        let d = port.point.distance(world_pt);
        if d <= radius && best.is_none_or(|(bd, _, _)| d < bd) {
            best = Some((d, port.side, port.anchor));
        }
    }
    if let Some((_, side, anchor)) = best {
        return Some((side, anchor));
    }
    let rect = layout.step_rect(&step.id)?;
    nearest_multi_lane_edge_anchor(step, rect, world_pt, radius)
}

/// Classify a connector drop / hover position while drawing or reconnecting a connector.
///
/// - Dropping on or near a shape's connection port or perimeter edge band locks to that exact
///   side (and fractional anchor along tall multi-row `Left`/`Right` edges).
/// - Dropping inside the inner center of a shape selects Visio-style dynamic glue (`End::auto`).
/// - Outside step interiors, the closest port or edge across all candidate steps wins.
pub(crate) fn hit_connector_drop_target(
    flow: &Flow,
    layout: &ComputedLayout,
    world_pt: Point,
    excluded_step: &str,
    zoom: f64,
) -> Option<ConnectorDropTarget> {
    let port_radius = (14.0 / zoom).clamp(10.0, 22.0);
    let outer_pad = (12.0 / zoom).clamp(8.0, 18.0);

    // 1. Pointer inside a candidate shape's actual body: center core -> dynamic glue,
    //    perimeter band -> static port/edge lock on the hovered side.
    for step in flow.steps.iter().rev() {
        if step.id == excluded_step {
            continue;
        }
        let Some(rect) = layout.step_rect(&step.id) else {
            continue;
        };
        if step_body_contains(step.kind, rect, world_pt) {
            if step_inner_core_contains(step.kind, rect, world_pt) {
                return Some(ConnectorDropTarget::DynamicBody {
                    step_id: step.id.clone(),
                });
            }
            if let Some((_, side, anchor)) =
                snap_static_port_on_step(flow, layout, step, rect, world_pt, port_radius, outer_pad)
            {
                return Some(ConnectorDropTarget::StaticPort {
                    step_id: step.id.clone(),
                    side,
                    anchor,
                });
            }
        }
    }

    // 2. Pointer outside shape bodies: snap to the closest port or outer edge band.
    let mut best_outside: Option<(f64, String, Side, Option<u16>)> = None;
    for step in flow.steps.iter().rev() {
        if step.id == excluded_step {
            continue;
        }
        let Some(rect) = layout.step_rect(&step.id) else {
            continue;
        };
        if let Some((dist, side, anchor)) =
            snap_static_port_on_step(flow, layout, step, rect, world_pt, port_radius, outer_pad)
            && best_outside.as_ref().is_none_or(|(bd, _, _, _)| dist < *bd)
        {
            best_outside = Some((dist, step.id.clone(), side, anchor));
        }
    }
    if let Some((_, step_id, side, anchor)) = best_outside {
        return Some(ConnectorDropTarget::StaticPort {
            step_id,
            side,
            anchor,
        });
    }

    // 3. Fallback when dropped over an attached document callout outside the shape perimeter.
    for step in flow.steps.iter().rev() {
        if step.id == excluded_step || !step.kind.allows_document() || step.document.is_none() {
            continue;
        }
        let Some(rect) = layout.step_rect(&step.id) else {
            continue;
        };
        if document_box_rect(rect, step.document.as_deref()).contains(world_pt) {
            return Some(ConnectorDropTarget::DynamicBody {
                step_id: step.id.clone(),
            });
        }
    }
    None
}

fn step_body_contains(kind: StepKind, rect: Rect, pt: Point) -> bool {
    if kind == StepKind::Decision {
        let rx = rect.width * 0.5;
        let ry = rect.height * 0.5;
        if rx <= 0.5 || ry <= 0.5 {
            return false;
        }
        let u = (pt.x - (rect.x + rx)).abs() / rx;
        let v = (pt.y - (rect.y + ry)).abs() / ry;
        u + v <= 1.0
    } else {
        rect.contains(pt)
    }
}

fn step_inner_core_contains(kind: StepKind, rect: Rect, pt: Point) -> bool {
    if rect.width <= 1.0 || rect.height <= 1.0 {
        return false;
    }
    if kind == StepKind::Decision {
        let rx = rect.width * 0.5;
        let ry = rect.height * 0.5;
        let u = (pt.x - (rect.x + rx)).abs() / rx;
        let v = (pt.y - (rect.y + ry)).abs() / ry;
        u + v <= 0.55
    } else {
        let inset_x = (rect.width * 0.25).min(24.0);
        let inset_y = (rect.height * 0.25).min(18.0);
        pt.x >= rect.x + inset_x
            && pt.x <= rect.right() - inset_x
            && pt.y >= rect.y + inset_y
            && pt.y <= rect.bottom() - inset_y
    }
}

fn nearest_side_segments(kind: StepKind, rect: Rect, pt: Point) -> (Side, f64) {
    if kind == StepKind::Decision {
        let rx = (rect.width * 0.5).max(1.0);
        let ry = (rect.height * 0.5).max(1.0);
        let cx = rect.x + rx;
        let cy = rect.y + ry;
        let u = (pt.x - cx).abs() / rx;
        let v = (pt.y - cy).abs() / ry;
        let side = if u >= v {
            if pt.x >= cx { Side::Right } else { Side::Left }
        } else if pt.y >= cy {
            Side::Bottom
        } else {
            Side::Top
        };
        let outside_dist = (u + v - 1.0).max(0.0) * rx.min(ry);
        return (side, outside_dist);
    }

    let tl = Point::new(rect.x, rect.y);
    let tr = Point::new(rect.right(), rect.y);
    let bl = Point::new(rect.x, rect.bottom());
    let br = Point::new(rect.right(), rect.bottom());
    let candidates = [
        (Side::Left, point_to_segment_distance(pt, tl, bl)),
        (Side::Right, point_to_segment_distance(pt, tr, br)),
        (Side::Top, point_to_segment_distance(pt, tl, tr)),
        (Side::Bottom, point_to_segment_distance(pt, bl, br)),
    ];
    let mut best = candidates[0];
    for candidate in &candidates[1..] {
        if candidate.1 < best.1 {
            best = *candidate;
        }
    }
    best
}

fn snap_static_port_on_step(
    flow: &Flow,
    layout: &ComputedLayout,
    step: &Step,
    rect: Rect,
    world_pt: Point,
    port_radius: f64,
    outer_pad: f64,
) -> Option<(f64, Side, Option<u16>)> {
    // 1. Prefer an explicit connection port dot when within capture radius.
    let mut best_port: Option<(f64, Side, Option<u16>)> = None;
    for port in step_connection_ports(flow, layout, step) {
        let d = port.point.distance(world_pt);
        if d <= port_radius && best_port.is_none_or(|(bd, _, _)| d < bd) {
            best_port = Some((d, port.side, port.anchor));
        }
    }
    if let Some(found) = best_port {
        return Some(found);
    }

    // 2. Tall multi-row steps expose continuous 5% glue positions along Left/Right edge bands.
    if step.is_multi_row() && step.kind != StepKind::Decision && rect.height > 48.0 {
        let inset_x = (rect.width * 0.25).min(24.0);
        let inset_y = (rect.height * 0.25).min(18.0);
        if world_pt.y >= rect.y + inset_y && world_pt.y <= rect.bottom() - inset_y {
            let edge_tol = if world_pt.x >= rect.x && world_pt.x <= rect.right() {
                inset_x
            } else {
                outer_pad
            };
            if let Some((side, anchor)) =
                nearest_multi_lane_edge_anchor(step, rect, world_pt, edge_tol)
            {
                let dist = match side {
                    Side::Left => (world_pt.x - rect.x).abs(),
                    _ => (world_pt.x - rect.right()).abs(),
                };
                return Some((dist, side, anchor));
            }
        }
    }

    // 3. General perimeter band (inside outer ring or within outer_pad outside the edge).
    let (side, dist) = nearest_side_segments(step.kind, rect, world_pt);
    if step_body_contains(step.kind, rect, world_pt) || dist <= outer_pad {
        return Some((dist, side, None));
    }
    None
}

/// Hit-test a connector label box (with small screen-space grab padding) for drag-to-reposition.
pub(crate) fn hit_line_label(
    flow: &Flow,
    layout: &ComputedLayout,
    world_pt: Point,
    zoom: f64,
) -> Option<String> {
    let pad = (4.0 / zoom).clamp(2.0, 8.0);
    for (line, path) in flow.lines.iter().zip(layout.line_paths.iter()).rev() {
        let Some(label) = line.label.as_deref() else {
            continue;
        };
        if label.trim().is_empty() || path.len() < 2 {
            continue;
        }
        let (est_w, est_h) =
            estimate_line_label_box(label, line.effective_font_size(), line.effective_bold());
        let Some(center) = line_label_center_with_offset(path, est_w, est_h, line.label_offset)
        else {
            continue;
        };
        let rect = Rect::new(
            center.x - est_w / 2.0 - pad,
            center.y - est_h / 2.0 - pad,
            est_w + pad * 2.0,
            est_h + pad * 2.0,
        );
        if rect.contains(world_pt) {
            return Some(line.id.clone());
        }
    }
    None
}

/// Hit-test a connector line within `tolerance_px` screen pixels.
pub(crate) fn hit_line(
    flow: &Flow,
    layout: &ComputedLayout,
    world_pt: Point,
    zoom: f64,
) -> Option<String> {
    let tolerance = (8.0 / zoom).max(4.0);
    for (line, path) in flow.lines.iter().zip(layout.line_paths.iter()).rev() {
        for pair in path.windows(2) {
            if point_to_segment_distance(world_pt, pair[0], pair[1]) <= tolerance {
                return Some(line.id.clone());
            }
        }
    }
    None
}

/// Draggable orthogonal midpoint grip on a selected connector segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SegmentHandle {
    pub seg_idx: usize,
    pub midpoint: Point,
    pub horizontal: bool,
}

/// Return the draggable segment handles for a selected connector polyline.
///
/// Multi-segment connectors (`len >= 4`) expose interior segments (`1..len - 2`), matching
/// Visio. Single-segment (`len == 2`) and L-bend (`len == 3`) connectors expose their segments
/// when long enough so users can drag a dogleg out of straight/L paths too.
pub(crate) fn line_segment_handles(path: &[Point]) -> Vec<SegmentHandle> {
    if path.len() < 2 {
        return Vec::new();
    }
    let seg_count = path.len() - 1;
    let (range, min_len) = if path.len() >= 4 {
        (1..(seg_count - 1), 8.0)
    } else {
        (0..seg_count, 20.0)
    };
    let mut out = Vec::new();
    for seg_idx in range {
        let a = path[seg_idx];
        let b = path[seg_idx + 1];
        if a.distance(b) < min_len {
            continue;
        }
        let horizontal = (a.y - b.y).abs() <= (a.x - b.x).abs();
        out.push(SegmentHandle {
            seg_idx,
            midpoint: Point::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y)),
            horizontal,
        });
    }
    out
}

/// Hit-test the draggable segment handles of a selected connector polyline.
pub(crate) fn hit_line_segment_handle(
    path: &[Point],
    world_pt: Point,
    zoom: f64,
) -> Option<(usize, bool)> {
    let radius = 9.0 / zoom;
    for handle in line_segment_handles(path) {
        if handle.midpoint.distance(world_pt) <= radius {
            return Some((handle.seg_idx, handle.horizontal));
        }
    }
    None
}

/// Hit-test the endpoints of a selected line to allow reconnecting either end.
pub(crate) fn hit_line_endpoint(path: &[Point], world_pt: Point, zoom: f64) -> Option<bool> {
    let radius = 9.0 / zoom;
    let first = *path.first()?;
    let last = *path.last()?;
    if first.distance(world_pt) <= radius {
        return Some(true); // from-end
    }
    if last.distance(world_pt) <= radius {
        return Some(false); // to-end
    }
    None
}

/// Return `true` when `step_id` already has a resolved connector attached on `side`.
pub(crate) fn is_side_occupied(
    flow: &Flow,
    layout: &ComputedLayout,
    step_id: &str,
    side: Side,
) -> bool {
    flow.lines
        .iter()
        .zip(layout.resolved_ends.iter())
        .any(|(line, &(from_side, to_side))| {
            (line.from.step == step_id && from_side == side)
                || (line.to.step == step_id && to_side == side)
        })
}

fn point_to_segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-9 {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    let proj = Point::new(a.x + t * dx, a.y + t * dy);
    p.distance(proj)
}
