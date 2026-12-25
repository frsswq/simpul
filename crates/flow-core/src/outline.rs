//! Deterministic start-to-finish logical execution order projection for swimlane flowcharts.
//!
//! Used by the desktop outline sidebar (and any future textual exports) to present the active
//! sheet's steps from `Start` to `End`, preferring forward and primary (`Yes` / unlabeled) paths,
//! tagging cycle back-edges as loops instead of repeating steps, and grouping disconnected steps
//! in grid order at the bottom.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};

use crate::model::{Flow, Line, Step, StepKind};

/// One outgoing connection from a step in the logical outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineNext {
    pub line_id: String,
    pub to_step_id: String,
    pub label: Option<String>,
    /// True when this edge loops back to the step itself or an earlier step in a cycle.
    pub is_loop: bool,
}

/// One step entry in the start-to-finish outline projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineRow {
    pub step_id: String,
    /// Outgoing connections ordered deterministically (forward and `Yes`/unlabeled first).
    pub next: Vec<OutlineNext>,
}

/// Deterministic start-to-finish projection of a [`Flow`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FlowOutline {
    /// Steps reachable from `Start` (or root steps when no `Start` exists), in execution order
    /// with `End` steps kept at the end of the reachable flow.
    pub steps: Vec<OutlineRow>,
    /// Unreachable / disconnected steps in deterministic grid reading order `(col, lane, track)`.
    pub disconnected: Vec<OutlineRow>,
}

pub(crate) fn grid_reading_order(a: &Step, b: &Step, lane_rank: &HashMap<&str, usize>) -> Ordering {
    let la = lane_rank
        .get(a.lane.as_str())
        .copied()
        .unwrap_or(usize::MAX);
    let lb = lane_rank
        .get(b.lane.as_str())
        .copied()
        .unwrap_or(usize::MAX);
    a.col
        .cmp(&b.col)
        .then_with(|| la.cmp(&lb))
        .then_with(|| a.track.cmp(&b.track))
        .then_with(|| a.id.cmp(&b.id))
}

fn branch_label_tier(label: Option<&str>) -> u8 {
    let Some(raw) = label else {
        return 0;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return 0;
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "yes" | "y" | "true" | "ok" | "pass" | "approved" | "accept" | "accepted" => 0,
        "no" | "n" | "false" | "reject" | "rejected" | "fail" | "failed" | "cancel"
        | "cancelled" => 2,
        _ => 1,
    }
}

fn compare_outgoing(
    from: &Step,
    a: (&Line, &Step),
    b: (&Line, &Step),
    lane_rank: &HashMap<&str, usize>,
) -> Ordering {
    let (line_a, target_a) = a;
    let (line_b, target_b) = b;
    let back_a = target_a.col < from.col || target_a.id == from.id;
    let back_b = target_b.col < from.col || target_b.id == from.id;
    let tier_a = branch_label_tier(line_a.label.as_deref());
    let tier_b = branch_label_tier(line_b.label.as_deref());
    let lbl_a = line_a
        .label
        .as_deref()
        .map_or_else(String::new, |s| s.trim().to_ascii_lowercase());
    let lbl_b = line_b
        .label
        .as_deref()
        .map_or_else(String::new, |s| s.trim().to_ascii_lowercase());

    back_a
        .cmp(&back_b)
        .then_with(|| tier_a.cmp(&tier_b))
        .then_with(|| lbl_a.cmp(&lbl_b))
        .then_with(|| grid_reading_order(target_a, target_b, lane_rank))
        .then_with(|| line_a.id.cmp(&line_b.id))
}

fn can_reach(adj: &HashMap<&str, Vec<(&Line, &Step)>>, start: &str, goal: &str) -> bool {
    if start == goal {
        return true;
    }
    let mut visited: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    visited.insert(start);
    queue.push_back(start);

    while let Some(cur) = queue.pop_front() {
        if let Some(edges) = adj.get(cur) {
            for (_, target) in edges {
                let tid = target.id.as_str();
                if tid == goal {
                    return true;
                }
                if visited.insert(tid) {
                    queue.push_back(tid);
                }
            }
        }
    }
    false
}

