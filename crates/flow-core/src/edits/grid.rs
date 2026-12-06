//! Grid slot placement, column/track insertion, step movement, and directional chaining.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{
    add_line, compact_lane_tracks, first_free_track, has_lane, has_step, is_slot_occupied,
    place_step, reconcile_line_vias, remove_items, set_label,
};
use crate::model::{End, Flow, GridSlot, Side, Step, StepKind};

/// Insert an empty column at `at_col` and place a new step at `(lane, track, at_col)`.
pub fn place_step_in_new_column(
    flow: &Flow,
    kind: StepKind,
    lane: &str,
    track: u16,
    at_col: u16,
) -> (Flow, Option<String>) {
    if !has_lane(flow, lane)
        || flow
            .steps
            .iter()
            .any(|s| s.col >= at_col && s.col == u16::MAX)
    {
        return (flow.clone(), None);
    }
    let shifted = insert_column(flow, at_col);
    place_step(&shifted, kind, GridSlot::new(lane, track, at_col))
}

/// Open a new track (sub-row) at `insert_track` inside `lane` (shifting existing tracks
/// `>= insert_track` in that lane down by 1) and place a new step at `(lane, insert_track, col)`.
pub fn place_step_in_new_track(
    flow: &Flow,
    kind: StepKind,
    lane: &str,
    insert_track: u16,
    col: u16,
) -> (Flow, Option<String>) {
    if !has_lane(flow, lane)
        || flow
            .steps
            .iter()
            .any(|s| s.lane == lane && s.track >= insert_track && s.track == u16::MAX)
    {
        return (flow.clone(), None);
    }
    let mut shifted = flow.clone();
    for step in &mut shifted.steps {
        if step.lane == lane && step.track >= insert_track {
            step.track += 1;
        }
    }
    reconcile_line_vias(flow, &mut shifted);
    place_step(&shifted, kind, GridSlot::new(lane, insert_track, col))
}

/// Move `step_id` into a newly inserted column at `at_col` on `(lane, track)`.
///
/// If moving `step_id` leaves its previous column completely empty, that empty column is
/// removed automatically so no stray blank columns linger.
pub fn move_step_to_new_column(
    flow: &Flow,
    step_id: &str,
    lane: &str,
    track: u16,
    at_col: u16,
) -> Flow {
    if !has_lane(flow, lane) {
        return flow.clone();
    }
    let Some(orig_idx) = flow.steps.iter().position(|s| s.id == step_id) else {
        return flow.clone();
    };
    if flow
        .steps
        .iter()
        .any(|s| s.id != step_id && s.col >= at_col && s.col == u16::MAX)
    {
        return flow.clone();
    }
    let old_col = flow.steps[orig_idx].col;
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id != step_id && step.col >= at_col {
            step.col += 1;
        }
    }
    let shifted_old_col = if old_col >= at_col {
        old_col.checked_add(1)
    } else {
        Some(old_col)
    };
    if let Some(step) = out.steps.iter_mut().find(|s| s.id == step_id) {
        lane.clone_into(&mut step.lane);
        step.track = track;
        step.col = at_col;
    }
    if let Some(old_c) = shifted_old_col
        && !out.steps.iter().any(|s| s.col == old_c)
    {
        for step in &mut out.steps {
            if step.col > old_c {
                step.col -= 1;
            }
        }
    }
    compact_lane_tracks(&mut out.steps);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Move `step_id` into a newly opened track (sub-row) at `insert_track` inside `lane` at `col`.
pub fn move_step_to_new_track(
    flow: &Flow,
    step_id: &str,
    lane: &str,
    insert_track: u16,
    col: u16,
) -> Flow {
    if !has_lane(flow, lane)
        || !has_step(flow, step_id)
        || flow.steps.iter().any(|s| {
            s.id != step_id && s.lane == lane && s.track >= insert_track && s.track == u16::MAX
        })
    {
        return flow.clone();
    }
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id != step_id && step.lane == lane && step.track >= insert_track {
            step.track += 1;
        }
    }
    if let Some(step) = out.steps.iter_mut().find(|s| s.id == step_id) {
        lane.clone_into(&mut step.lane);
        step.track = insert_track;
        step.col = col;
    }
    compact_lane_tracks(&mut out.steps);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Chain a new step onto a new top or bottom row (track) inside the **same** swimlane
