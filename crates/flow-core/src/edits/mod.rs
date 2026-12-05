//! Pure functional strict-grid flowchart edits returning new `Flow` values for undo/redo.

mod lanes;
mod ports;

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

pub use self::lanes::{
    add_lane, compact_lane_tracks, insert_lane_at, lane_at, move_lane, new_flow, remove_lane,
    rename_lane, reorder_lane, set_lanes,
};
pub use self::ports::{
    best_sides_between, has_side_override, reset_line_sides, resolve_all_line_sides, set_line_sides,
};
use crate::model::{DocumentStyle, End, Flow, GridSlot, Line, Side, Step, StepKind};

pub(super) fn new_id<'a>(prefix: &str, taken: impl IntoIterator<Item = &'a str>) -> String {
    let used: HashSet<&str> = taken.into_iter().collect();
    let mut index = 1usize;
    loop {
        let candidate = format!("{prefix}{index}");
        if !used.contains(candidate.as_str()) {
            return candidate;
        }
        index += 1;
    }
}

/// Next step identifier that will be assigned to a newly added step.
pub fn next_step_id(flow: &Flow) -> String {
    new_id("s", flow.steps.iter().map(|step| step.id.as_str()))
}

/// Highest existing step number + 1 across all numbered steps.
fn next_allocated_number(flow: &Flow) -> String {
    let max_num = flow
        .steps
        .iter()
        .filter_map(|step| parse_leading_int(&step.number))
        .max()
        .unwrap_or(0);
    (max_num + 1).to_string()
}

/// Highest existing step number + 1 for new Process and Decision steps; Subprocess starts unnumbered.
fn next_number(flow: &Flow, kind: StepKind) -> String {
    if !matches!(kind, StepKind::Process | StepKind::Decision) {
        return String::new();
    }
    next_allocated_number(flow)
}

fn parse_leading_int(s: &str) -> Option<i64> {
    let trimmed = s.trim_start();
    let mut end = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        if (idx == 0 && (ch == '+' || ch == '-')) || ch.is_ascii_digit() {
            end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    trimmed[..end].parse::<i64>().ok()
}

fn has_lane(flow: &Flow, lane_id: &str) -> bool {
    flow.lanes.iter().any(|l| l.id == lane_id)
}

fn has_step(flow: &Flow, step_id: &str) -> bool {
    flow.steps.iter().any(|step| step.id == step_id)
}

/// Find the step currently occupying `slot`, if any.
pub fn step_at_slot<'a>(flow: &'a Flow, slot: &GridSlot) -> Option<&'a Step> {
    flow.steps
        .iter()
        .find(|s| s.lane == slot.lane && s.track == slot.track && s.col == slot.col)
}

fn is_slot_occupied(flow: &Flow, lane: &str, track: u16, col: u16) -> bool {
    flow.steps
        .iter()
        .any(|s| s.lane == lane && s.track == track && s.col == col)
}

fn first_free_track(flow: &Flow, lane: &str, col: u16) -> u16 {
    let mut track = 0u16;
    while is_slot_occupied(flow, lane, track, col) {
        track = track.saturating_add(1);
    }
    track
}

fn grid_reading_order(a: &Step, b: &Step, lane_rank: &HashMap<&str, usize>) -> std::cmp::Ordering {
    let la = lane_rank.get(a.lane.as_str()).copied().unwrap_or(0);
    let lb = lane_rank.get(b.lane.as_str()).copied().unwrap_or(0);
    a.col
        .cmp(&b.col)
        .then_with(|| la.cmp(&lb))
        .then_with(|| a.track.cmp(&b.track))
        .then_with(|| a.id.cmp(&b.id))
}

