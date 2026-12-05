//! Swimlane container operations: lookup, auto-fit, resize, reorder, insert, rename, delete.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{LANE_BOTTOM_PADDING, new_id, remove_items};
use crate::edits::ports::reorient_unpinned_lines;
use crate::geometry::{frame_of, step_visual_bottom};
use crate::model::{Flow, Lane};
use crate::style::MIN_LANE_HEIGHT;
use crate::template::template_for;

/// Find the lane covering vertical page coordinate `y`, or the nearest lane.
pub fn lane_at(flow: &Flow, y: f64) -> Option<&Lane> {
    let frame = frame_of(flow);
    let found = frame
        .lanes
        .iter()
        .find(|lane| y >= lane.rect.y && y < lane.rect.bottom());
    let chosen = found.or_else(|| {
        let first_top = frame.lanes.first().map_or(0.0, |l| l.rect.y);
        if y < first_top {
            frame.lanes.first()
        } else {
            frame.lanes.last()
        }
    })?;
    flow.lanes.iter().find(|lane| lane.id == chosen.id)
}

/// Minimum safe height for `lane_id` so none of its owned steps extend past its bottom border.
pub fn min_lane_height(flow: &Flow, lane_id: &str) -> f64 {
    let frame = frame_of(flow);
    let Some(lane_box) = frame.lanes.iter().find(|l| l.id == lane_id) else {
        return MIN_LANE_HEIGHT;
    };
    let mut required = MIN_LANE_HEIGHT;
    for step in &flow.steps {
        if step.lane == lane_id {
            let bottom_rel = step_visual_bottom(step) - lane_box.rect.y + LANE_BOTTOM_PADDING;
            required = required.max(bottom_rel.ceil());
        }
    }
    required
}

/// If `step_id` (including any attached document callout) extends past the bottom of its lane,
/// grow that lane's height and shift lower lanes downward so everything stays inside its lane.
pub(super) fn ensure_lane_fits_step(flow: &Flow, step_id: &str) -> Flow {
    let Some(step) = flow.steps.iter().find(|s| s.id == step_id) else {
        return flow.clone();
    };
    let frame = frame_of(flow);
    let Some(lane_box) = frame.lanes.iter().find(|l| l.id == step.lane) else {
        return flow.clone();
    };
    let needed_bottom = step_visual_bottom(step) + LANE_BOTTOM_PADDING;
    if needed_bottom <= lane_box.rect.bottom() {
        return flow.clone();
    }
    let extra = (needed_bottom - lane_box.rect.bottom()).ceil();
    let mut next_lanes = flow.lanes.clone();
    for lane in &mut next_lanes {
        if lane.id == step.lane {
            lane.height += extra;
            break;
        }
    }
    set_lanes(flow, next_lanes)
}

/// Update lanes (order, names, heights), keeping steps aligned inside their lanes (Rule F2).
///
/// Rejects an empty lane list so `AtLeastOneLane` and `ValidStepLanes` always hold.
pub fn set_lanes(flow: &Flow, lanes: Vec<Lane>) -> Flow {
    if lanes.is_empty() {
        return flow.clone();
    }
    let spec = template_for(&flow.template).frame;
    let top_of = |list: &[Lane]| -> HashMap<String, f64> {
        let mut tops = HashMap::new();
        let mut y = spec.title_height + spec.gap;
        for lane in list {
            tops.insert(lane.id.clone(), y);
            y += lane.height;
        }
        tops
    };

    let before = top_of(&flow.lanes);
    let after = top_of(&lanes);
    let shift = |lane_id: &str| -> f64 {
        after.get(lane_id).copied().unwrap_or(0.0) - before.get(lane_id).copied().unwrap_or(0.0)
    };
    let fallback = lanes.first().map_or_default(|l| l.id.clone());
    let known: HashSet<&str> = lanes.iter().map(|l| l.id.as_str()).collect();

    let lane_of_step: HashMap<&str, &str> = flow
        .steps
        .iter()
        .map(|s| (s.id.as_str(), s.lane.as_str()))
        .collect();

    let mut moved_steps = HashSet::new();
    let steps = flow
        .steps
        .iter()
        .map(|step| {
            let mut next_step = step.clone();
            if known.contains(step.lane.as_str()) {
                let dy = shift(&step.lane);
                if dy.abs() > 0.5 {
                    next_step.y += dy;
                    moved_steps.insert(step.id.clone());
                }
            } else {
                next_step.lane.clone_from(&fallback);
                moved_steps.insert(step.id.clone());
            }
            next_step
        })
        .collect();

    let mut reordered_cross_lane_steps = HashSet::new();
    let lines = flow
        .lines
        .iter()
        .map(|line| {
            let mut next_line = line.clone();
            if let (Some(&from_lane), Some(&to_lane)) = (
                lane_of_step.get(line.from.step.as_str()),
                lane_of_step.get(line.to.step.as_str()),
            ) {
                let dy_from = shift(from_lane);
                let dy_to = shift(to_lane);
                if (dy_from - dy_to).abs() < 0.5 {
                    for point in &mut next_line.via {
                        point.y += dy_from;
                    }
                } else {
                    // Relative lane vertical positions changed across this connector: reset stale
                    // bends and allow dynamic port reorientation when unpinned.
                    next_line.via.clear();
                    next_line.pinned = false;
                    reordered_cross_lane_steps.insert(line.from.step.clone());
                    reordered_cross_lane_steps.insert(line.to.step.clone());
                }
            }
            next_line
        })
        .collect();

    let next_flow = Flow {
        id: flow.id.clone(),
        template: flow.template.clone(),
        fields: flow.fields.clone(),
        lanes,
        steps,
        lines,
    };

    if reordered_cross_lane_steps.is_empty() {
        next_flow
    } else {
        reorient_unpinned_lines(&next_flow, &reordered_cross_lane_steps)
    }
}

