//! Lane-targeted step movement and logical/grid step swapping for the outline sidebar.

use super::{
    compact_lane_tracks_with_spacing, has_lane, prune_spacing_for_flow, reconcile_line_vias,
    span_conflicts,
};
use crate::model::{Flow, Step};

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

/// Swap two steps in logical flow order and grid column position while preserving each step's
/// own role (swimlane), text, kind, and attached document.
///
/// Rewires all incoming and outgoing connectors between `step_a` and `step_b` (so `A -> B`
/// flips to `B -> A`, `X -> A` becomes `X -> B`, and `B -> Y` becomes `A -> Y`), swaps their
/// columns (and tracks when in the same lane) without colliding with other steps, and swaps
/// their step numbers when both are numbered.
pub fn swap_steps(flow: &Flow, step_a: &str, step_b: &str) -> Flow {
    if step_a == step_b {
        return flow.clone();
    }
    let Some(idx_a) = flow.steps.iter().position(|s| s.id == step_a) else {
        return flow.clone();
    };
    let Some(idx_b) = flow.steps.iter().position(|s| s.id == step_b) else {
        return flow.clone();
    };

    let a = &flow.steps[idx_a];
    let b = &flow.steps[idx_b];
    let mut out = flow.clone();

    // 1. Swap grid positions while keeping each step in its own swimlane (Role).
    let same_lane_single = a.lane == b.lane && !a.is_multi_row() && !b.is_multi_row();
    if same_lane_single {
        out.steps[idx_a].col = b.col;
        out.steps[idx_a].track = b.track;
        out.steps[idx_b].col = a.col;
        out.steps[idx_b].track = a.track;
    } else if a.col != b.col {
        let col_for_a = b.col;
        let col_for_b = a.col;
        let others: Vec<Step> = flow
            .steps
            .iter()
            .filter(|s| s.id != step_a && s.id != step_b)
            .cloned()
            .collect();

        let place_at_col = |step: &Step,
                            target_col: u16,
                            occupied: &[Step]|
         -> Option<(u16, Option<String>, Option<u16>)> {
            if !span_conflicts(
                &flow.lanes,
                occupied,
                &step.lane,
                step.end_lane.as_deref(),
                step.track,
                step.end_track,
                target_col,
                None,
            ) {
                return Some((step.track, step.end_lane.clone(), step.end_track));
            }
            let mut track = 0u16;
            while span_conflicts(
                &flow.lanes,
                occupied,
                &step.lane,
                None,
                track,
                None,
                target_col,
                None,
            ) {
                track = track.checked_add(1)?;
            }
            Some((track, None, None))
        };

        if let Some((ta, ela, eta)) = place_at_col(a, col_for_a, &others) {
            let mut placed_a = a.clone();
            placed_a.col = col_for_a;
            placed_a.track = ta;
            placed_a.end_lane.clone_from(&ela);
            placed_a.end_track = eta;
            let mut occupied_for_b = others;
            occupied_for_b.push(placed_a);
            if let Some((tb, elb, etb)) = place_at_col(b, col_for_b, &occupied_for_b) {
                out.steps[idx_a].col = col_for_a;
                out.steps[idx_a].track = ta;
                out.steps[idx_a].end_lane = ela;
                out.steps[idx_a].end_track = eta;
                out.steps[idx_b].col = col_for_b;
                out.steps[idx_b].track = tb;
                out.steps[idx_b].end_lane = elb;
                out.steps[idx_b].end_track = etb;
            }
        }
    }

    // 2. Swap step numbers when both steps carry visible numbers.
    if a.kind.allows_document()
        && b.kind.allows_document()
        && !a.number.trim().is_empty()
        && !b.number.trim().is_empty()
    {
        let num_a = out.steps[idx_a].number.clone();
        let num_b = out.steps[idx_b].number.clone();
        out.steps[idx_a].number = num_b;
        out.steps[idx_b].number = num_a;
    }

    // 3. Rewire all connectors referencing step_a or step_b so graph order swaps cleanly.
    for line in &mut out.lines {
        let mut touched = false;
        if line.from.step == step_a {
            step_b.clone_into(&mut line.from.step);
            line.from.side = None;
            line.from.anchor = None;
            touched = true;
        } else if line.from.step == step_b {
            step_a.clone_into(&mut line.from.step);
            line.from.side = None;
            line.from.anchor = None;
            touched = true;
        }
        if line.to.step == step_a {
            step_b.clone_into(&mut line.to.step);
            line.to.side = None;
            line.to.anchor = None;
            touched = true;
        } else if line.to.step == step_b {
            step_a.clone_into(&mut line.to.step);
            line.to.side = None;
            line.to.anchor = None;
            touched = true;
        }
        if touched {
            line.via.clear();
            line.label_offset = None;
        }
    }

    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}
