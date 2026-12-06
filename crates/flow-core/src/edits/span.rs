//! Pure functional multi-row and multi-lane span edits and vertical interval occupancy checks.

use std::collections::HashMap;

use super::{compact_lane_tracks_with_spacing, prune_spacing_for_flow, reconcile_line_vias};
use crate::model::{Flow, Lane, Step};

/// Vertical `(lane_idx, track)` occupancy interval for a step in its column.
///
/// Every step occupies the exact closed interval `[(start_idx, track), (end_idx, effective_end_track)]`.
/// Two steps in the same column collide iff their intervals overlap.
pub(crate) fn step_vertical_interval(
    lanes: &[Lane],
    lane_id: &str,
    end_lane: Option<&str>,
    track: u16,
    end_track: Option<u16>,
) -> Option<((usize, u16), (usize, u16))> {
    let start = lanes.iter().position(|l| l.id == lane_id)?;
    let (end, end_t) = if let Some(eid) = end_lane {
        let e = lanes.iter().position(|l| l.id == eid)?;
        if e <= start {
            return None;
        }
        (e, end_track.unwrap_or(0))
    } else {
        let et = end_track.unwrap_or(track);
        if et < track {
            return None;
        }
        (start, et)
    };
    Some(((start, track), (end, end_t)))
}

/// True if placing a step spanning `(lane_id, track)..=(end_lane, end_track)` in `col` collides
/// with any step in `steps` (ignoring `ignore_id`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn span_conflicts(
    lanes: &[Lane],
    steps: &[Step],
    lane_id: &str,
    end_lane: Option<&str>,
    track: u16,
    end_track: Option<u16>,
    col: u16,
    ignore_id: Option<&str>,
) -> bool {
    let Some((lo, hi)) = step_vertical_interval(lanes, lane_id, end_lane, track, end_track) else {
        return true;
    };
    for other in steps {
        if other.col != col || ignore_id.is_some_and(|id| other.id == id) {
            continue;
        }
        if let Some((olo, ohi)) = step_vertical_interval(
            lanes,
            &other.lane,
            other.end_lane.as_deref(),
            other.track,
            other.end_track,
        ) && lo <= ohi
            && olo <= hi
        {
            return true;
        }
    }
    false
}

/// Compute the maximum occupied track index for each lane (default `0` for empty lanes).
pub(crate) fn lane_max_tracks<'a>(lanes: &'a [Lane], steps: &[Step]) -> HashMap<&'a str, u16> {
    let mut max_tracks: HashMap<&str, u16> = lanes.iter().map(|l| (l.id.as_str(), 0)).collect();
    for step in steps {
        if let Some(entry) = max_tracks.get_mut(step.lane.as_str()) {
            let top_max = if step.end_lane.is_none() {
                step.effective_end_track()
            } else {
                step.track
            };
            if top_max > *entry {
                *entry = top_max;
            }
        }
        if let Some(ref end_id) = step.end_lane
            && let Some(entry) = max_tracks.get_mut(end_id.as_str())
        {
            let end_t = step.effective_end_track();
            if end_t > *entry {
                *entry = end_t;
            }
        }
    }
    max_tracks
}

/// Ordered list of all `(lane_id, track)` rows present in `flow`, from top to bottom.
pub fn ordered_flow_rows(flow: &Flow) -> Vec<(String, u16)> {
    let max_tracks = lane_max_tracks(&flow.lanes, &flow.steps);
    let mut rows = Vec::new();
    for lane in &flow.lanes {
        let max_t = max_tracks.get(lane.id.as_str()).copied().unwrap_or(0);
        for t in 0..=max_t {
            rows.push((lane.id.clone(), t));
        }
    }
    rows
}

