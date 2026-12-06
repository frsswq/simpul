//! Swimlane container operations for the strict grid model: lookup, insert, rename,
//! reorder, remove, track compaction, and template initialization.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{
    lane_max_tracks, new_id, normalize_spans_for_lanes, reconcile_line_vias, remove_items,
};
use crate::model::{Flow, Lane, LayoutSpacing, Step, TextStyle};
use crate::template::SOP_TEMPLATE;

/// Compact empty tracks inside every swimlane and return the per-lane `old_track -> new_track` map.
fn compact_lane_tracks_inner(steps: &mut [Step]) -> HashMap<String, HashMap<u16, u16>> {
    let mut tracks_by_lane: HashMap<String, Vec<u16>> = HashMap::new();
    let mut mark = |lane: &str, track: u16| {
        let entry = tracks_by_lane.entry(lane.to_owned()).or_default();
        if !entry.contains(&track) {
            entry.push(track);
        }
    };
    for step in steps.iter() {
        if let Some(ref end_lane) = step.end_lane {
            mark(&step.lane, step.track);
            for t in 0..=step.effective_end_track() {
                mark(end_lane, t);
            }
        } else {
            for t in step.track..=step.effective_end_track() {
                mark(&step.lane, t);
            }
        }
    }
    let mut remaps: HashMap<String, HashMap<u16, u16>> = HashMap::new();
    for (lane, mut tracks) in tracks_by_lane {
        tracks.sort_unstable();
        let map: HashMap<u16, u16> = tracks
            .into_iter()
            .enumerate()
            .map(|(new_t, old_t)| (old_t, new_t as u16))
            .collect();
        remaps.insert(lane, map);
    }
    for step in steps.iter_mut() {
        if let Some(new_track) = remaps
            .get(&step.lane)
            .and_then(|map| map.get(&step.track))
            .copied()
        {
            step.track = new_track;
        }
        if let Some(old_end_t) = step.end_track {
            let end_lane = step.effective_end_lane();
            if let Some(new_end_t) = remaps
                .get(end_lane)
                .and_then(|map| map.get(&old_end_t))
                .copied()
            {
                step.end_track =
                    Step::normalize_end_track(step.end_lane.is_some(), step.track, Some(new_end_t));
            }
        }
    }
    remaps
}

/// Compact empty tracks inside every swimlane so track indices per lane form `0..k`
/// without gaps while preserving top-to-bottom order and slot uniqueness.
pub(crate) fn compact_lane_tracks(steps: &mut [Step]) {
    let _ = compact_lane_tracks_inner(steps);
}

/// Compact empty tracks inside every swimlane and remap per-row spacing overrides to match.
pub(crate) fn compact_lane_tracks_with_spacing(steps: &mut [Step], spacing: &mut LayoutSpacing) {
    let remaps = compact_lane_tracks_inner(steps);
    spacing.remap_row_gaps(&remaps);
}

/// Prune `spacing.row_gaps` so every entry references an existing lane in `lanes` and a track
/// index within `0..=max_track` for that lane (`0` for empty lanes).
pub(crate) fn prune_spacing_for_flow(lanes: &[Lane], steps: &[Step], spacing: &mut LayoutSpacing) {
    let valid_lanes: HashSet<&str> = lanes.iter().map(|l| l.id.as_str()).collect();
    let max_tracks = lane_max_tracks(lanes, steps);
    spacing.prune_row_gaps(&valid_lanes, &max_tracks);
}

