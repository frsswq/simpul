//! Pure functional clipboard copy/paste and duplicate operations for strict-grid flows.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{
    compact_lane_tracks_with_spacing, new_id, prune_spacing_for_flow, reconcile_line_vias,
    span_conflicts,
};
use crate::model::{DocumentStyle, End, Flow, Line, Step};

/// Serializable selection snapshot holding copied steps and their internal connectors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowClipboard {
    pub steps: Vec<Step>,
    pub lines: Vec<Line>,
}

impl FlowClipboard {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    pub fn from_json(input: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(input)
    }
}

/// Extract selected steps and any connectors whose both endpoints are in `step_ids`.
pub fn extract_clipboard<S: std::hash::BuildHasher>(
    flow: &Flow,
    step_ids: &HashSet<String, S>,
) -> Option<FlowClipboard> {
    let steps: Vec<Step> = flow
        .steps
        .iter()
        .filter(|s| step_ids.contains(&s.id))
        .cloned()
        .collect();
    if steps.is_empty() {
        return None;
    }
    let copied_ids: HashSet<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    let lines: Vec<Line> = flow
        .lines
        .iter()
        .filter(|l| {
            copied_ids.contains(l.from.step.as_str()) && copied_ids.contains(l.to.step.as_str())
        })
        .cloned()
        .collect();
    Some(FlowClipboard { steps, lines })
}

/// Where pasted steps are placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PastePlacement<'a> {
    /// Same lanes and rows as the source, columns shifted right by the offset.
    Offset(u16),
    /// The top-left step of the copy lands on this grid cell. Other steps keep their lane
    /// order, row, and column distance from it.
    At { lane: &'a str, track: u16, col: u16 },
}

/// Paste `clipboard` into `flow`, shifting columns by `col_offset` and resolving any slot
/// collisions onto free tracks or columns while preserving all `Flow` invariants.
///
/// Returns `(next_flow, pasted_step_ids)`.
pub fn paste_clipboard(
    flow: &Flow,
    clipboard: &FlowClipboard,
    col_offset: u16,
) -> (Flow, Vec<String>) {
    paste_clipboard_at(flow, clipboard, PastePlacement::Offset(col_offset))
}

