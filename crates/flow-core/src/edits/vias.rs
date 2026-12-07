//! Manual orthogonal connector bend waypoints (`Line::via`): editing, segment dragging,
//! and layout-change reconciliation.

use std::collections::HashMap;

use super::resolve_all_line_sides_with_geometry;
use crate::anchors::{end_point_step_at, resolve_end_anchor_frac};
use crate::geometry::{compute_grid_geometry, path_hits_any_obstacle, path_violates_body_bounds};
use crate::model::{
    Flow, Line, MAX_LABEL_OFFSET_PX, MAX_LINE_WAYPOINTS, Point, Side, StepKind, Waypoint,
};
use crate::route::{STUB, path_through};

/// Reconcile manual `line.via` waypoints after a layout-affecting edit from `before` to `after`.
///
/// Rigid translations (where both endpoints shift by the same pixel delta without resizing,
/// flipping resolved sides, or newly colliding with an obstacle) translate waypoints in lockstep.
/// Relative endpoint moves, lane reorders across endpoints, spacing changes, endpoint resizes,
/// or newly introduced obstacle collisions clear stale waypoints so the connector re-routes cleanly.
pub(crate) fn reconcile_line_vias(before: &Flow, after: &mut Flow) {
    if !after.lines.iter().any(|l| !l.via.is_empty()) {
        return;
    }
    if before.spacing != after.spacing {
        for line in &mut after.lines {
            line.via.clear();
        }
        return;
    }

    let before_geom = compute_grid_geometry(before);
    let after_geom = compute_grid_geometry(after);
    let before_ends = resolve_all_line_sides_with_geometry(
        before,
        &before_geom.step_rects,
        &before_geom.obstacles,
    );
    let after_ends =
        resolve_all_line_sides_with_geometry(after, &after_geom.step_rects, &after_geom.obstacles);

    let before_by_id: HashMap<&str, (&Line, (Side, Side))> = before
        .lines
        .iter()
        .enumerate()
        .map(|(idx, line)| {
            let ends = before_ends
                .get(idx)
                .copied()
                .unwrap_or((Side::Right, Side::Left));
            (line.id.as_str(), (line, ends))
        })
        .collect();

    for (after_idx, line) in after.lines.iter_mut().enumerate() {
        if line.via.is_empty() {
            continue;
        }
        let Some(&(before_line, before_end)) = before_by_id.get(line.id.as_str()) else {
            line.via.clear();
            continue;
        };
        let after_end = after_ends
            .get(after_idx)
            .copied()
            .unwrap_or((Side::Right, Side::Left));
        if before_end != after_end
            || before_line.from.step != line.from.step
            || before_line.to.step != line.to.step
        {
            line.via.clear();
            continue;
        }

        let (Some(&old_from), Some(&old_to), Some(&new_from), Some(&new_to)) = (
            before_geom.step_rects.get(&line.from.step),
            before_geom.step_rects.get(&line.to.step),
            after_geom.step_rects.get(&line.from.step),
            after_geom.step_rects.get(&line.to.step),
        ) else {
            line.via.clear();
            continue;
        };

        let same_size = (old_from.width - new_from.width).abs() <= 0.5
            && (old_from.height - new_from.height).abs() <= 0.5
            && (old_to.width - new_to.width).abs() <= 0.5
            && (old_to.height - new_to.height).abs() <= 0.5;
        let dfx = new_from.x - old_from.x;
        let dfy = new_from.y - old_from.y;
        let dtx = new_to.x - old_to.x;
        let dty = new_to.y - old_to.y;
        let rigid_shift = (dfx - dtx).abs() <= 0.5 && (dfy - dty).abs() <= 0.5;
        if !same_size || !rigid_shift {
            line.via.clear();
            continue;
        }

        let moved = dfx.abs() > 0.01 || dfy.abs() > 0.01;
        let translated_via: Option<Vec<Waypoint>> = if moved {
            if !dfx.is_finite()
                || !dfy.is_finite()
                || dfx.round().abs() > f64::from(i32::MAX / 2)
                || dfy.round().abs() > f64::from(i32::MAX / 2)
            {
                None
            } else {
                let dx_i = dfx.round() as i32;
                let dy_i = dfy.round() as i32;
                line.via
                    .iter()
                    .map(|wp| {
                        Some(Waypoint::new(
                            wp.x.checked_add(dx_i)?,
                            wp.y.checked_add(dy_i)?,
                        ))
                    })
                    .collect()
            }
        } else {
            Some(line.via.clone())
        };
        let Some(translated_via) = translated_via else {
            line.via.clear();
            continue;
        };

        let before_pts: Vec<Point> = before_line
            .via
            .iter()
            .copied()
            .map(Waypoint::to_point)
            .collect();
        let old_from_step = before.steps.iter().find(|s| s.id == before_line.from.step);
        let old_to_step = before.steps.iter().find(|s| s.id == before_line.to.step);
        let before_from_frac = old_from_step.map_or(0.5, |fs| {
            resolve_end_anchor_frac(
                fs,
                old_from,
                before_end.0,
                before_line.from.anchor,
                old_to_step,
                Some(old_to),
            )
        });
        let before_to_frac = old_to_step.map_or(0.5, |ts| {
            resolve_end_anchor_frac(
                ts,
                old_to,
                before_end.1,
                before_line.to.anchor,
                old_from_step,
                Some(old_from),
            )
        });
        let before_path = path_through(
            end_point_step_at(
                old_from_step.map_or(StepKind::Process, |s| s.kind),
                old_from,
                before_end.0,
                before_from_frac,
            ),
            before_end.0,
            &before_pts,
            end_point_step_at(
                old_to_step.map_or(StepKind::Process, |s| s.kind),
                old_to,
                before_end.1,
                before_to_frac,
            ),
            before_end.1,
        );
        let before_hits = path_hits_any_obstacle(&before_path, &before_geom.obstacles);
        let before_oob = path_violates_body_bounds(&before_path);

        let after_pts: Vec<Point> = translated_via
            .iter()
            .copied()
            .map(Waypoint::to_point)
            .collect();
        let new_from_step = after.steps.iter().find(|s| s.id == line.from.step);
        let new_to_step = after.steps.iter().find(|s| s.id == line.to.step);
        let after_from_frac = new_from_step.map_or(0.5, |fs| {
            resolve_end_anchor_frac(
                fs,
                new_from,
                after_end.0,
                line.from.anchor,
                new_to_step,
                Some(new_to),
            )
        });
        let after_to_frac = new_to_step.map_or(0.5, |ts| {
            resolve_end_anchor_frac(
                ts,
                new_to,
                after_end.1,
                line.to.anchor,
                new_from_step,
                Some(new_from),
            )
        });
        let after_path = path_through(
            end_point_step_at(
                new_from_step.map_or(StepKind::Process, |s| s.kind),
                new_from,
                after_end.0,
                after_from_frac,
            ),
            after_end.0,
            &after_pts,
            end_point_step_at(
                new_to_step.map_or(StepKind::Process, |s| s.kind),
                new_to,
                after_end.1,
                after_to_frac,
            ),
            after_end.1,
        );
        let after_hits = path_hits_any_obstacle(&after_path, &after_geom.obstacles);
        let after_oob = path_violates_body_bounds(&after_path);

        if (after_hits && !before_hits) || (moved && after_oob && !before_oob) {
            line.via.clear();
        } else if moved {
            line.via = translated_via;
        }
    }
}