/// Project `flow` into a deterministic start-to-finish logical execution outline.
pub fn project_flow_outline(flow: &Flow) -> FlowOutline {
    if flow.steps.is_empty() {
        return FlowOutline::default();
    }

    let by_id: HashMap<&str, &Step> = flow.steps.iter().map(|s| (s.id.as_str(), s)).collect();
    let lane_rank: HashMap<&str, usize> = flow
        .lanes
        .iter()
        .enumerate()
        .map(|(idx, lane)| (lane.id.as_str(), idx))
        .collect();

    let mut outgoing: HashMap<&str, Vec<(&Line, &Step)>> = HashMap::new();
    let mut has_non_self_incoming: HashSet<&str> = HashSet::new();

    for line in &flow.lines {
        let from_id = line.from.step.as_str();
        let to_id = line.to.step.as_str();
        if let (Some(&from_step), Some(&to_step)) = (by_id.get(from_id), by_id.get(to_id)) {
            outgoing
                .entry(from_step.id.as_str())
                .or_default()
                .push((line, to_step));
            if from_id != to_id {
                has_non_self_incoming.insert(to_id);
            }
        }
    }

    for (&from_id, edges) in &mut outgoing {
        if let Some(&from_step) = by_id.get(from_id) {
            edges.sort_by(|&a, &b| compare_outgoing(from_step, a, b, &lane_rank));
        }
    }

    let mut roots: Vec<&Step> = flow
        .steps
        .iter()
        .filter(|s| s.kind == StepKind::Start)
        .collect();
    if roots.is_empty() {
        roots = flow
            .steps
            .iter()
            .filter(|s| !has_non_self_incoming.contains(s.id.as_str()))
            .collect();
    }
    roots.sort_by(|a, b| grid_reading_order(a, b, &lane_rank));

    let mut visited: HashSet<&str> = HashSet::with_capacity(flow.steps.len());
    let mut body_ids: Vec<&str> = Vec::with_capacity(flow.steps.len());
    let mut end_ids: Vec<&str> = Vec::new();

    for root in roots {
        if visited.contains(root.id.as_str()) {
            continue;
        }
        let mut stack: Vec<&str> = vec![root.id.as_str()];
        while let Some(cur_id) = stack.pop() {
            if !visited.insert(cur_id) {
                continue;
            }
            if let Some(&step) = by_id.get(cur_id) {
                if step.kind == StepKind::End {
                    end_ids.push(cur_id);
                } else {
                    body_ids.push(cur_id);
                }
            }
            if let Some(edges) = outgoing.get(cur_id) {
                for (_, target) in edges.iter().rev() {
                    if !visited.contains(target.id.as_str()) {
                        stack.push(target.id.as_str());
                    }
                }
            }
        }
    }

    let mut reachable_ids: Vec<&str> = Vec::with_capacity(body_ids.len() + end_ids.len());
    reachable_ids.extend(body_ids);
    reachable_ids.extend(end_ids);

    let mut disconnected_steps: Vec<&Step> = flow
        .steps
        .iter()
        .filter(|s| !visited.contains(s.id.as_str()))
        .collect();
    disconnected_steps.sort_by(|a, b| grid_reading_order(a, b, &lane_rank));
    let disconnected_ids: Vec<&str> = disconnected_steps
        .into_iter()
        .map(|s| s.id.as_str())
        .collect();

    let mut rank: HashMap<&str, usize> = HashMap::with_capacity(flow.steps.len());
    for (idx, &id) in reachable_ids
        .iter()
        .chain(disconnected_ids.iter())
        .enumerate()
    {
        rank.insert(id, idx);
    }

    let build_row = |step_id: &str| -> OutlineRow {
        let cur_rank = rank.get(step_id).copied().unwrap_or(0);
        let next = outgoing.get(step_id).map_or_default(|edges| {
            edges
                .iter()
                .map(|(line, target)| {
                    let target_id = target.id.as_str();
                    let target_rank = rank.get(target_id).copied().unwrap_or(usize::MAX);
                    let is_loop = target_id == step_id
                        || (target_rank <= cur_rank && can_reach(&outgoing, target_id, step_id));
                    OutlineNext {
                        line_id: line.id.clone(),
                        to_step_id: target.id.clone(),
                        label: line.label.clone(),
                        is_loop,
                    }
                })
                .collect()
        });
        OutlineRow {
            step_id: step_id.to_owned(),
            next,
        }
    };

    FlowOutline {
        steps: reachable_ids.into_iter().map(build_row).collect(),
        disconnected: disconnected_ids.into_iter().map(build_row).collect(),
    }
}