/// Number Process and Decision steps `1, 2, 3, ...` in BFS flow order from Start/root steps,
/// breaking ties deterministically by grid reading order `(col, lane, track)`.
pub fn renumber(flow: &Flow) -> Flow {
    let by_id: HashMap<&str, &Step> = flow.steps.iter().map(|s| (s.id.as_str(), s)).collect();
    let lane_rank: HashMap<&str, usize> = flow
        .lanes
        .iter()
        .enumerate()
        .map(|(idx, lane)| (lane.id.as_str(), idx))
        .collect();

    let mut sorted_lines: Vec<&Line> = flow.lines.iter().collect();
    sorted_lines.sort_by(|a, b| {
        match (by_id.get(a.to.step.as_str()), by_id.get(b.to.step.as_str())) {
            (Some(p), Some(q)) => grid_reading_order(p, q, &lane_rank),
            _ => std::cmp::Ordering::Equal,
        }
    });

    let mut next: HashMap<&str, Vec<&Step>> = HashMap::new();
    for line in sorted_lines {
        if let Some(&target) = by_id.get(line.to.step.as_str()) {
            next.entry(line.from.step.as_str())
                .or_default()
                .push(target);
        }
    }

    let has_incoming: HashSet<&str> = flow.lines.iter().map(|l| l.to.step.as_str()).collect();
    let mut roots: Vec<&Step> = flow
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::Start || !has_incoming.contains(step.id.as_str()))
        .collect();
    roots.sort_by(|a, b| grid_reading_order(a, b, &lane_rank));

    let mut order: Vec<&Step> = Vec::with_capacity(flow.steps.len());
    let mut seen: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&Step> = roots.into_iter().collect();

    while let Some(step) = queue.pop_front() {
        if !seen.insert(step.id.as_str()) {
            continue;
        }
        order.push(step);
        if let Some(children) = next.get(step.id.as_str()) {
            queue.extend(children.iter().copied());
        }
    }

    let mut unreached: Vec<&Step> = flow
        .steps
        .iter()
        .filter(|step| !seen.contains(step.id.as_str()))
        .collect();
    unreached.sort_by(|a, b| grid_reading_order(a, b, &lane_rank));
    order.extend(unreached);

    let mut numbers: HashMap<&str, String> = HashMap::new();
    let mut counter = 0usize;
    for step in order {
        let should_number = matches!(step.kind, StepKind::Process | StepKind::Decision)
            || (step.kind.allows_document() && !step.number.trim().is_empty());
        if should_number {
            counter += 1;
            numbers.insert(step.id.as_str(), counter.to_string());
        }
    }

    let mut out = flow.clone();
    for step in &mut out.steps {
        step.number = numbers.get(step.id.as_str()).cloned().unwrap_or_default();
    }
    out
}

/// Place a new step directly into an unoccupied `slot`.
///
/// Returns `(flow.clone(), None)` if the lane does not exist or `slot` is already occupied.
pub fn place_step(flow: &Flow, kind: StepKind, slot: GridSlot) -> (Flow, Option<String>) {
    if !has_lane(flow, &slot.lane) || is_slot_occupied(flow, &slot.lane, slot.track, slot.col) {
        return (flow.clone(), None);
    }
    let id = next_step_id(flow);
    let step = Step {
        id: id.clone(),
        number: next_number(flow, kind),
        kind,
        text: kind.default_text().to_owned(),
        lane: slot.lane,
        track: slot.track,
        col: slot.col,
        document: None,
        document_style: DocumentStyle::Single,
    };
    let mut out = flow.clone();
    out.steps.push(step);
    compact_lane_tracks(&mut out.steps);
    (out, Some(id))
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
    out
}

/// Insert an empty column at `at_col`, shifting every step at `col >= at_col` right by 1.
pub fn insert_column(flow: &Flow, at_col: u16) -> Flow {
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.col >= at_col {
            step.col = step.col.saturating_add(1);
        }
    }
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
    let mut out = remove_items(flow, &gone);
    for step in &mut out.steps {
        if step.col > col {
            step.col -= 1;
        }
    }
    compact_lane_tracks(&mut out.steps);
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
    compact_lane_tracks(&mut out.steps);
    out
}

pub fn update_step_text(flow: &Flow, id: &str, text: String) -> Flow {
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            step.text = text;
            break;
        }
    }
    out
}

pub fn update_step_number(flow: &Flow, id: &str, number: String) -> Flow {
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            if step.kind.allows_document() {
                step.number = number;
            } else {
                step.number.clear();
            }
            break;
        }
    }
    out
}

/// Toggle the number badge on or off for a Process, Decision, or Subprocess shape.
pub fn toggle_step_number(flow: &Flow, id: &str) -> Flow {
    let next = next_allocated_number(flow);
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            if !step.kind.allows_document() {
                step.number.clear();
            } else if step.number.trim().is_empty() {
                step.number = next;
            } else {
                step.number.clear();
            }
            break;
        }
    }
    out
}

pub fn update_step_kind(flow: &Flow, id: &str, kind: StepKind) -> Flow {
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            step.kind = kind;
            if !kind.allows_document() {
                step.document = None;
                step.document_style = DocumentStyle::Single;
                step.number.clear();
            }
            break;
        }
    }
    out
}