/// Set manual orthogonal bend waypoints on a connector (capped at `MAX_LINE_WAYPOINTS`).
pub fn set_line_via(flow: &Flow, line_id: &str, mut via: Vec<Waypoint>) -> Flow {
    via.truncate(MAX_LINE_WAYPOINTS);
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == line_id {
            line.via = via;
            break;
        }
    }
    out
}

/// Clear manual bend waypoints on a connector while preserving any explicit port-side overrides.
pub fn reset_line_via(flow: &Flow, line_id: &str) -> Flow {
    set_line_via(flow, line_id, Vec::new())
}

/// Compute updated orthogonal interior waypoints when dragging segment `seg_idx` of `path`
/// toward `world_pt`.
///
/// Supports dragging interior segments on multi-segment polylines (`len >= 4`), creating a
/// Visio-style dogleg on single straight connectors (`len == 2`), and splitting L-bend legs
/// (`len == 3`). Always returns waypoints that yield a strictly orthogonal path under `path_through`.
pub fn drag_path_segment(
    path: &[Point],
    from_side: Side,
    to_side: Side,
    seg_idx: usize,
    world_pt: Point,
) -> Vec<Waypoint> {
    if path.len() < 2
        || seg_idx + 1 >= path.len()
        || !world_pt.x.is_finite()
        || !world_pt.y.is_finite()
    {
        return Vec::new();
    }

    let start = path[0];
    let end = path[path.len() - 1];
    let a = path[seg_idx];
    let b = path[seg_idx + 1];
    let horizontal = (a.y - b.y).abs() <= (a.x - b.x).abs();
    let last_seg = path.len() - 2;

    let raw_bends: Vec<Point> = if seg_idx > 0 && seg_idx < last_seg {
        let mut pts = path.to_vec();
        if horizontal {
            let y = world_pt.y.round();
            pts[seg_idx].y = y;
            pts[seg_idx + 1].y = y;
        } else {
            let x = world_pt.x.round();
            pts[seg_idx].x = x;
            pts[seg_idx + 1].x = x;
        }
        pts[1..pts.len() - 1].to_vec()
    } else if path.len() == 2 {
        if horizontal {
            let y = world_pt.y.round();
            let inset = STUB.min((end.x - start.x).abs() / 3.0).max(1.0);
            let dir = if end.x >= start.x { 1.0 } else { -1.0 };
            let x1 = (start.x + dir * inset).round();
            let x2 = (end.x - dir * inset).round();
            vec![
                Point::new(x1, start.y),
                Point::new(x1, y),
                Point::new(x2, y),
                Point::new(x2, end.y),
            ]
        } else {
            let x = world_pt.x.round();
            let inset = STUB.min((end.y - start.y).abs() / 3.0).max(1.0);
            let dir = if end.y >= start.y { 1.0 } else { -1.0 };
            let y1 = (start.y + dir * inset).round();
            let y2 = (end.y - dir * inset).round();
            vec![
                Point::new(start.x, y1),
                Point::new(x, y1),
                Point::new(x, y2),
                Point::new(end.x, y2),
            ]
        }
    } else if path.len() == 3 {
        let corner = path[1];
        if seg_idx == 0 {
            if horizontal {
                let y = world_pt.y.round();
                let stub_x = (start.x + from_side.direction().x * STUB).round();
                vec![
                    Point::new(stub_x, start.y),
                    Point::new(stub_x, y),
                    Point::new(corner.x, y),
                ]
            } else {
                let x = world_pt.x.round();
                let stub_y = (start.y + from_side.direction().y * STUB).round();
                vec![
                    Point::new(start.x, stub_y),
                    Point::new(x, stub_y),
                    Point::new(x, corner.y),
                ]
            }
        } else if horizontal {
            let y = world_pt.y.round();
            let stub_x = (end.x + to_side.direction().x * STUB).round();
            vec![
                Point::new(corner.x, y),
                Point::new(stub_x, y),
                Point::new(stub_x, end.y),
            ]
        } else {
            let x = world_pt.x.round();
            let stub_y = (end.y + to_side.direction().y * STUB).round();
            vec![
                Point::new(x, corner.y),
                Point::new(x, stub_y),
                Point::new(end.x, stub_y),
            ]
        }
    } else {
        return Vec::new();
    };

    let routed = path_through(start, from_side, &raw_bends, end, to_side);
    if routed.len() <= 2 {
        return Vec::new();
    }
    routed[1..routed.len() - 1]
        .iter()
        .copied()
        .take(MAX_LINE_WAYPOINTS)
        .map(Waypoint::from_point)
        .collect()
}

/// Set or reset (`None`) a connector's custom dragged label offset `(dx, dy)` relative to its
/// default beside-the-line position.
pub fn set_line_label_offset(flow: &Flow, line_id: &str, offset: Option<Waypoint>) -> Flow {
    let clamped = offset.and_then(|off| {
        let x = off.x.clamp(-MAX_LABEL_OFFSET_PX, MAX_LABEL_OFFSET_PX);
        let y = off.y.clamp(-MAX_LABEL_OFFSET_PX, MAX_LABEL_OFFSET_PX);
        (x != 0 || y != 0).then_some(Waypoint::new(x, y))
    });
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == line_id {
            line.label_offset = clamped;
            break;
        }
    }
    out
}
