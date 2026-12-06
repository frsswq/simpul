//! Grid-aware automatic port side selection with obstacle clearance, SOP conventions,
//! port deconfliction, and manual bend waypoint reconciliation.

use std::collections::HashMap;

use crate::geometry::{
    compute_grid_geometry, connector_priority_order, end_point_rect, path_hits_any_obstacle,
    path_violates_body_bounds,
};
use crate::model::{Flow, Line, MAX_LINE_WAYPOINTS, Point, Rect, Side, Step, StepKind, Waypoint};
use crate::route::{STUB, orthogonal_path, path_through, segment_hits_any_obstacle};

/// Resolve `(from_side, to_side)` for every line in `flow`.
///
/// Explicit user overrides (`End::side == Some(side)`) are always respected.
/// Automatic ends (`None`) choose clean orthogonal sides based on grid deltas,
/// immediate obstacle/callout clearance, Decision `Yes`/`No` conventions, and
/// per-step port deconfliction.
pub fn resolve_all_line_sides(flow: &Flow) -> Vec<(Side, Side)> {
    let geom = compute_grid_geometry(flow);
    resolve_all_line_sides_with_geometry(flow, &geom.step_rects, &geom.obstacles)
}

/// Resolve `(from_side, to_side)` for every line in `flow` using precomputed step rects and
/// obstacle rectangles (steps + attached document callouts).
pub(crate) fn resolve_all_line_sides_with_geometry(
    flow: &Flow,
    step_rects: &HashMap<String, Rect>,
    obstacles: &[Rect],
) -> Vec<(Side, Side)> {
    let lane_index: HashMap<&str, usize> = flow
        .lanes
        .iter()
        .enumerate()
        .map(|(idx, lane)| (lane.id.as_str(), idx))
        .collect();
    let steps: HashMap<&str, &Step> = flow.steps.iter().map(|s| (s.id.as_str(), s)).collect();

    // Track already-used outgoing/incoming sides per step so sibling branches spread cleanly.
    let mut used_out: HashMap<&str, [usize; 4]> = HashMap::new();
    let mut used_in: HashMap<&str, [usize; 4]> = HashMap::new();

    // Reserve explicit overrides first so automatic lines yield to manual choices.
    for line in &flow.lines {
        if let Some(side) = line.from.side {
            used_out.entry(line.from.step.as_str()).or_default()[side_idx(side)] += 1;
        }
        if let Some(side) = line.to.side {
            used_in.entry(line.to.step.as_str()).or_default()[side_idx(side)] += 1;
        }
    }

    // Resolve automatic sides in deterministic topology-only priority order so short forward
    // connectors claim primary ports before longer cross-lane or rework loops without letting
    // manual `via` edits perturb port assignment.
    let order = connector_priority_order(flow, false);
    let mut out = vec![(Side::Right, Side::Left); flow.lines.len()];

    for idx in order {
        let line = &flow.lines[idx];
        let (Some(&from_step), Some(&to_step)) = (
            steps.get(line.from.step.as_str()),
            steps.get(line.to.step.as_str()),
        ) else {
            out[idx] = (
                line.from.side.unwrap_or(Side::Right),
                line.to.side.unwrap_or(Side::Left),
            );
            continue;
        };

        let from_range = from_step
            .spanned_lane_range(&flow.lanes)
            .unwrap_or_else(|| {
                let l = lane_index
                    .get(from_step.lane.as_str())
                    .copied()
                    .unwrap_or(0);
                (l, l)
            });
        let to_range = to_step.spanned_lane_range(&flow.lanes).unwrap_or_else(|| {
            let l = lane_index.get(to_step.lane.as_str()).copied().unwrap_or(0);
            (l, l)
        });
        // If two steps share any spanned lane (e.g. a cross-lane box connects to a step in one of
        // its spanned lanes), align their effective lane rank so horizontal ports are preferred.
        let (from_lane, to_lane) = if from_range.0 <= to_range.1 && to_range.0 <= from_range.1 {
            (to_range.0, to_range.0)
        } else if from_range.1 < to_range.0 {
            (from_range.1, to_range.0)
        } else {
            (from_range.0, to_range.1)
        };

        let (from_prefs, to_prefs, is_decision_convention) = preferred_sides(
            from_step,
            from_lane,
            to_step,
            to_lane,
            line.label.as_deref(),
        );

        let (from_side, to_side) = if let (Some(from_rect), Some(to_rect)) = (
            step_rects.get(from_step.id.as_str()).copied(),
            step_rects.get(to_step.id.as_str()).copied(),
        ) {
            pick_obstacle_aware_pair(
                line,
                from_rect,
                to_rect,
                from_prefs,
                to_prefs,
                is_decision_convention,
                used_out.get(from_step.id.as_str()),
                used_in.get(to_step.id.as_str()),
                obstacles,
            )
        } else {
            let fs = line.from.side.unwrap_or_else(|| {
                let counts = used_out
                    .get(from_step.id.as_str())
                    .copied()
                    .unwrap_or([0; 4]);
                pick_least_used(from_prefs, &counts)
            });
            let ts = line.to.side.unwrap_or_else(|| {
                let counts = used_in.get(to_step.id.as_str()).copied().unwrap_or([0; 4]);
                pick_least_used(to_prefs, &counts)
            });
            (fs, ts)
        };

        if line.from.side.is_none() {
            used_out.entry(from_step.id.as_str()).or_default()[side_idx(from_side)] += 1;
        }
        if line.to.side.is_none() {
            used_in.entry(to_step.id.as_str()).or_default()[side_idx(to_side)] += 1;
        }
        out[idx] = (from_side, to_side);
    }

    out
}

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
        let before_path = path_through(
            end_point_rect(old_from, before_end.0),
            before_end.0,
            &before_pts,
            end_point_rect(old_to, before_end.1),
            before_end.1,
        );
        let before_hits = path_hits_any_obstacle(&before_path, &before_geom.obstacles);
        let before_oob = path_violates_body_bounds(&before_path);

        let after_pts: Vec<Point> = translated_via
            .iter()
            .copied()
            .map(Waypoint::to_point)
            .collect();
        let after_path = path_through(
            end_point_rect(new_from, after_end.0),
            after_end.0,
            &after_pts,
            end_point_rect(new_to, after_end.1),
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

/// Pure geometric fallback side selection between two steps in grid order (useful for callers
/// checking the default pair for a single edge).
pub fn best_sides_between(flow: &Flow, from: &Step, to: &Step) -> (Side, Side) {
    let from_lane = flow
        .lanes
        .iter()
        .position(|l| l.id == from.lane)
        .unwrap_or(0);
    let to_lane = flow.lanes.iter().position(|l| l.id == to.lane).unwrap_or(0);
    let (from_prefs, to_prefs, _) = preferred_sides(from, from_lane, to, to_lane, None);
    (from_prefs[0], to_prefs[0])
}

/// Update optional port-side overrides on a connector (clears manual bend waypoints so the
/// connector re-routes cleanly from the new port).
pub fn set_line_sides(
    flow: &Flow,
    line_id: &str,
    from_side: Option<Side>,
    to_side: Option<Side>,
) -> Flow {
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == line_id {
            line.from.side = from_side;
            line.to.side = to_side;
            line.via.clear();
            break;
        }
    }
    out
}

