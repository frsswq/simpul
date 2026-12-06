//! Pure functional clipboard copy/paste and duplicate operations for strict-grid flows.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{compact_lane_tracks_with_spacing, new_id, reconcile_line_vias, span_conflicts};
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

/// Paste `clipboard` into `flow`, shifting columns by `col_offset` and resolving any slot
/// collisions onto free tracks or columns while preserving all `Flow` invariants.
///
/// Returns `(next_flow, pasted_step_ids)`.
pub fn paste_clipboard(
    flow: &Flow,
    clipboard: &FlowClipboard,
    col_offset: u16,
) -> (Flow, Vec<String>) {
    if clipboard.is_empty() || flow.lanes.is_empty() {
        return (flow.clone(), Vec::new());
    }

    let valid_lanes: HashSet<&str> = flow.lanes.iter().map(|l| l.id.as_str()).collect();
    let fallback_lane = flow.lanes[0].id.clone();

    let mut out = flow.clone();
    let mut used_ids: HashSet<String> = out
        .steps
        .iter()
        .map(|s| s.id.clone())
        .chain(out.lines.iter().map(|l| l.id.clone()))
        .collect();
    let mut occupied: HashSet<(String, u16, u16)> = out
        .steps
        .iter()
        .map(|s| (s.lane.clone(), s.track, s.col))
        .collect();

    let mut id_map: HashMap<&str, String> = HashMap::with_capacity(clipboard.steps.len());
    let mut new_step_ids: Vec<String> = Vec::with_capacity(clipboard.steps.len());

    for src in &clipboard.steps {
        let lane = if valid_lanes.contains(src.lane.as_str()) {
            src.lane.clone()
        } else {
            fallback_lane.clone()
        };
        let desired_col = src.col.saturating_add(col_offset);
        let Some((placed_track, placed_col)) =
            find_free_slot(&occupied, &lane, src.track, desired_col)
        else {
            continue;
        };
        let candidate_end_lane = if src.kind.allows_document() {
            src.end_lane
                .as_deref()
                .filter(|eid| {
                    valid_lanes.contains(eid)
                        && !span_conflicts(
                            &out.lanes,
                            &out.steps,
                            &lane,
                            Some(eid),
                            placed_track,
                            placed_col,
                            None,
                        )
                })
                .map(ToOwned::to_owned)
        } else {
            None
        };
        if candidate_end_lane.is_none()
            && span_conflicts(
                &out.lanes,
                &out.steps,
                &lane,
                None,
                placed_track,
                placed_col,
                None,
            )
        {
            continue;
        }

        let new_step_id = {
            let borrowed: Vec<&str> = used_ids.iter().map(String::as_str).collect();
            new_id("s", borrowed)
        };
        used_ids.insert(new_step_id.clone());
        occupied.insert((lane.clone(), placed_track, placed_col));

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
        let number = if allows_doc {
            src.number.clone()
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
            },
            to: End {
                step: new_to.clone(),
                side: src_line.to.side,
            },
            label: src_line.label.clone().filter(|s| !s.is_empty()),
            via: Vec::new(),
            style: src_line.style.clone(),
        });
    }

    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    (out, new_step_ids)
}

/// Duplicate the selected steps and their internal connectors one column to the right
/// (or onto the nearest free slot if occupied).
pub fn duplicate_steps<S: std::hash::BuildHasher>(
    flow: &Flow,
    step_ids: &HashSet<String, S>,
) -> (Flow, Vec<String>) {
    let Some(clip) = extract_clipboard(flow, step_ids) else {
        return (flow.clone(), Vec::new());
    };
    paste_clipboard(flow, &clip, 1)
}

fn find_free_slot(
    occupied: &HashSet<(String, u16, u16)>,
    lane: &str,
    preferred_track: u16,
    preferred_col: u16,
) -> Option<(u16, u16)> {
    // Try preferred column with preferred track first, then nearby free tracks, then advancing col.
    let mut col = preferred_col;
    for _ in 0..64 {
        if !occupied.contains(&(lane.to_owned(), preferred_track, col)) {
            return Some((preferred_track, col));
        }
        let mut track = 0u16;
        while track < 64 {
            if !occupied.contains(&(lane.to_owned(), track, col)) {
                return Some((track, col));
            }
            track += 1;
        }
        col = col.checked_add(1)?;
    }
    None
}