/// at the source step's column, auto-connecting them.
pub fn chain_step_same_lane(
    flow: &Flow,
    from_id: &str,
    below: bool,
    kind: StepKind,
    label: Option<String>,
) -> (Flow, Option<String>) {
    let Some(from) = flow.steps.iter().find(|step| step.id == from_id) else {
        return (flow.clone(), None);
    };
    let lane = from.lane.clone();
    let col = from.col;
    let Some(insert_track) = (if below {
        from.track.checked_add(1)
    } else {
        Some(from.track)
    }) else {
        return (flow.clone(), None);
    };
    let (with_step, Some(new_id)) = place_step_in_new_track(flow, kind, &lane, insert_track, col)
    else {
        return (flow.clone(), None);
    };
    let (mut final_flow, line_id) = add_line(&with_step, End::auto(from_id), End::auto(&new_id));
    if let (Some(lid), Some(lbl)) = (line_id, label.filter(|s| !s.is_empty())) {
        final_flow = set_label(&final_flow, &lid, Some(lbl));
    }
    (final_flow, Some(new_id))
}

/// Move `step_id` to `target`.
///
/// If `target` is occupied by another step, the two steps **swap** slots atomically so
/// `UniqueOccupiedSlot` always holds.
pub fn move_step_to_slot(flow: &Flow, step_id: &str, target: GridSlot) -> Flow {
    if !has_lane(flow, &target.lane) {
        return flow.clone();
    }
    let Some(src_idx) = flow.steps.iter().position(|s| s.id == step_id) else {
        return flow.clone();
    };
    let src_slot = flow.steps[src_idx].slot();
    if src_slot == target {
        return flow.clone();
    }

    let mut out = flow.clone();
    let occupant_idx = out
        .steps
        .iter()
        .position(|s| s.lane == target.lane && s.track == target.track && s.col == target.col);

    out.steps[src_idx].lane = target.lane;
    out.steps[src_idx].track = target.track;
    out.steps[src_idx].col = target.col;

    if let Some(other_idx) = occupant_idx {
        out.steps[other_idx].lane = src_slot.lane;
        out.steps[other_idx].track = src_slot.track;
        out.steps[other_idx].col = src_slot.col;
    }

    compact_lane_tracks(&mut out.steps);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Move a batch of selected steps by `(d_lane, d_col)` atomically.
///
/// Rejects the entire move if any destination falls out of bounds or collides with an
/// unselected step.
pub fn move_steps_by_delta<S: std::hash::BuildHasher>(
    flow: &Flow,
    step_ids: &HashSet<String, S>,
    d_lane: isize,
    d_col: isize,
) -> Flow {
    if step_ids.is_empty() || (d_lane == 0 && d_col == 0) {
        return flow.clone();
    }

    let lane_index: HashMap<&str, usize> = flow
        .lanes
        .iter()
        .enumerate()
        .map(|(idx, lane)| (lane.id.as_str(), idx))
        .collect();

    let fixed_slots: HashSet<(&str, u16, u16)> = flow
        .steps
        .iter()
        .filter(|s| !step_ids.contains(&s.id))
        .map(|s| (s.lane.as_str(), s.track, s.col))
        .collect();

    let mut planned: HashMap<&str, (String, u16, u16)> = HashMap::new();
    let mut new_slots: HashSet<(String, u16, u16)> = HashSet::new();

    for step in &flow.steps {
        if !step_ids.contains(&step.id) {
            continue;
        }
        let Some(&cur_lane_idx) = lane_index.get(step.lane.as_str()) else {
            return flow.clone();
        };
        let Some(next_lane_idx) = cur_lane_idx.checked_add_signed(d_lane) else {
            return flow.clone();
        };
        let Some(next_lane) = flow.lanes.get(next_lane_idx) else {
            return flow.clone();
        };
        let next_col_i = i64::from(step.col) + (d_col as i64);
        let Ok(next_col) = u16::try_from(next_col_i) else {
            return flow.clone();
        };
        if fixed_slots.contains(&(next_lane.id.as_str(), step.track, next_col)) {
            return flow.clone();
        }
        let dest = (next_lane.id.clone(), step.track, next_col);
        if !new_slots.insert(dest.clone()) {
            return flow.clone();
        }
        planned.insert(step.id.as_str(), dest);
    }

    let mut out = flow.clone();
    for step in &mut out.steps {
        if let Some((lane, track, col)) = planned.get(step.id.as_str()) {
            step.lane.clone_from(lane);
            step.track = *track;
            step.col = *col;
        }
    }
    compact_lane_tracks(&mut out.steps);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Insert an empty column at `at_col`, shifting every step at `col >= at_col` right by 1.
///
/// Rejects the shift if any step at `col >= at_col` is already at `u16::MAX` so
/// `UniqueOccupiedSlot` is never violated by saturating overflow.
pub fn insert_column(flow: &Flow, at_col: u16) -> Flow {
    if flow
        .steps
        .iter()
        .any(|s| s.col >= at_col && s.col == u16::MAX)
    {
        return flow.clone();
    }
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.col >= at_col {
            step.col += 1;
        }
    }
    out.spacing.shift_col_gaps_insert(at_col);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Delete column `col`, removing any steps inside it (and attached lines) and shifting
/// columns `> col` left by 1.
pub fn delete_column(flow: &Flow, col: u16) -> Flow {
    let gone: HashSet<String> = flow
        .steps
        .iter()
        .filter(|s| s.col == col)
        .map(|s| s.id.clone())
        .collect();
    let pruned = remove_items(flow, &gone);
    let mut out = pruned.clone();
    for step in &mut out.steps {
        if step.col > col {
            step.col -= 1;
        }
    }
    out.spacing.shift_col_gaps_delete(col);
    compact_lane_tracks(&mut out.steps);
    reconcile_line_vias(&pruned, &mut out);
    out
}

/// Compact all empty columns and empty tracks while preserving relative order.
pub fn compact_grid(flow: &Flow) -> Flow {
    let used_cols: BTreeSet<u16> = flow.steps.iter().map(|s| s.col).collect();
    let col_map: HashMap<u16, u16> = used_cols
        .into_iter()
        .enumerate()
        .map(|(new_c, old_c)| (old_c, new_c as u16))
        .collect();

    let mut out = flow.clone();
    for step in &mut out.steps {
        if let Some(&mapped) = col_map.get(&step.col) {
            step.col = mapped;
        }
    }
    let old_col_gaps = std::mem::take(&mut out.spacing.col_gaps);
    for (old_c, gap) in old_col_gaps {
        if let Some(&new_c) = col_map.get(&old_c) {
            out.spacing.col_gaps.insert(new_c, gap);
        }
    }
    compact_lane_tracks(&mut out.steps);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Find the nearest step in `side` direction along the grid from `from_id`.
///
/// Left/Right stay on the same `(lane, track)`; Top/Bottom stay on the same `col`.
pub fn step_toward<'a>(flow: &'a Flow, from_id: &str, side: Side) -> Option<&'a Step> {
    let from = flow.steps.iter().find(|step| step.id == from_id)?;
    let lane_rank: HashMap<&str, usize> = flow
        .lanes
        .iter()
        .enumerate()
        .map(|(idx, lane)| (lane.id.as_str(), idx))
        .collect();
    let from_lane_idx = lane_rank.get(from.lane.as_str()).copied()?;

    match side {
        Side::Right => flow
            .steps
            .iter()
            .filter(|s| s.lane == from.lane && s.track == from.track && s.col > from.col)
            .min_by_key(|s| s.col),
        Side::Left => flow
            .steps
            .iter()
            .filter(|s| s.lane == from.lane && s.track == from.track && s.col < from.col)
            .max_by_key(|s| s.col),
        Side::Bottom => flow
            .steps
            .iter()
            .filter_map(|s| {
                if s.col != from.col || s.id == from.id {
                    return None;
                }
                let l_idx = lane_rank.get(s.lane.as_str()).copied()?;
                let key = (l_idx, s.track);
                (key > (from_lane_idx, from.track)).then_some((key, s))
            })
            .min_by_key(|(key, _)| *key)
            .map(|(_, s)| s),
        Side::Top => flow
            .steps
            .iter()
            .filter_map(|s| {
                if s.col != from.col || s.id == from.id {
                    return None;
                }
                let l_idx = lane_rank.get(s.lane.as_str()).copied()?;
                let key = (l_idx, s.track);
                (key < (from_lane_idx, from.track)).then_some((key, s))
            })
            .max_by_key(|(key, _)| *key)
            .map(|(_, s)| s),
    }
}

/// Connect `from_id` to the nearest step in `side` direction on the grid.
pub fn connect_toward(flow: &Flow, from_id: &str, side: Side) -> (Flow, Option<String>) {
    let Some(target) = step_toward(flow, from_id, side) else {
        return (flow.clone(), None);
    };
    let target_id = target.id.clone();
    add_line(flow, End::auto(from_id), End::auto(target_id))
}

/// Strict grid quick-add (`chain_step`): create a new step from `from_id` in `side` direction
/// and auto-connect them.
///
/// - `Right`: places at `(lane, track, col + 1)`, ripple-inserting a column if occupied.
/// - `Left`: places to the left, ripple-inserting a column if `col == 0` or occupied.
/// - `Bottom`: places in the next swimlane at `col` (first free track), or next free track in
///   the current lane if already on the bottom swimlane.
/// - `Top`: places in the previous swimlane at `col` (first free track), or shifts tracks down
///   in the top swimlane if already on lane 0.
pub fn chain_step(
    flow: &Flow,
    from_id: &str,
    side: Side,
    kind: StepKind,
    label: Option<String>,
) -> (Flow, Option<String>) {
    let Some(from) = flow.steps.iter().find(|step| step.id == from_id) else {
        return (flow.clone(), None);
    };
    let Some(lane_idx) = flow.lanes.iter().position(|lane| lane.id == from.lane) else {
        return (flow.clone(), None);
    };

    let (working_flow, target_slot) = match side {
        Side::Right => {
            let Some(target_col) = from.col.checked_add(1) else {
                return (flow.clone(), None);
            };
            let shifted = if is_slot_occupied(flow, &from.lane, from.track, target_col) {
                if flow
                    .steps
                    .iter()
                    .any(|s| s.col >= target_col && s.col == u16::MAX)
                {
                    return (flow.clone(), None);
                }
                insert_column(flow, target_col)
            } else {
                flow.clone()
            };
            (
                shifted,
                GridSlot::new(from.lane.clone(), from.track, target_col),
            )
        }
        Side::Left => {
            if from.col == 0 {
                if flow.steps.iter().any(|s| s.col == u16::MAX) {
                    return (flow.clone(), None);
                }
                let shifted = insert_column(flow, 0);
                (shifted, GridSlot::new(from.lane.clone(), from.track, 0))
            } else {
                let target_col = from.col - 1;
                if is_slot_occupied(flow, &from.lane, from.track, target_col) {
                    if flow
                        .steps
                        .iter()
                        .any(|s| s.col >= from.col && s.col == u16::MAX)
                    {
                        return (flow.clone(), None);
                    }
                    let shifted = insert_column(flow, from.col);
                    (
                        shifted,
                        GridSlot::new(from.lane.clone(), from.track, from.col),
                    )
                } else {
                    (
                        flow.clone(),
                        GridSlot::new(from.lane.clone(), from.track, target_col),
                    )
                }
            }
        }
        Side::Bottom => {
            if let Some(next_lane) = flow.lanes.get(lane_idx + 1) {
                let Some(track) = first_free_track(flow, &next_lane.id, from.col) else {
                    return (flow.clone(), None);
                };
                (
                    flow.clone(),
                    GridSlot::new(next_lane.id.clone(), track, from.col),
                )
            } else {
                let Some(track) = first_free_track(flow, &from.lane, from.col) else {
                    return (flow.clone(), None);
                };
                (
                    flow.clone(),
                    GridSlot::new(from.lane.clone(), track, from.col),
                )
            }
        }
        Side::Top => {
            if let Some(prev_lane) = lane_idx.checked_sub(1).and_then(|i| flow.lanes.get(i)) {
                let Some(track) = first_free_track(flow, &prev_lane.id, from.col) else {
                    return (flow.clone(), None);
                };
                (
                    flow.clone(),
                    GridSlot::new(prev_lane.id.clone(), track, from.col),
                )
            } else {
                if flow
                    .steps
                    .iter()
                    .any(|s| s.lane == from.lane && s.track == u16::MAX)
                {
                    return (flow.clone(), None);
                }
                // Already in lane 0: open track 0 by shifting lane 0 steps down one track.
                let mut shifted = flow.clone();
                for step in &mut shifted.steps {
                    if step.lane == from.lane {
                        step.track += 1;
                    }
                }
                reconcile_line_vias(flow, &mut shifted);
                (shifted, GridSlot::new(from.lane.clone(), 0, from.col))
            }
        }
    };

    let (with_step, Some(new_id)) = place_step(&working_flow, kind, target_slot) else {
        return (flow.clone(), None);
    };
    let (mut final_flow, line_id) = add_line(&with_step, End::auto(from_id), End::auto(&new_id));
    if let (Some(lid), Some(lbl)) = (line_id, label.filter(|s| !s.is_empty())) {
        final_flow = set_label(&final_flow, &lid, Some(lbl));
    }
    (final_flow, Some(new_id))
}