/// Update lanes (order, names, additions, removals) while preserving `AtLeastOneLane`,
/// `UniqueLaneIds`, `ValidStepLanes`, and `UniqueOccupiedSlot`.
pub fn set_lanes(flow: &Flow, lanes: Vec<Lane>) -> Flow {
    if lanes.is_empty() {
        return flow.clone();
    }
    let mut known: HashSet<&str> = HashSet::with_capacity(lanes.len());
    for lane in &lanes {
        if !known.insert(lane.id.as_str()) {
            return flow.clone();
        }
    }
    let fallback = lanes.first().map_or_default(|l| l.id.clone());

    // Reserve every (lane, track, col) occupied by steps whose owning lane survives.
    let mut occupied: HashSet<(String, u16, u16)> = HashSet::with_capacity(flow.steps.len());
    for step in &flow.steps {
        if !known.contains(step.lane.as_str()) {
            continue;
        }
        if let Some(ref end_lane) = step.end_lane {
            occupied.insert((step.lane.clone(), step.track, step.col));
            if known.contains(end_lane.as_str()) {
                for t in 0..=step.effective_end_track() {
                    occupied.insert((end_lane.clone(), t, step.col));
                }
            }
        } else {
            for t in step.track..=step.effective_end_track() {
                occupied.insert((step.lane.clone(), t, step.col));
            }
        }
    }

    let mut steps: Vec<Step> = Vec::with_capacity(flow.steps.len());
    for step in &flow.steps {
        let mut next_step = step.clone();
        if let Some((start_idx, end_idx)) = step.spanned_lane_range(&flow.lanes)
            && end_idx > start_idx
        {
            // Keep the surviving sub-span of lanes from the original contiguous span.
            let surviving: Vec<&str> = flow.lanes[start_idx..=end_idx]
                .iter()
                .map(|l| l.id.as_str())
                .filter(|id| known.contains(id))
                .collect();
            if let (Some(&first), Some(&last)) = (surviving.first(), surviving.last()) {
                let end_kept = step.end_lane.as_deref() == Some(last);
                if first != next_step.lane {
                    first.clone_into(&mut next_step.lane);
                    let mut track = 0u16;
                    while occupied.contains(&(next_step.lane.clone(), track, next_step.col)) {
                        let Some(next_track) = track.checked_add(1) else {
                            return flow.clone();
                        };
                        track = next_track;
                    }
                    next_step.track = track;
                    occupied.insert((next_step.lane.clone(), track, next_step.col));
                }
                next_step.end_lane = (last != first).then(|| last.to_owned());
                next_step.end_track = if end_kept {
                    Step::normalize_end_track(
                        next_step.end_lane.is_some(),
                        next_step.track,
                        step.end_track,
                    )
                } else {
                    None
                };
                if next_step.end_lane.is_none() {
                    for t in next_step.track..=next_step.effective_end_track() {
                        occupied.insert((next_step.lane.clone(), t, next_step.col));
                    }
                } else if let Some(ref end_l) = next_step.end_lane {
                    for t in 0..=next_step.effective_end_track() {
                        occupied.insert((end_l.clone(), t, next_step.col));
                    }
                }
            } else {
                next_step.lane.clone_from(&fallback);
                next_step.end_lane = None;
                next_step.end_track = None;
                let mut track = next_step.track;
                while occupied.contains(&(fallback.clone(), track, next_step.col)) {
                    let Some(next_track) = track.checked_add(1) else {
                        return flow.clone();
                    };
                    track = next_track;
                }
                next_step.track = track;
                occupied.insert((fallback.clone(), track, next_step.col));
            }
        } else if !known.contains(step.lane.as_str()) {
            next_step.lane.clone_from(&fallback);
            next_step.end_lane = None;
            next_step.end_track = None;
            let mut track = next_step.track;
            while occupied.contains(&(fallback.clone(), track, next_step.col)) {
                let Some(next_track) = track.checked_add(1) else {
                    return flow.clone();
                };
                track = next_track;
            }
            next_step.track = track;
            occupied.insert((fallback.clone(), track, next_step.col));
        }
        steps.push(next_step);
    }

    let mut spacing = flow.spacing.clone();
    let kept_lane_ids: HashSet<&str> = lanes.iter().map(|l| l.id.as_str()).collect();
    spacing.prune_lanes(&kept_lane_ids);
    normalize_spans_for_lanes(&lanes, &mut steps);
    compact_lane_tracks_with_spacing(&mut steps, &mut spacing);
    prune_spacing_for_flow(&lanes, &steps, &mut spacing);

    let mut out = Flow {
        id: flow.id.clone(),
        template: flow.template.clone(),
        fields: flow.fields.clone(),
        logo: flow.logo.clone(),
        logo_scale_pct: flow.logo_scale_pct,
        title_style: flow.title_style.clone(),
        code_style: flow.code_style.clone(),
        page_breaks: flow.page_breaks.clone(),
        spacing,
        lanes,
        steps,
        lines: flow.lines.clone(),
    };
    reconcile_line_vias(flow, &mut out);
    out
}