/// Paste `clipboard` into `flow` at `placement`, resolving slot collisions onto the nearest free
/// tracks or columns. Pasted numbered steps get the next free step numbers, so numbers never
/// repeat. Returns `(next_flow, pasted_step_ids)`.
pub fn paste_clipboard_at(
    flow: &Flow,
    clipboard: &FlowClipboard,
    placement: PastePlacement<'_>,
) -> (Flow, Vec<String>) {
    if clipboard.is_empty() || flow.lanes.is_empty() {
        return (flow.clone(), Vec::new());
    }
    let target =
        |src: &Step| -> (String, u16, u16) { placement_target(flow, clipboard, placement, src) };
    let at_mode = matches!(placement, PastePlacement::At { .. });
    let mut next_number = flow
        .steps
        .iter()
        .filter_map(|s| s.number.trim().parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        .saturating_add(1);

    let valid_lanes: HashSet<&str> = flow.lanes.iter().map(|l| l.id.as_str()).collect();
    let fallback_lane = flow.lanes[0].id.clone();

    let mut out = flow.clone();
    let mut used_ids: HashSet<String> = out
        .steps
        .iter()
        .map(|s| s.id.clone())
        .chain(out.lines.iter().map(|l| l.id.clone()))
        .collect();

    let mut id_map: HashMap<&str, String> = HashMap::with_capacity(clipboard.steps.len());
    let mut new_step_ids: Vec<String> = Vec::with_capacity(clipboard.steps.len());

    for src in &clipboard.steps {
        let (lane, desired_track, desired_col) = target(src);
        let lane = if valid_lanes.contains(lane.as_str()) {
            lane
        } else {
            fallback_lane.clone()
        };
        // Cross-lane spans keep their end lane only when pasted onto the source lanes.
        let desired_end_lane = if src.kind.allows_span() && !at_mode {
            src.end_lane
                .as_deref()
                .filter(|eid| {
                    valid_lanes.contains(eid)
                        && super::step_vertical_interval(&out.lanes, &lane, Some(eid), 0, None)
                            .is_some()
                })
                .map(ToOwned::to_owned)
        } else {
            None
        };
        let desired_end_track =
            if src.kind.allows_span() && (desired_end_lane.is_some() || src.end_lane.is_none()) {
                src.end_track
            } else {
                None
            };
        let same_lane_row_delta = if desired_end_lane.is_none() {
            desired_end_track.map_or(0, |et| et.saturating_sub(src.track))
        } else {
            0
        };
        let (placed_track, placed_col, candidate_end_lane, candidate_end_track) =
            if let Some((t, c, et)) = (desired_end_lane.is_some() || same_lane_row_delta > 0)
                .then(|| {
                    find_free_slot_for_span(
                        &out.lanes,
                        &out.steps,
                        &lane,
                        desired_end_lane.as_deref(),
                        desired_track,
                        if desired_end_lane.is_some() {
                            desired_end_track
                        } else {
                            None
                        },
                        same_lane_row_delta,
                        desired_col,
                    )
                })
                .flatten()
            {
                (t, c, desired_end_lane, et)
            } else if let Some((t, c, _)) = find_free_slot_for_span(
                &out.lanes,
                &out.steps,
                &lane,
                None,
                desired_track,
                None,
                0,
                desired_col,
            ) {
                (t, c, None, None)
            } else {
                continue;
            };

        let new_step_id = {
            let borrowed: Vec<&str> = used_ids.iter().map(String::as_str).collect();
            new_id("s", borrowed)
        };
        used_ids.insert(new_step_id.clone());

        let allows_doc = src.kind.allows_document();
        let document = if allows_doc {
            src.document.clone().filter(|d| !d.is_empty())
        } else {
            None
        };
        let document_style = if document.is_some() {
            src.document_style
        } else {
            DocumentStyle::Single
        };
        let number = if allows_doc && !src.number.trim().is_empty() {
            let n = next_number.to_string();
            next_number = next_number.saturating_add(1);
            n
        } else {
            String::new()
        };

        id_map.insert(src.id.as_str(), new_step_id.clone());
        new_step_ids.push(new_step_id.clone());
        out.steps.push(Step {
            id: new_step_id,
            number,
            kind: src.kind,
            text: src.text.clone(),
            lane,
            end_lane: candidate_end_lane,
            track: placed_track,
            end_track: candidate_end_track,
            col: placed_col,
            document,
            document_style,
            style: src.style.clone(),
        });
    }

    let mut existing_pairs: HashSet<(String, String)> = out
        .lines
        .iter()
        .map(|l| (l.from.step.clone(), l.to.step.clone()))
        .collect();

    for src_line in &clipboard.lines {
        let (Some(new_from), Some(new_to)) = (
            id_map.get(src_line.from.step.as_str()),
            id_map.get(src_line.to.step.as_str()),
        ) else {
            continue;
        };
        if new_from == new_to || !existing_pairs.insert((new_from.clone(), new_to.clone())) {
            continue;
        }
        let new_line_id = {
            let borrowed: Vec<&str> = used_ids.iter().map(String::as_str).collect();
            new_id("l", borrowed)
        };
        used_ids.insert(new_line_id.clone());
        out.lines.push(Line {
            id: new_line_id,
            from: End {
                step: new_from.clone(),
                side: src_line.from.side,
                anchor: src_line.from.anchor,
            },
            to: End {
                step: new_to.clone(),
                side: src_line.to.side,
                anchor: src_line.to.anchor,
            },
            label: src_line.label.clone().filter(|s| !s.is_empty()),
            label_offset: src_line.label_offset,
            via: Vec::new(),
            style: src_line.style.clone(),
        });
    }

    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    (out, new_step_ids)
}

/// Duplicate the selected steps and their internal connectors right next to the originals:
/// empty columns are inserted after the selection and the copy fills them in the same lanes and
/// rows. Copies of numbered steps get the next free numbers.
pub fn duplicate_steps<S: std::hash::BuildHasher>(
    flow: &Flow,
    step_ids: &HashSet<String, S>,
) -> (Flow, Vec<String>) {
    let Some(clip) = extract_clipboard(flow, step_ids) else {
        return (flow.clone(), Vec::new());
    };
    let (Some(min_col), Some(max_col)) = (
        clip.steps.iter().map(|s| s.col).min(),
        clip.steps.iter().map(|s| s.col).max(),
    ) else {
        return (flow.clone(), Vec::new());
    };
    let width = max_col - min_col + 1;
    let mut widened = flow.clone();
    for _ in 0..width {
        widened = super::insert_column(&widened, max_col.saturating_add(1));
    }
    let Some(clip) = extract_clipboard(&widened, step_ids) else {
        return (flow.clone(), Vec::new());
    };
    paste_clipboard(&widened, &clip, width)
}

/// Target `(lane, track, col)` of a copied step under `placement`.
fn placement_target(
    flow: &Flow,
    clipboard: &FlowClipboard,
    placement: PastePlacement<'_>,
    src: &Step,
) -> (String, u16, u16) {
    let (lane, track, col) = match placement {
        PastePlacement::Offset(offset) => {
            return (src.lane.clone(), src.track, src.col.saturating_add(offset));
        }
        PastePlacement::At { lane, track, col } => (lane, track, col),
    };
    // Clipboard lanes in target lane order (unknown lanes after known ones, in copy order).
    let lane_index = |id: &str| flow.lanes.iter().position(|l| l.id == id);
    let mut clip_lanes: Vec<&str> = Vec::new();
    for s in &clipboard.steps {
        if !clip_lanes.contains(&s.lane.as_str()) {
            clip_lanes.push(s.lane.as_str());
        }
    }
    clip_lanes.sort_by_key(|id| lane_index(id).unwrap_or(usize::MAX));
    let rank = clip_lanes
        .iter()
        .position(|id| *id == src.lane)
        .unwrap_or(0);
    let anchor_idx = lane_index(lane).unwrap_or(0);
    let last = flow.lanes.len().saturating_sub(1);
    let target_lane = flow.lanes[(anchor_idx + rank).min(last)].id.clone();
    let lane_min_track = clipboard
        .steps
        .iter()
        .filter(|s| s.lane == src.lane)
        .map(|s| s.track)
        .min()
        .unwrap_or(0);
    let base_track = if rank == 0 { track } else { 0 };
    let min_col = clipboard.steps.iter().map(|s| s.col).min().unwrap_or(0);
    (
        target_lane,
        base_track.saturating_add(src.track - lane_min_track),
        col.saturating_add(src.col - min_col),
    )
}

#[allow(clippy::too_many_arguments)]
fn find_free_slot_for_span(
    lanes: &[crate::model::Lane],
    steps: &[Step],
    lane: &str,
    end_lane: Option<&str>,
    preferred_track: u16,
    cross_lane_end_track: Option<u16>,
    same_lane_row_delta: u16,
    preferred_col: u16,
) -> Option<(u16, u16, Option<u16>)> {
    let resolve_et = |track: u16| -> Option<Option<u16>> {
        if end_lane.is_some() {
            Some(cross_lane_end_track)
        } else if same_lane_row_delta > 0 {
            Some(Some(track.checked_add(same_lane_row_delta)?))
        } else {
            Some(None)
        }
    };
    // Try preferred column with preferred track first, then nearby free tracks, then advancing col.
    let mut col = preferred_col;
    for _ in 0..64 {
        if let Some(et) = resolve_et(preferred_track)
            && !span_conflicts(lanes, steps, lane, end_lane, preferred_track, et, col, None)
        {
            return Some((preferred_track, col, et));
        }
        let mut track = 0u16;
        while track < 64 {
            if let Some(et) = resolve_et(track)
                && !span_conflicts(lanes, steps, lane, end_lane, track, et, col, None)
            {
                return Some((track, col, et));
            }
            track += 1;
        }
        col = col.checked_add(1)?;
    }
    None
}