/// Normalize every step's `end_lane` and `end_track` after lane reorder or removal so
/// `ValidEndLane`, `ValidEndTrack`, and `NoCrossLaneColumnCollision` always hold.
pub(crate) fn normalize_spans_for_lanes(lanes: &[Lane], steps: &mut [Step]) {
    let lane_idx: HashMap<&str, usize> = lanes
        .iter()
        .enumerate()
        .map(|(i, l)| (l.id.as_str(), i))
        .collect();

    for step in steps.iter_mut() {
        if !step.kind.allows_document() {
            step.end_lane = None;
            step.end_track = None;
            continue;
        }
        if let Some(eid) = step.end_lane.as_deref() {
            let valid = matches!(
                (lane_idx.get(step.lane.as_str()), lane_idx.get(eid)),
                (Some(&s), Some(&e)) if e > s
            );
            if !valid {
                step.end_lane = None;
                step.end_track = None;
                continue;
            }
        }
        step.end_track =
            Step::normalize_end_track(step.end_lane.is_some(), step.track, step.end_track);
    }

    for i in 0..steps.len() {
        if !steps[i].is_multi_row() {
            continue;
        }
        let Some((lo, hi)) = step_vertical_interval(
            lanes,
            &steps[i].lane,
            steps[i].end_lane.as_deref(),
            steps[i].track,
            steps[i].end_track,
        ) else {
            steps[i].end_lane = None;
            steps[i].end_track = None;
            continue;
        };
        let col = steps[i].col;
        let collides = steps.iter().enumerate().any(|(j, other)| {
            j != i
                && other.col == col
                && step_vertical_interval(
                    lanes,
                    &other.lane,
                    other.end_lane.as_deref(),
                    other.track,
                    other.end_track,
                )
                .is_some_and(|(olo, ohi)| lo <= ohi && olo <= hi)
        });
        if collides {
            steps[i].end_lane = None;
            steps[i].end_track = None;
        }
    }
}

