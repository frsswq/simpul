//! Grid-aware automatic port side selection with SOP conventions and port deconfliction.

use std::collections::HashMap;

use crate::model::{Flow, Line, Side, Step, StepKind};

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

/// Update optional port-side overrides on a connector.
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
            break;
        }
    }
    out
}

/// Clear manual port-side overrides on a connector so it returns to automatic routing.
pub fn reset_line_sides(flow: &Flow, line_id: &str) -> Flow {
    set_line_sides(flow, line_id, None, None)
}

/// True when `line` has at least one manual port-side override.
pub const fn has_side_override(line: &Line) -> bool {
    line.from.side.is_some() || line.to.side.is_some()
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
