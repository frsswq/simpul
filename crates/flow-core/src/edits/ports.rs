//! Grid-aware automatic port side selection with SOP conventions and port deconfliction.

use std::collections::HashMap;

use crate::model::{Flow, Line, MAX_LINE_WAYPOINTS, Point, Side, Step, StepKind, Waypoint};
use crate::route::{STUB, path_through};

/// Resolve `(from_side, to_side)` for every line in `flow`.
///
/// Explicit user overrides (`End::side == Some(side)`) are always respected.
/// Automatic ends (`None`) choose clean orthogonal sides based on grid deltas,
/// Decision `Yes`/`No` conventions, and per-step port deconfliction.
pub fn resolve_all_line_sides(flow: &Flow) -> Vec<(Side, Side)> {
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

    let mut out = Vec::with_capacity(flow.lines.len());
    for line in &flow.lines {
        let Some(&from_step) = steps.get(line.from.step.as_str()) else {
            out.push((
                line.from.side.unwrap_or(Side::Right),
                line.to.side.unwrap_or(Side::Left),
            ));
            continue;
        };
        let Some(&to_step) = steps.get(line.to.step.as_str()) else {
            out.push((
                line.from.side.unwrap_or(Side::Right),
                line.to.side.unwrap_or(Side::Left),
            ));
            continue;
        };

        let from_lane = lane_index
            .get(from_step.lane.as_str())
            .copied()
            .unwrap_or(0);
        let to_lane = lane_index.get(to_step.lane.as_str()).copied().unwrap_or(0);

        let (from_prefs, to_prefs) = preferred_sides(
            from_step,
            from_lane,
            to_step,
            to_lane,
            line.label.as_deref(),
        );

        let from_side = if let Some(explicit) = line.from.side {
            explicit
        } else {
            let counts = used_out.entry(from_step.id.as_str()).or_default();
            let picked = pick_least_used(from_prefs, counts);
            counts[side_idx(picked)] += 1;
            picked
        };

        let to_side = if let Some(explicit) = line.to.side {
            explicit
        } else {
            let counts = used_in.entry(to_step.id.as_str()).or_default();
            let picked = pick_least_used(to_prefs, counts);
            counts[side_idx(picked)] += 1;
            picked
        };

        out.push((from_side, to_side));
    }

    out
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
    let (from_prefs, to_prefs) = preferred_sides(from, from_lane, to, to_lane, None);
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

fn preferred_sides(
    from: &Step,
    from_lane: usize,
    to: &Step,
    to_lane: usize,
    label: Option<&str>,
) -> ([Side; 4], [Side; 4]) {
    let d_col = i32::from(to.col) - i32::from(from.col);
    let from_row = (from_lane, from.track);
    let to_row = (to_lane, to.track);
    let row_cmp = to_row.cmp(&from_row);

    let label_lower = label.map(|s| s.trim().to_ascii_lowercase());
    let is_no = matches!(label_lower.as_deref(), Some("no"));
    let is_yes = matches!(label_lower.as_deref(), Some("yes"));

    match (d_col.cmp(&0), row_cmp) {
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
    }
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
