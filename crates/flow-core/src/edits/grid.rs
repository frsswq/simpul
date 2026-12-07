//! Grid slot placement, column/track insertion, step movement, and directional chaining.

use std::collections::{HashMap, HashSet};

use super::columns::{shift_page_breaks_delete, shift_page_breaks_insert};
use super::{
    add_line, compact_lane_tracks_with_spacing, first_free_track, has_lane, insert_column,
    is_slot_occupied, place_step, prune_spacing_for_flow, reconcile_line_vias, set_label,
    span_conflicts, step_vertical_interval,
};
use crate::model::{End, Flow, GridSlot, Side, Step, StepKind};

fn track_shift_would_overflow(
    steps: &[Step],
    lane: &str,
    insert_track: u16,
    ignore_id: Option<&str>,
) -> bool {
    steps.iter().any(|s| {
        if ignore_id.is_some_and(|id| s.id == id) {
            return false;
        }
        (s.lane == lane && s.track >= insert_track && s.track == u16::MAX)
            || (s.effective_end_lane() == lane
                && s.effective_end_track() >= insert_track
                && s.effective_end_track() == u16::MAX)
    })
}

fn shift_steps_for_inserted_track(
    steps: &mut [Step],
    lane: &str,
    insert_track: u16,
    ignore_id: Option<&str>,
) {
    for step in steps {
        if ignore_id.is_some_and(|id| step.id == id) {
            continue;
        }
        if step.lane == lane {
            if step.track >= insert_track {
                step.track += 1;
                if step.end_lane.is_none()
                    && let Some(ref mut et) = step.end_track
                {
                    *et += 1;
                }
            } else if step.end_lane.is_none()
                && let Some(ref mut et) = step.end_track
                && *et >= insert_track
            {
                *et += 1;
            }
        } else if step.end_lane.as_deref() == Some(lane) {
            let et = step.effective_end_track();
            if et >= insert_track {
                step.end_track = Some(et + 1);
            }
        }
    }
}

