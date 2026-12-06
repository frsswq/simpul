//! Pure functional multi-lane (cross-lane) span edits and vertical interval occupancy checks.

use std::collections::HashMap;

use super::{compact_lane_tracks_with_spacing, reconcile_line_vias};
use crate::model::{Flow, Lane, Step};

/// Vertical `(lane_idx, track)` occupancy interval for a step in its column.
///
/// Single-lane steps occupy `[(lane_idx, track), (lane_idx, track)]`; multi-lane steps occupy
/// `[(start_idx, track), (end_idx, u16::MAX)]`. Two steps in the same column collide iff their
/// intervals overlap.
pub(crate) fn step_vertical_interval(
    lanes: &[Lane],
    lane_id: &str,
    end_lane: Option<&str>,
    track: u16,
) -> Option<((usize, u16), (usize, u16))> {
    let start = lanes.iter().position(|l| l.id == lane_id)?;
    let (end, end_track) = match end_lane {
        Some(eid) => {
            let e = lanes.iter().position(|l| l.id == eid)?;
            if e <= start {
                return None;
            }
            (e, u16::MAX)
        }
        None => (start, track),
    };
    Some(((start, track), (end, end_track)))
}

/// True if placing a step spanning `lane_id..=end_lane` at `(track, col)` collides with any step
/// in `steps` (ignoring steps whose ID is in `ignore_ids`).
pub(crate) fn span_conflicts(
    lanes: &[Lane],
    steps: &[Step],
    lane_id: &str,
    end_lane: Option<&str>,
    track: u16,
    col: u16,
    ignore_id: Option<&str>,
) -> bool {
    let Some((lo, hi)) = step_vertical_interval(lanes, lane_id, end_lane, track) else {
        return true;
    };
    for other in steps {
        if other.col != col || ignore_id.is_some_and(|id| other.id == id) {
            continue;
        }
        if let Some((olo, ohi)) =
            step_vertical_interval(lanes, &other.lane, other.end_lane.as_deref(), other.track)
            && lo <= ohi
            && olo <= hi
        {
            return true;
        }
    }
    false
}

/// Normalize every step's `end_lane` after lane reorder or removal so `ValidEndLane` and
/// `NoCrossLaneColumnCollision` always hold.
pub(crate) fn normalize_spans_for_lanes(lanes: &[Lane], steps: &mut [Step]) {
    let lane_idx: HashMap<&str, usize> = lanes
        .iter()
        .enumerate()
        .map(|(i, l)| (l.id.as_str(), i))
        .collect();

    // First clear any end_lane that is invalid, terminal, or no longer strictly below `lane`.
    for step in steps.iter_mut() {
        let valid = step.kind.allows_document()
            && step.end_lane.as_deref().is_some_and(|eid| {
                matches!(
                    (lane_idx.get(step.lane.as_str()), lane_idx.get(eid)),
                    (Some(&s), Some(&e)) if e > s
                )
            });
        if !valid {
            step.end_lane = None;
        }
    }

    // Then collapse any multi-lane span whose column interval now collides with another step.
    for i in 0..steps.len() {
        if steps[i].end_lane.is_none() {
            continue;
        }
        let Some((lo, hi)) = step_vertical_interval(
            lanes,
            &steps[i].lane,
            steps[i].end_lane.as_deref(),
            steps[i].track,
        ) else {
            steps[i].end_lane = None;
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
                )
                .is_some_and(|(olo, ohi)| lo <= ohi && olo <= hi)
        });
        if collides {
            steps[i].end_lane = None;
        }
    }
}

/// Set or clear (`None`) the bottom spanned swimlane of `step_id`.
///
/// Passing `Some(step.lane)` collapses the step back to a single lane (`None`).
/// Rejects (returns `flow.clone()`) when `step_id` is a terminal (`Start`/`End`), `end_lane`
/// is missing or above `step.lane`, or extending the span would collide with another step in
/// the same column.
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
    if step.end_lane.as_deref() == normalized_end {
        return flow.clone();
    }
    if span_conflicts(
        &flow.lanes,
        &flow.steps,
        &step.lane,
        normalized_end,
        step.track,
        step.col,
        Some(step_id),
    ) {
        return flow.clone();
    }
    let mut out = flow.clone();
    out.steps[idx].end_lane = normalized_end.map(ToOwned::to_owned);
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
/// atomically (used by top and bottom vertical span drag handles).
///
/// When `start_lane` changes, the step moves to `track = 0` in the new top lane and lane tracks
/// are compacted. Rejects atomically if the requested span is invalid or collides in `step.col`.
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
        step.track
    } else {
        0
    };
    if step.lane == start_lane
        && step.end_lane.as_deref() == normalized_end
        && step.track == next_track
    {
        return flow.clone();
    }
    if span_conflicts(
        &flow.lanes,
        &flow.steps,
        start_lane,
        normalized_end,
        next_track,
        step.col,
        Some(step_id),
    ) {
        return flow.clone();
    }
    let mut out = flow.clone();
    start_lane.clone_into(&mut out.steps[idx].lane);
    out.steps[idx].end_lane = normalized_end.map(ToOwned::to_owned);
    out.steps[idx].track = next_track;
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}