/// Set or clear (`None`) the bottom spanned swimlane of `step_id` (ending at row `0` of `end_lane`).
///
/// Passing `Some(step.lane)` collapses the step back to a single row (`end_lane = None, end_track = None`).
pub fn set_step_end_lane(flow: &Flow, step_id: &str, end_lane: Option<&str>) -> Flow {
    let Some(idx) = flow.steps.iter().position(|s| s.id == step_id) else {
        return flow.clone();
    };
    let step = &flow.steps[idx];
    let normalized_end = match end_lane {
        Some(eid) if eid == step.lane => None,
        other => other,
    };
    if normalized_end.is_some() && !step.kind.allows_document() {
        return flow.clone();
    }
    if step.end_lane.as_deref() == normalized_end && step.end_track.is_none() {
        return flow.clone();
    }
    if span_conflicts(
        &flow.lanes,
        &flow.steps,
        &step.lane,
        normalized_end,
        step.track,
        None,
        step.col,
        Some(step_id),
    ) {
        return flow.clone();
    }
    let mut out = flow.clone();
    out.steps[idx].end_lane = normalized_end.map(ToOwned::to_owned);
    out.steps[idx].end_track = None;
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Expand (`delta > 0`) or shrink (`delta < 0`) `step_id`'s bottom lane span by `delta` lanes.
pub fn expand_step_lane_span(flow: &Flow, step_id: &str, delta: isize) -> Flow {
    if delta == 0 {
        return flow.clone();
    }
    let Some(step) = flow.steps.iter().find(|s| s.id == step_id) else {
        return flow.clone();
    };
    let Some((start_idx, cur_end_idx)) = step.spanned_lane_range(&flow.lanes) else {
        return flow.clone();
    };
    let Some(next_end_idx) = cur_end_idx.checked_add_signed(delta) else {
        return flow.clone();
    };
    if next_end_idx < start_idx || next_end_idx >= flow.lanes.len() {
        return flow.clone();
    }
    let next_end = (next_end_idx > start_idx).then_some(flow.lanes[next_end_idx].id.as_str());
    set_step_end_lane(flow, step_id, next_end)
}

/// Set both the top (`start_lane`) and optional bottom (`end_lane`) spanned swimlanes of `step_id`
/// atomically (ending at row `0` of `end_lane` when cross-lane, or single-row when single-lane).
pub fn set_step_lane_span(
    flow: &Flow,
    step_id: &str,
    start_lane: &str,
    end_lane: Option<&str>,
) -> Flow {
    let Some(idx) = flow.steps.iter().position(|s| s.id == step_id) else {
        return flow.clone();
    };
    let step = &flow.steps[idx];
    let normalized_end = match end_lane {
        Some(eid) if eid == start_lane => None,
        other => other,
    };
    if normalized_end.is_some() && !step.kind.allows_document() {
        return flow.clone();
    }
    let next_track = if step.lane == start_lane {
        if span_conflicts(
            &flow.lanes,
            &flow.steps,
            start_lane,
            normalized_end,
            step.track,
            None,
            step.col,
            Some(step_id),
        ) {
            return flow.clone();
        }
        step.track
    } else {
        let max_tracks = lane_max_tracks(&flow.lanes, &flow.steps);
        let max_existing = max_tracks.get(start_lane).copied().unwrap_or(0);
        let mut chosen = None;
        for cand in 0..=max_existing {
            if !span_conflicts(
                &flow.lanes,
                &flow.steps,
                start_lane,
                normalized_end,
                cand,
                None,
                step.col,
                Some(step_id),
            ) {
                chosen = Some(cand);
                break;
            }
        }
        let Some(track) = chosen else {
            return flow.clone();
        };
        track
    };
    if step.lane == start_lane
        && step.end_lane.as_deref() == normalized_end
        && step.track == next_track
        && step.end_track.is_none()
    {
        return flow.clone();
    }
    let mut out = flow.clone();
    start_lane.clone_into(&mut out.steps[idx].lane);
    out.steps[idx].end_lane = normalized_end.map(ToOwned::to_owned);
    out.steps[idx].track = next_track;
    out.steps[idx].end_track = None;
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Set the exact top `(start_lane, start_track)` and bottom `(end_lane, end_track)` rows spanned
/// by `step_id` atomically.
///
/// Supports both same-lane multi-row spans (`start_lane == end_lane` with `end_track > start_track`)
/// and partial cross-lane spans (`start_lane < end_lane` ending at any valid `end_track`).
pub fn set_step_row_span(
    flow: &Flow,
    step_id: &str,
    start_lane: &str,
    start_track: u16,
    end_lane: &str,
    end_track: u16,
) -> Flow {
    let Some(idx) = flow.steps.iter().position(|s| s.id == step_id) else {
        return flow.clone();
    };
    let Some(start_idx) = flow.lanes.iter().position(|l| l.id == start_lane) else {
        return flow.clone();
    };
    let Some(end_idx) = flow.lanes.iter().position(|l| l.id == end_lane) else {
        return flow.clone();
    };
    if (start_idx, start_track) > (end_idx, end_track) {
        return flow.clone();
    }
    let max_tracks = lane_max_tracks(&flow.lanes, &flow.steps);
    let max_start = max_tracks.get(start_lane).copied().unwrap_or(0);
    let max_end = max_tracks.get(end_lane).copied().unwrap_or(0);
    if start_track > max_start || end_track > max_end {
        return flow.clone();
    }
    let step = &flow.steps[idx];
    let norm_end_lane = (end_lane != start_lane).then_some(end_lane);
    let norm_end_track =
        Step::normalize_end_track(norm_end_lane.is_some(), start_track, Some(end_track));
    if (norm_end_lane.is_some() || norm_end_track.is_some()) && !step.kind.allows_document() {
        return flow.clone();
    }
    if step.lane == start_lane
        && step.track == start_track
        && step.end_lane.as_deref() == norm_end_lane
        && step.end_track == norm_end_track
    {
        return flow.clone();
    }
    if span_conflicts(
        &flow.lanes,
        &flow.steps,
        start_lane,
        norm_end_lane,
        start_track,
        norm_end_track,
        step.col,
        Some(step_id),
    ) {
        return flow.clone();
    }
    let mut out = flow.clone();
    start_lane.clone_into(&mut out.steps[idx].lane);
    out.steps[idx].track = start_track;
    out.steps[idx].end_lane = norm_end_lane.map(ToOwned::to_owned);
    out.steps[idx].end_track = norm_end_track;
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Expand (`delta > 0`) or shrink (`delta < 0`) `step_id`'s bottom row span by `delta` grid rows,
/// stepping through individual tracks inside lanes as well as across lane boundaries.
pub fn expand_step_row_span(flow: &Flow, step_id: &str, delta: isize) -> Flow {
    if delta == 0 {
        return flow.clone();
    }
    let Some(step) = flow.steps.iter().find(|s| s.id == step_id) else {
        return flow.clone();
    };
    let rows = ordered_flow_rows(flow);
    let Some(start_pos) = rows
        .iter()
        .position(|(l, t)| l == &step.lane && *t == step.track)
    else {
        return flow.clone();
    };
    let end_lane = step.effective_end_lane();
    let end_track = step.effective_end_track();
    let Some(end_pos) = rows
        .iter()
        .position(|(l, t)| l == end_lane && *t == end_track)
    else {
        return flow.clone();
    };
    let Some(next_end_pos) = end_pos.checked_add_signed(delta) else {
        return flow.clone();
    };
    if next_end_pos < start_pos || next_end_pos >= rows.len() {
        return flow.clone();
    }
    let (next_lane, next_track) = &rows[next_end_pos];
    set_step_row_span(
        flow,
        step_id,
        &step.lane,
        step.track,
        next_lane,
        *next_track,
    )
}