pub fn add_lane(flow: &Flow, name: &str) -> Flow {
    let (next, _) = insert_lane_at(flow, flow.lanes.len(), name);
    next
}

/// Insert a new swimlane at `index` (clamped to `0..=lanes.len()`), shifting lower lanes down.
pub fn insert_lane_at(flow: &Flow, index: usize, name: &str) -> (Flow, String) {
    let spec = template_for(&flow.template).frame;
    let id = new_id("lane-", flow.lanes.iter().map(|l| l.id.as_str()));
    let pos = index.min(flow.lanes.len());
    let mut lanes = flow.lanes.clone();
    lanes.insert(
        pos,
        Lane {
            id: id.clone(),
            name: name.to_owned(),
            height: spec.lane_height,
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

/// Resize a single swimlane's height (clamped to fit its existing shapes), pushing lower
/// lanes and their shapes cleanly without shrinking neighbor lanes.
pub fn resize_lane(flow: &Flow, id: &str, new_height: f64) -> Flow {
    if !flow.lanes.iter().any(|l| l.id == id) {
        return flow.clone();
    }
    let clamped = new_height.round().max(min_lane_height(flow, id));
    let lanes = flow
        .lanes
        .iter()
        .map(|lane| {
            let mut next = lane.clone();
            if next.id == id {
                next.height = clamped;
            }
            next
        })
        .collect();
    set_lanes(flow, lanes)
}

pub fn move_lane(flow: &Flow, index: usize, delta: isize) -> Flow {
    let Some(target) = index.checked_add_signed(delta) else {
        return flow.clone();
    };
    if index >= flow.lanes.len() || target >= flow.lanes.len() || index == target {
        return flow.clone();
    }
    let mut lanes = flow.lanes.clone();
    let lane = lanes.remove(index);
    lanes.insert(target, lane);
    set_lanes(flow, lanes)
}

/// Move lane `id` directly to `target_index` (Visio drag-to-reorder swimlane behavior).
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

/// Remove a lane along with its steps and connected lines (Rule F2).
pub fn remove_lane(flow: &Flow, id: &str) -> Flow {
    if flow.lanes.len() <= 1 {
        return flow.clone();
    }
    let gone: HashSet<String> = flow
        .steps
        .iter()
        .filter(|step| step.lane == id)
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

/// Create a new empty flow from a template (Rule F1).
pub fn new_flow(template_id: &str) -> Flow {
    let template = template_for(template_id);
    let mut fields = BTreeMap::new();
    for field in template.fields {
        fields.insert(field.key.to_owned(), String::new());
    }
    let lanes = template
        .default_lanes
        .iter()
        .enumerate()
        .map(|(index, &name)| Lane {
            id: format!("lane-{index}"),
            name: name.to_owned(),
            height: template.frame.lane_height,
        })
        .collect();
    Flow {
        id: "flow-new".to_owned(),
        template: template.id.to_owned(),
        fields,
        lanes,
        steps: Vec::new(),
        lines: Vec::new(),
    }
}