/// Clear manual port-side overrides on a connector so its ports resolve automatically.
pub fn reset_line_sides(flow: &Flow, line_id: &str) -> Flow {
    set_line_sides(flow, line_id, None, None)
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

/// Reset a connector completely back to automatic routing (clears both manual bends and port overrides).
pub fn reset_line_routing(flow: &Flow, line_id: &str) -> Flow {
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == line_id {
            line.from.side = None;
            line.to.side = None;
            line.via.clear();
            break;
        }
    }
    out
}

/// True when `line` has at least one manual port-side override.
pub const fn has_side_override(line: &Line) -> bool {
    line.from.side.is_some() || line.to.side.is_some()
}

/// True when `line` has either manual port-side overrides or manual bend waypoints.
pub const fn has_manual_routing(line: &Line) -> bool {
    has_side_override(line) || !line.via.is_empty()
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

#[allow(clippy::too_many_arguments)]
fn pick_obstacle_aware_pair(
    line: &Line,
    from_rect: Rect,
    to_rect: Rect,
    from_prefs: [Side; 4],
    to_prefs: [Side; 4],
    is_decision_convention: bool,
    from_counts_opt: Option<&[usize; 4]>,
    to_counts_opt: Option<&[usize; 4]>,
    obstacles: &[Rect],
) -> (Side, Side) {
    let from_counts = from_counts_opt.copied().unwrap_or([0; 4]);
    let to_counts = to_counts_opt.copied().unwrap_or([0; 4]);

    let from_explicit = line.from.side;
    let to_explicit = line.to.side;
    if let (Some(fs), Some(ts)) = (from_explicit, to_explicit) {
        return (fs, ts);
    }

    let from_single = from_explicit.map(|s| [s]);
    let to_single = to_explicit.map(|s| [s]);
    let from_cands: &[Side] = from_single.as_ref().map_or(&from_prefs[..], |a| &a[..]);
    let to_cands: &[Side] = to_single.as_ref().map_or(&to_prefs[..], |a| &a[..]);

    let mut best_pair = (from_cands[0], to_cands[0]);
    let mut best_score = (
        u8::MAX,
        usize::MAX,
        usize::MAX,
        u8::MAX,
        u8::MAX,
        usize::MAX,
        usize::MAX,
        usize::MAX,
    );

    for (f_rank, &fs) in from_cands.iter().enumerate() {
        let from_stub_blocked =
            u8::from(from_explicit.is_none() && stub_hits_obstacle(from_rect, fs, obstacles));
        let from_used = if from_explicit.is_some() {
            0
        } else {
            from_counts[side_idx(fs)]
        };
        let conv_mismatch =
            u8::from(from_explicit.is_none() && is_decision_convention && fs != from_prefs[0]);
        let start = end_point_rect(from_rect, fs);

        for (t_rank, &ts) in to_cands.iter().enumerate() {
            let to_stub_blocked =
                u8::from(to_explicit.is_none() && stub_hits_obstacle(to_rect, ts, obstacles));
            let to_used = if to_explicit.is_some() {
                0
            } else {
                to_counts[side_idx(ts)]
            };
            let end = end_point_rect(to_rect, ts);
            let simple = orthogonal_path(start, fs, end, ts, None);
            let path_blocked = u8::from(
                path_hits_any_obstacle(&simple, obstacles) || path_violates_body_bounds(&simple),
            );

            let score = (
                from_stub_blocked + to_stub_blocked,
                from_used + to_used,
                from_used.max(to_used),
                conv_mismatch,
                path_blocked,
                f_rank + t_rank,
                f_rank,
                t_rank,
            );
            if score < best_score {
                best_score = score;
                best_pair = (fs, ts);
            }
        }
    }

    best_pair
}

fn stub_hits_obstacle(rect: Rect, side: Side, obstacles: &[Rect]) -> bool {
    let start = end_point_rect(rect, side);
    let dir = side.direction();
    let stub_end = Point::new(start.x + dir.x * STUB, start.y + dir.y * STUB);
    segment_hits_any_obstacle(start, stub_end, obstacles, true, false)
}

fn preferred_sides(
    from: &Step,
    from_lane: usize,
    to: &Step,
    to_lane: usize,
    label: Option<&str>,
) -> ([Side; 4], [Side; 4], bool) {
    let d_col = i32::from(to.col) - i32::from(from.col);
    let from_row = (from_lane, from.track);
    let to_row = (to_lane, to.track);
    let row_cmp = to_row.cmp(&from_row);

    let label_lower = label.map(|s| s.trim().to_ascii_lowercase());
    let is_no = matches!(label_lower.as_deref(), Some("no"));
    let is_yes = matches!(label_lower.as_deref(), Some("yes"));

    let (from_prefs, to_prefs) = match (d_col.cmp(&0), row_cmp) {
        // Same row moving right (or same-slot fallback).
        (std::cmp::Ordering::Greater | std::cmp::Ordering::Equal, std::cmp::Ordering::Equal) => (
            [Side::Right, Side::Bottom, Side::Top, Side::Left],
            [Side::Left, Side::Top, Side::Bottom, Side::Right],
        ),
        // Same row, moving left -> rework loop over top (or bottom if busy).
        (std::cmp::Ordering::Less, std::cmp::Ordering::Equal) => (
            [Side::Top, Side::Bottom, Side::Left, Side::Right],
            [Side::Top, Side::Bottom, Side::Right, Side::Left],
        ),
        // Same column, moving down -> straight vertical drop.
        (std::cmp::Ordering::Equal, std::cmp::Ordering::Greater) => (
            [Side::Bottom, Side::Right, Side::Left, Side::Top],
            [Side::Top, Side::Left, Side::Right, Side::Bottom],
        ),
        // Same column, moving up -> straight vertical rise.
        (std::cmp::Ordering::Equal, std::cmp::Ordering::Less) => (
            [Side::Top, Side::Right, Side::Left, Side::Bottom],
            [Side::Bottom, Side::Left, Side::Right, Side::Top],
        ),
        // Forward + down (most common cross-lane handoff).
        (std::cmp::Ordering::Greater, std::cmp::Ordering::Greater) => {
            if from.kind == StepKind::Decision && is_yes {
                (
                    [Side::Right, Side::Bottom, Side::Top, Side::Left],
                    [Side::Left, Side::Top, Side::Bottom, Side::Right],
                )
            } else if from.kind == StepKind::Decision && is_no {
                (
                    [Side::Bottom, Side::Right, Side::Left, Side::Top],
                    [Side::Left, Side::Top, Side::Right, Side::Bottom],
                )
            } else if d_col == 1 {
                (
                    [Side::Bottom, Side::Right, Side::Top, Side::Left],
                    [Side::Left, Side::Top, Side::Right, Side::Bottom],
                )
            } else {
                (
                    [Side::Right, Side::Bottom, Side::Top, Side::Left],
                    [Side::Left, Side::Top, Side::Bottom, Side::Right],
                )
            }
        }
        // Forward + up (return to an upper swimlane).
        (std::cmp::Ordering::Greater, std::cmp::Ordering::Less) => {
            if from.kind == StepKind::Decision && is_yes {
                (
                    [Side::Right, Side::Top, Side::Bottom, Side::Left],
                    [Side::Left, Side::Bottom, Side::Top, Side::Right],
                )
            } else if d_col == 1 {
                (
                    [Side::Top, Side::Right, Side::Bottom, Side::Left],
                    [Side::Left, Side::Bottom, Side::Right, Side::Top],
                )
            } else {
                (
                    [Side::Right, Side::Top, Side::Bottom, Side::Left],
                    [Side::Left, Side::Bottom, Side::Top, Side::Right],
                )
            }
        }
        // Backward + up (rework loop back to earlier lane/column).
        (std::cmp::Ordering::Less, std::cmp::Ordering::Less) => (
            [Side::Top, Side::Left, Side::Bottom, Side::Right],
            [Side::Top, Side::Bottom, Side::Right, Side::Left],
        ),
        // Backward + down (rework loop down to earlier column).
        (std::cmp::Ordering::Less, std::cmp::Ordering::Greater) => (
            [Side::Bottom, Side::Left, Side::Top, Side::Right],
            [Side::Bottom, Side::Top, Side::Right, Side::Left],
        ),
    };

    let is_decision_convention = from.kind == StepKind::Decision
        && ((is_yes && from_prefs[0] == Side::Right) || (is_no && from_prefs[0] == Side::Bottom));

    (from_prefs, to_prefs, is_decision_convention)
}

fn pick_least_used(prefs: [Side; 4], counts: &[usize; 4]) -> Side {
    // Prefer the first completely free side in preference order; if all are used, pick the
    // preference with the smallest count (preserving preference order on ties).
    let mut best = prefs[0];
    let mut best_count = counts[side_idx(best)];
    if best_count == 0 {
        return best;
    }
    for &side in &prefs[1..] {
        let count = counts[side_idx(side)];
        if count < best_count {
            best = side;
            best_count = count;
            if best_count == 0 {
                break;
            }
        }
    }
    best
}

const fn side_idx(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
        Side::Top => 2,
        Side::Bottom => 3,
    }
}