pub fn set_document(flow: &Flow, id: &str, document: Option<String>) -> Flow {
    let clean = document.filter(|s| !s.is_empty());
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            if step.kind.allows_document() {
                step.document = clean;
                if step.document.is_none() {
                    step.document_style = DocumentStyle::Single;
                }
            } else {
                step.document = None;
                step.document_style = DocumentStyle::Single;
            }
            break;
        }
    }
    out
}

pub fn set_document_style(flow: &Flow, id: &str, style: DocumentStyle) -> Flow {
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            if step.kind.allows_document() && step.document.is_some() {
                step.document_style = style;
            } else {
                step.document_style = DocumentStyle::Single;
            }
            break;
        }
    }
    out
}

/// Add a line between two distinct existing steps if one does not already exist between them.
pub fn add_line(flow: &Flow, from: End, to: End) -> (Flow, Option<String>) {
    if from.step == to.step || !has_step(flow, &from.step) || !has_step(flow, &to.step) {
        return (flow.clone(), None);
    }
    let exists = flow
        .lines
        .iter()
        .any(|line| line.from.step == from.step && line.to.step == to.step);
    if exists {
        return (flow.clone(), None);
    }
    let id = new_id("l", flow.lines.iter().map(|line| line.id.as_str()));
    let line = Line {
        id: id.clone(),
        from,
        to,
        label: None,
    };
    let mut out = flow.clone();
    out.lines.push(line);
    (out, Some(id))
}

/// Reconnect a line to new ends.
///
/// Rejects unknown endpoints, self-loops, and duplicate directed lines between the same pair.
pub fn reconnect_line(flow: &Flow, id: &str, from: End, to: End) -> Flow {
    if from.step == to.step || !has_step(flow, &from.step) || !has_step(flow, &to.step) {
        return flow.clone();
    }
    let duplicate = flow
        .lines
        .iter()
        .any(|line| line.id != id && line.from.step == from.step && line.to.step == to.step);
    if duplicate {
        return flow.clone();
    }
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == id {
            line.from = from;
            line.to = to;
            break;
        }
    }
    out
}

pub fn set_label(flow: &Flow, id: &str, label: Option<String>) -> Flow {
    let clean = label.filter(|s| !s.is_empty());
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == id {
            line.label = clean;
            break;
        }
    }
    out
}

/// Remove steps and lines by id. Lines attached to removed steps are also removed,
/// and empty lane tracks are compacted automatically.
pub fn remove_items<S: std::hash::BuildHasher>(flow: &Flow, ids: &HashSet<String, S>) -> Flow {
    let mut out = flow.clone();
    out.steps.retain(|step| !ids.contains(&step.id));
    let kept: HashSet<&str> = out.steps.iter().map(|step| step.id.as_str()).collect();
    out.lines.retain(|line| {
        !ids.contains(&line.id)
            && kept.contains(line.from.step.as_str())
            && kept.contains(line.to.step.as_str())
    });
    compact_lane_tracks(&mut out.steps);
    out
}

pub fn set_field(flow: &Flow, key: &str, value: String) -> Flow {
    let mut out = flow.clone();
    out.fields.insert(key.to_owned(), value);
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
            let target_col = from.col.saturating_add(1);
            let shifted = if is_slot_occupied(flow, &from.lane, from.track, target_col) {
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
                let shifted = insert_column(flow, 0);
                (shifted, GridSlot::new(from.lane.clone(), from.track, 0))
            } else {
                let target_col = from.col - 1;
                if is_slot_occupied(flow, &from.lane, from.track, target_col) {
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
                let track = first_free_track(flow, &next_lane.id, from.col);
                (
                    flow.clone(),
                    GridSlot::new(next_lane.id.clone(), track, from.col),
                )
            } else {
                let track = first_free_track(flow, &from.lane, from.col);
                (
                    flow.clone(),
                    GridSlot::new(from.lane.clone(), track, from.col),
                )
            }
        }
        Side::Top => {
            if let Some(prev_lane) = lane_idx.checked_sub(1).and_then(|i| flow.lanes.get(i)) {
                let track = first_free_track(flow, &prev_lane.id, from.col);
                (
                    flow.clone(),
                    GridSlot::new(prev_lane.id.clone(), track, from.col),
                )
            } else {
                // Already in lane 0: open track 0 by shifting lane 0 steps down one track.
                let mut shifted = flow.clone();
                for step in &mut shifted.steps {
                    if step.lane == from.lane {
                        step.track = step.track.saturating_add(1);
                    }
                }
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
