//! Grid-aware automatic port side selection with obstacle clearance, SOP conventions,
//! port deconfliction, and manual bend waypoint reconciliation.

use std::collections::HashMap;

use crate::anchors::{end_point_step_at, resolve_end_anchor_frac};
use crate::geometry::{
    ComputedLayout, collect_obstacles, compute_grid_geometry, connector_priority_order,
    path_hits_any_obstacle, path_violates_body_bounds,
};
use crate::model::{
    End, Flow, Line, MAX_ANCHOR_PERMILLE, MIN_ANCHOR_PERMILLE, Point, Rect, Side, Step, StepKind,
    TextStyle,
};
use crate::route::{STUB, orthogonal_path, segment_hits_any_obstacle};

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

        let from_range = from_step.spanned_row_range(&flow.lanes).unwrap_or_else(|| {
            let l = lane_index
                .get(from_step.lane.as_str())
                .copied()
                .unwrap_or(0);
            ((l, from_step.track), (l, from_step.track))
        });
        let to_range = to_step.spanned_row_range(&flow.lanes).unwrap_or_else(|| {
            let l = lane_index.get(to_step.lane.as_str()).copied().unwrap_or(0);
            ((l, to_step.track), (l, to_step.track))
        });
        // If two steps share any spanned (lane, track) row, align their effective row rank so
        // horizontal ports are preferred.
        let (from_row, to_row) = if from_range.0 <= to_range.1 && to_range.0 <= from_range.1 {
            (to_range.0, to_range.0)
        } else if from_range.1 < to_range.0 {
            (from_range.1, to_range.0)
        } else {
            (from_range.0, to_range.1)
        };

        let (from_prefs, to_prefs, is_decision_convention) =
            preferred_sides(from_step, from_row, to_step, to_row, line.label.as_deref());

        let (from_side, to_side) = if let (Some(from_rect), Some(to_rect)) = (
            step_rects.get(from_step.id.as_str()).copied(),
            step_rects.get(to_step.id.as_str()).copied(),
        ) {
            pick_obstacle_aware_pair(
                line,
                from_step,
                from_rect,
                to_step,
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

/// Resolve `(from_side, to_side)` for a candidate new or reconnected connector using the same
/// obstacle-aware, SOP-convention, and port-deconfliction rules as full layout.
///
/// Pass `replacing_line_id = Some(id)` when reconnecting an existing line so its existing label
/// is preserved for Decision `Yes`/`No` conventions and its old port reservations are excluded.
pub fn preview_line_sides(
    flow: &Flow,
    layout: &ComputedLayout,
    replacing_line_id: Option<&str>,
    from: &End,
    to: &End,
) -> Option<(Side, Side)> {
    if from.step == to.step
        || !layout.step_rects.contains_key(&from.step)
        || !layout.step_rects.contains_key(&to.step)
    {
        return None;
    }
    if let (Some(fs), Some(ts)) = (from.side, to.side) {
        return Some((fs, ts));
    }
    let mut preview = flow.clone();
    let target_idx = if let Some(id) = replacing_line_id {
        let idx = preview.lines.iter().position(|line| line.id == id)?;
        preview.lines[idx].from = from.clone();
        preview.lines[idx].to = to.clone();
        preview.lines[idx].via.clear();
        idx
    } else {
        preview.lines.push(Line {
            id: String::new(),
            from: from.clone(),
            to: to.clone(),
            label: None,
            label_offset: None,
            via: Vec::new(),
            style: TextStyle::default(),
        });
        preview.lines.len() - 1
    };
    let obstacles = collect_obstacles(&preview, &layout.step_rects);
    resolve_all_line_sides_with_geometry(&preview, &layout.step_rects, &obstacles)
        .get(target_idx)
        .copied()
}

/// Update optional port-side overrides on a connector (clears manual bend waypoints and clears
/// anchors when a side changes or resets to `None`).
pub fn set_line_sides(
    flow: &Flow,
    line_id: &str,
    from_side: Option<Side>,
    to_side: Option<Side>,
) -> Flow {
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == line_id {
            if line.from.side != from_side || from_side.is_none() {
                line.from.anchor = None;
            }
            if line.to.side != to_side || to_side.is_none() {
                line.to.anchor = None;
            }
            line.from.side = from_side;
            line.to.side = to_side;
            line.via.clear();
            break;
        }
    }
    out
}

/// Update optional fractional anchor overrides (`50..=950` permille) on a connector's endpoints.
pub fn set_line_anchors(
    flow: &Flow,
    line_id: &str,
    from_anchor: Option<u16>,
    to_anchor: Option<u16>,
) -> Flow {
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == line_id {
            line.from.anchor =
                from_anchor.map(|a| a.clamp(MIN_ANCHOR_PERMILLE, MAX_ANCHOR_PERMILLE));
            line.to.anchor = to_anchor.map(|a| a.clamp(MIN_ANCHOR_PERMILLE, MAX_ANCHOR_PERMILLE));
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

/// Reset a connector completely back to automatic routing (clears manual bends, port sides, and anchors).
pub fn reset_line_routing(flow: &Flow, line_id: &str) -> Flow {
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == line_id {
            line.from.side = None;
            line.from.anchor = None;
            line.to.side = None;
            line.to.anchor = None;
            line.via.clear();
            break;
        }
    }
    out
}

/// True when `line` has at least one manual port-side or anchor override.
pub const fn has_side_override(line: &Line) -> bool {
    line.from.side.is_some()
        || line.to.side.is_some()
        || line.from.anchor.is_some()
        || line.to.anchor.is_some()
}

/// True when `line` has either manual port-side overrides or manual bend waypoints.
pub const fn has_manual_routing(line: &Line) -> bool {
    has_side_override(line) || !line.via.is_empty()
}

fn pick_obstacle_aware_pair(
    line: &Line,
    from_step: &Step,
    from_rect: Rect,
    to_step: &Step,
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
        let from_frac = resolve_end_anchor_frac(
            from_step,
            from_rect,
            fs,
            line.from.anchor,
            Some(to_step),
            Some(to_rect),
        );
        let start = end_point_step_at(from_step.kind, from_rect, fs, from_frac);
        let from_stub_blocked =
            u8::from(from_explicit.is_none() && stub_hits_obstacle(start, fs, obstacles));
        // Tall multi-row horizontal edges support distinct per-row ports without congestion.
        let from_used =
            if from_explicit.is_some() || (from_step.is_multi_row() && fs.is_horizontal()) {
                0
            } else {
                from_counts[side_idx(fs)]
            };
        let conv_mismatch =
            u8::from(from_explicit.is_none() && is_decision_convention && fs != from_prefs[0]);

        for (t_rank, &ts) in to_cands.iter().enumerate() {
            let to_frac = resolve_end_anchor_frac(
                to_step,
                to_rect,
                ts,
                line.to.anchor,
                Some(from_step),
                Some(from_rect),
            );
            let end = end_point_step_at(to_step.kind, to_rect, ts, to_frac);
            let to_stub_blocked =
                u8::from(to_explicit.is_none() && stub_hits_obstacle(end, ts, obstacles));
            let to_used = if to_explicit.is_some() || (to_step.is_multi_row() && ts.is_horizontal())
            {
                0
            } else {
                to_counts[side_idx(ts)]
            };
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

fn stub_hits_obstacle(start: Point, side: Side, obstacles: &[Rect]) -> bool {
    let dir = side.direction();
    let stub_end = Point::new(start.x + dir.x * STUB, start.y + dir.y * STUB);
    segment_hits_any_obstacle(start, stub_end, obstacles, true, false)
}

fn preferred_sides(
    from: &Step,
    from_row: (usize, u16),
    to: &Step,
    to_row: (usize, u16),
    label: Option<&str>,
) -> ([Side; 4], [Side; 4], bool) {
    let d_col = i32::from(to.col) - i32::from(from.col);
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