fn preserved_span_for_target(
    flow: &Flow,
    src: &Step,
    target_lane: &str,
    target_track: u16,
) -> (Option<String>, Option<u16>) {
    if !src.kind.allows_span() {
        return (None, None);
    }
    if src.end_lane.is_some() {
        let span_delta = src
            .spanned_lane_range(&flow.lanes)
            .map_or(0, |(s, e)| e - s);
        let next_end_lane = flow
            .lanes
            .iter()
            .position(|l| l.id == target_lane)
            .and_then(|start_i| {
                let end_i = (start_i + span_delta).min(flow.lanes.len().saturating_sub(1));
                (end_i > start_i).then(|| flow.lanes[end_i].id.clone())
            });
        let next_end_track = if next_end_lane.is_some() {
            src.end_track
        } else {
            None
        };
        (next_end_lane, next_end_track)
    } else if let Some(et) = src.end_track {
        let delta = et.saturating_sub(src.track);
        let next_end_track = (delta > 0)
            .then(|| target_track.checked_add(delta))
            .flatten();
        (None, next_end_track)
    } else {
        (None, None)
    }
}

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
    if !has_lane(flow, lane) || track_shift_would_overflow(&flow.steps, lane, insert_track, None) {
        return (flow.clone(), None);
    }
    let mut shifted = flow.clone();
    shift_steps_for_inserted_track(&mut shifted.steps, lane, insert_track, None);
    if span_conflicts(
        &shifted.lanes,
        &shifted.steps,
        lane,
        None,
        insert_track,
        None,
        col,
        None,
    ) {
        return (flow.clone(), None);
    }
    shifted.spacing.shift_row_gaps_insert(lane, insert_track);
    reconcile_line_vias(flow, &mut shifted);
    let (mut placed, id) = place_step(&shifted, kind, GridSlot::new(lane, insert_track, col));
    if id.is_some() {
        prune_spacing_for_flow(&placed.lanes, &placed.steps, &mut placed.spacing);
        (placed, id)
    } else {
        (flow.clone(), None)
    }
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
    let (next_end_lane, next_end_track) =
        preserved_span_for_target(flow, &flow.steps[orig_idx], lane, track);
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id != step_id && step.col >= at_col {
            step.col += 1;
        }
    }
    out.spacing.shift_col_gaps_insert(at_col);
    shift_page_breaks_insert(&mut out.page_breaks, at_col);
    let shifted_old_col = if old_col >= at_col {
        old_col.checked_add(1)
    } else {
        Some(old_col)
    };
    if let Some(step) = out.steps.iter_mut().find(|s| s.id == step_id) {
        lane.clone_into(&mut step.lane);
        step.end_lane = next_end_lane;
        step.track = track;
        step.end_track = next_end_track;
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
        out.spacing.shift_col_gaps_delete(old_c);
        shift_page_breaks_delete(&mut out.page_breaks, old_c);
    }
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Move `step_id` into a newly opened track (sub-row) at `insert_track` inside `lane` at `col`.
///
/// Preserves `step_id`'s multi-row span when it fits without collision at the target row;
/// otherwise collapses to a single-row step if that fits, or rejects cleanly.
pub fn move_step_to_new_track(
    flow: &Flow,
    step_id: &str,
    lane: &str,
    insert_track: u16,
    col: u16,
) -> Flow {
    let Some(orig_idx) = flow.steps.iter().position(|s| s.id == step_id) else {
        return flow.clone();
    };
    if !has_lane(flow, lane)
        || track_shift_would_overflow(&flow.steps, lane, insert_track, Some(step_id))
    {
        return flow.clone();
    }
    let (candidate_end_lane, candidate_end_track) =
        preserved_span_for_target(flow, &flow.steps[orig_idx], lane, insert_track);
    let mut out = flow.clone();
    shift_steps_for_inserted_track(&mut out.steps, lane, insert_track, Some(step_id));
    let (resolved_end_lane, resolved_end_track) = if (candidate_end_lane.is_some()
        || candidate_end_track.is_some())
        && !span_conflicts(
            &out.lanes,
            &out.steps,
            lane,
            candidate_end_lane.as_deref(),
            insert_track,
            candidate_end_track,
            col,
            Some(step_id),
        ) {
        (candidate_end_lane, candidate_end_track)
    } else if !span_conflicts(
        &out.lanes,
        &out.steps,
        lane,
        None,
        insert_track,
        None,
        col,
        Some(step_id),
    ) {
        (None, None)
    } else {
        return flow.clone();
    };
    out.spacing.shift_row_gaps_insert(lane, insert_track);
    if let Some(step) = out.steps.iter_mut().find(|s| s.id == step_id) {
        lane.clone_into(&mut step.lane);
        step.end_lane = resolved_end_lane;
        step.track = insert_track;
        step.end_track = resolved_end_track;
        step.col = col;
    }
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Chain a new step onto a new top or bottom row (track) inside the same swimlane
/// (or bottom spanned swimlane when `below` is true on a multi-row step) at `from_id`'s column.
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
    let (lane, insert_track) = if below {
        let Some(t) = from.effective_end_track().checked_add(1) else {
            return (flow.clone(), None);
        };
        (from.effective_end_lane().to_owned(), t)
    } else {
        (from.lane.clone(), from.track)
    };
    let col = from.col;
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
/// If `target` is occupied by another single-row step and `step_id` is single-row, the two steps
/// **swap** slots atomically so `UniqueOccupiedSlot` always holds.
pub fn move_step_to_slot(flow: &Flow, step_id: &str, target: GridSlot) -> Flow {
    if !has_lane(flow, &target.lane) {
        return flow.clone();
    }
    let Some(src_idx) = flow.steps.iter().position(|s| s.id == step_id) else {
        return flow.clone();
    };
    let src_step = &flow.steps[src_idx];
    let src_slot = src_step.slot();
    if src_slot == target {
        return flow.clone();
    }

    let (next_end_lane, next_end_track) =
        preserved_span_for_target(flow, src_step, &target.lane, target.track);

    let mut out = flow.clone();
    let exact_occupant = out.steps.iter().position(|s| {
        s.id != step_id && s.lane == target.lane && s.track == target.track && s.col == target.col
    });

    // Swap two single-row steps atomically when dropping directly onto an occupied single-row slot.
    if !src_step.is_multi_row()
        && let Some(other_idx) = exact_occupant
        && !out.steps[other_idx].is_multi_row()
    {
        out.steps[src_idx].lane = target.lane;
        out.steps[src_idx].track = target.track;
        out.steps[src_idx].col = target.col;
        out.steps[other_idx].lane = src_slot.lane;
        out.steps[other_idx].track = src_slot.track;
        out.steps[other_idx].col = src_slot.col;
    } else {
        if span_conflicts(
            &flow.lanes,
            &flow.steps,
            &target.lane,
            next_end_lane.as_deref(),
            target.track,
            next_end_track,
            target.col,
            Some(step_id),
        ) {
            return flow.clone();
        }
        out.steps[src_idx].lane = target.lane;
        out.steps[src_idx].end_lane = next_end_lane;
        out.steps[src_idx].track = target.track;
        out.steps[src_idx].end_track = next_end_track;
        out.steps[src_idx].col = target.col;
    }

    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Move `step_id` to `target_lane` while keeping its current column unchanged.
///
/// Places the step on track `0` when free, or on the next non-conflicting track at that column
/// inside `target_lane` so unrelated columns never shift. Multi-lane spans collapse cleanly to
/// the chosen single lane.
pub fn move_step_to_lane(flow: &Flow, step_id: &str, target_lane: &str) -> Flow {
    if !has_lane(flow, target_lane) {
        return flow.clone();
    }
    let Some(src_idx) = flow.steps.iter().position(|s| s.id == step_id) else {
        return flow.clone();
    };
    let src = &flow.steps[src_idx];
    if src.lane == target_lane && src.end_lane.is_none() {
        return flow.clone();
    }
    let col = src.col;
    let mut track = 0u16;
    while span_conflicts(
        &flow.lanes,
        &flow.steps,
        target_lane,
        None,
        track,
        None,
        col,
        Some(step_id),
    ) {
        let Some(next_track) = track.checked_add(1) else {
            return flow.clone();
        };
        track = next_track;
    }

    let mut out = flow.clone();
    target_lane.clone_into(&mut out.steps[src_idx].lane);
    out.steps[src_idx].end_lane = None;
    out.steps[src_idx].track = track;
    out.steps[src_idx].end_track = None;
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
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

    let fixed_intervals: Vec<(u16, (usize, u16), (usize, u16))> = flow
        .steps
        .iter()
        .filter(|s| !step_ids.contains(&s.id))
        .filter_map(|s| {
            let (lo, hi) = step_vertical_interval(
                &flow.lanes,
                &s.lane,
                s.end_lane.as_deref(),
                s.track,
                s.end_track,
            )?;
            Some((s.col, lo, hi))
        })
        .collect();

    let mut planned: HashMap<&str, (String, Option<String>, u16, Option<u16>, u16)> =
        HashMap::new();
    let mut new_intervals: Vec<(u16, (usize, u16), (usize, u16))> = Vec::new();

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
        let next_end_lane = if let Some(ref end_id) = step.end_lane {
            let Some(&cur_end_idx) = lane_index.get(end_id.as_str()) else {
                return flow.clone();
            };
            let Some(next_end_idx) = cur_end_idx.checked_add_signed(d_lane) else {
                return flow.clone();
            };
            let Some(end_l) = flow.lanes.get(next_end_idx) else {
                return flow.clone();
            };
            Some(end_l.id.clone())
        } else {
            None
        };
        let next_col_i = i64::from(step.col) + (d_col as i64);
        let Ok(next_col) = u16::try_from(next_col_i) else {
            return flow.clone();
        };
        let Some((lo, hi)) = step_vertical_interval(
            &flow.lanes,
            &next_lane.id,
            next_end_lane.as_deref(),
            step.track,
            step.end_track,
        ) else {
            return flow.clone();
        };
        let collides = fixed_intervals
            .iter()
            .chain(new_intervals.iter())
            .any(|&(c, olo, ohi)| c == next_col && lo <= ohi && olo <= hi);
        if collides {
            return flow.clone();
        }
        new_intervals.push((next_col, lo, hi));
        planned.insert(
            step.id.as_str(),
            (
                next_lane.id.clone(),
                next_end_lane,
                step.track,
                step.end_track,
                next_col,
            ),
        );
    }

    let mut out = flow.clone();
    for step in &mut out.steps {
        if let Some((lane, end_lane, track, end_track, col)) = planned.get(step.id.as_str()) {
            step.lane.clone_from(lane);
            step.end_lane.clone_from(end_lane);
            step.track = *track;
            step.end_track = *end_track;
            step.col = *col;
        }
    }
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Find the nearest step in `side` direction along the grid from `from_id`.
pub fn step_toward<'a>(flow: &'a Flow, from_id: &str, side: Side) -> Option<&'a Step> {
    let from = flow.steps.iter().find(|step| step.id == from_id)?;
    let (from_lo, from_hi) = from.spanned_row_range(&flow.lanes)?;
    let horizontal_match = |s: &Step| -> Option<(u16, u8)> {
        let (s_lo, s_hi) = s.spanned_row_range(&flow.lanes)?;
        if from_lo > s_hi || s_lo > from_hi {
            return None;
        }
        let same_row = s.lane == from.lane && s.track == from.track;
        Some((s.col, u8::from(!same_row)))
    };

    match side {
        Side::Right => flow
            .steps
            .iter()
            .filter(|s| s.id != from.id && s.col > from.col)
            .filter_map(|s| horizontal_match(s).map(|(c, tier)| ((c, tier), s)))
            .min_by_key(|(key, _)| *key)
            .map(|(_, s)| s),
        Side::Left => flow
            .steps
            .iter()
            .filter(|s| s.id != from.id && s.col < from.col)
            .filter_map(|s| horizontal_match(s).map(|(c, tier)| ((std::cmp::Reverse(c), tier), s)))
            .min_by_key(|(key, _)| *key)
            .map(|(_, s)| s),
        Side::Bottom => flow
            .steps
            .iter()
            .filter_map(|s| {
                if s.col != from.col || s.id == from.id {
                    return None;
                }
                let (s_lo, _) = s.spanned_row_range(&flow.lanes)?;
                (s_lo > from_hi).then_some((s_lo, s))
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
                let (_, s_hi) = s.spanned_row_range(&flow.lanes)?;
                (s_hi < from_lo).then_some((s_hi, s))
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
            let end_lane_idx = from
                .spanned_lane_range(&flow.lanes)
                .map_or(lane_idx, |(_, e)| e);
            if let Some(next_lane) = flow.lanes.get(end_lane_idx + 1) {
                let Some(track) = first_free_track(flow, &next_lane.id, from.col) else {
                    return (flow.clone(), None);
                };
                (
                    flow.clone(),
                    GridSlot::new(next_lane.id.clone(), track, from.col),
                )
            } else {
                let end_lane_id = from.effective_end_lane();
                let Some(track) = first_free_track(flow, end_lane_id, from.col) else {
                    return (flow.clone(), None);
                };
                (
                    flow.clone(),
                    GridSlot::new(end_lane_id.to_owned(), track, from.col),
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
                let (with_step, Some(new_id)) =
                    place_step_in_new_track(flow, kind, &from.lane, 0, from.col)
                else {
                    return (flow.clone(), None);
                };
                let (mut final_flow, line_id) =
                    add_line(&with_step, End::auto(from_id), End::auto(&new_id));
                if let (Some(lid), Some(lbl)) = (line_id, label.filter(|s| !s.is_empty())) {
                    final_flow = set_label(&final_flow, &lid, Some(lbl));
                }
                return (final_flow, Some(new_id));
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