pub fn add_lane(flow: &Flow, name: &str) -> Flow {
    let (next, _) = insert_lane_at(flow, flow.lanes.len(), name);
    next
}

/// Insert a new swimlane at `index` (clamped to `0..=lanes.len()`).
pub fn insert_lane_at(flow: &Flow, index: usize, name: &str) -> (Flow, String) {
    let id = new_id("lane-", flow.lanes.iter().map(|l| l.id.as_str()));
    let pos = index.min(flow.lanes.len());
    let mut lanes = flow.lanes.clone();
    lanes.insert(
        pos,
        Lane {
            id: id.clone(),
            name: name.to_owned(),
            style: TextStyle::default(),
        },
    );
    (set_lanes(flow, lanes), id)
}

pub fn rename_lane(flow: &Flow, id: &str, name: String) -> Flow {
    let lanes = flow
        .lanes
        .iter()
        .map(|lane| {
            let mut next = lane.clone();
            if next.id == id {
                next.name.clone_from(&name);
            }
            next
        })
        .collect();
    set_lanes(flow, lanes)
}

/// Move lane `id` directly to `target_index`.
pub fn reorder_lane(flow: &Flow, id: &str, target_index: usize) -> Flow {
    let Some(from_index) = flow.lanes.iter().position(|l| l.id == id) else {
        return flow.clone();
    };
    let clamped = target_index.min(flow.lanes.len().saturating_sub(1));
    if from_index == clamped {
        return flow.clone();
    }
    let mut lanes = flow.lanes.clone();
    let lane = lanes.remove(from_index);
    lanes.insert(clamped, lane);
    set_lanes(flow, lanes)
}

/// Remove a lane along with its single-lane steps and connected lines.
///
/// Multi-lane steps spanning the removed lane shrink cleanly to their remaining lanes.
pub fn remove_lane(flow: &Flow, id: &str) -> Flow {
    if flow.lanes.len() <= 1 {
        return flow.clone();
    }
    let gone: HashSet<String> = flow
        .steps
        .iter()
        .filter(|step| step.lane == id && step.end_lane.is_none())
        .map(|step| step.id.clone())
        .collect();
    let pruned = remove_items(flow, &gone);
    let kept_lanes = flow
        .lanes
        .iter()
        .filter(|lane| lane.id != id)
        .cloned()
        .collect();
    set_lanes(&pruned, kept_lanes)
}

/// Create a new empty grid flow from the SOP template.
pub fn new_flow(_template_id: &str) -> Flow {
    let template = &SOP_TEMPLATE;
    let mut fields = BTreeMap::new();
    fields.insert(template.title_field.to_owned(), String::new());
    fields.insert(template.code_field.to_owned(), String::new());
    let lanes = template
        .default_lanes
        .iter()
        .enumerate()
        .map(|(index, &name)| Lane {
            id: format!("lane-{index}"),
            name: name.to_owned(),
            style: TextStyle::default(),
        })
        .collect();
    Flow {
        id: "flow-new".to_owned(),
        template: template.id.to_owned(),
        fields,
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing::default(),
        lanes,
        steps: Vec::new(),
        lines: Vec::new(),
    }
}
