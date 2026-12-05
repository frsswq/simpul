//! Pure functional flowchart edits returning new `Flow` values for undo/redo.

mod lanes;
mod ports;

use std::collections::{HashMap, HashSet, VecDeque};

pub use self::lanes::{
    add_lane, insert_lane_at, lane_at, min_lane_height, move_lane, new_flow, remove_lane,
    rename_lane, reorder_lane, resize_lane, set_lanes,
};
pub use self::ports::{best_sides_between, reorient_unpinned_lines};
use crate::edits::lanes::ensure_lane_fits_step;
use crate::geometry::frame_of;
use crate::model::{End, Flow, Line, Point, Rect, Side, Step, StepKind};
use crate::style::{MIN_STEP_HEIGHT, MIN_STEP_WIDTH};
use crate::template::template_for;

/// Space between a step and a quick-added neighbor step (Rule D5).
const QUICK_GAP: f64 = 60.0;

/// Minimum inset from the lane header and title bar into the swimlane body.
const BODY_PADDING_X: f64 = 12.0;
const BODY_PADDING_Y: f64 = 8.0;
/// Minimum clearance kept below a step before growing its lane height.
pub(crate) const LANE_BOTTOM_PADDING: f64 = 16.0;

fn min_step_x(flow: &Flow) -> f64 {
    template_for(&flow.template).frame.lane_header_width + BODY_PADDING_X
}

fn min_step_y(flow: &Flow) -> f64 {
    let spec = template_for(&flow.template).frame;
    spec.title_height + spec.gap + BODY_PADDING_Y
}

fn clamp_step_origin(flow: &Flow, position: Point) -> Point {
    Point::new(
        position.x.max(min_step_x(flow)).round(),
        position.y.max(min_step_y(flow)).round(),
    )
}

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

/// Highest existing step number + 1 for new Process and Decision steps; Subprocess starts unnumbered (toggleable).
fn next_number(flow: &Flow, kind: StepKind) -> String {
    if !matches!(kind, StepKind::Process | StepKind::Decision) {
        return String::new();
    }
    next_allocated_number(flow)
}

/// Mimics JavaScript `Number.parseInt(s, 10)` so numbers like "9a" parse as 9.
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

fn left_to_right(a: &Step, b: &Step) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y))
}

/// Number process steps 1, 2, 3, ... in BFS flow order from start/root steps (Rule B4).
pub fn renumber(flow: &Flow) -> Flow {
    let by_id: HashMap<&str, &Step> = flow.steps.iter().map(|s| (s.id.as_str(), s)).collect();

    let mut sorted_lines: Vec<&Line> = flow.lines.iter().collect();
    sorted_lines.sort_by(|a, b| {
        match (by_id.get(a.to.step.as_str()), by_id.get(b.to.step.as_str())) {
            (Some(p), Some(q)) => left_to_right(p, q),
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
    roots.sort_by(|a, b| left_to_right(a, b));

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
    unreached.sort_by(|a, b| left_to_right(a, b));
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

/// Resize a step (clamping to min 40x24 px and inside the lane body) and pin it (Rule B6).
pub fn resize_step(flow: &Flow, id: &str, rect: Rect) -> Flow {
    let origin = clamp_step_origin(flow, Point::new(rect.x, rect.y));
    let width = rect.width.max(MIN_STEP_WIDTH).round();
    let height = rect.height.max(MIN_STEP_HEIGHT).round();
    let target_lane = lane_at(flow, origin.y + height / 2.0).map(|l| l.id.clone());

    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            step.x = origin.x;
            step.y = origin.y;
            step.width = width;
            step.height = height;
            if let Some(ref lane_id) = target_lane {
                step.lane.clone_from(lane_id);
            }
            step.pinned = true;
        }
    }
    let fitted = ensure_lane_fits_step(&out, id);
    let moved = HashSet::from([id.to_owned()]);
    reorient_unpinned_lines(&fitted, &moved)
}

/// Move a step to a new top-left position clamped inside the lane body, reassign its lane,
/// grow the lane if near the bottom edge, dynamically reorient unpinned connectors, and pin it.
pub fn move_step(flow: &Flow, id: &str, position: Point) -> Flow {
    let positions = HashMap::from([(id.to_owned(), position)]);
    move_steps(flow, &positions)
}

/// Move a batch of steps in one atomic edit, updating lane memberships, auto-growing lanes,
/// and reorienting unpinned connectors attached to any moved step.
pub fn move_steps<S: std::hash::BuildHasher>(
    flow: &Flow,
    positions: &HashMap<String, Point, S>,
) -> Flow {
    if positions.is_empty() {
        return flow.clone();
    }
    let mut out = flow.clone();
    let mut moved_ids = HashSet::new();
    for step in &mut out.steps {
        let Some(&position) = positions.get(&step.id) else {
            continue;
        };
        let clamped = clamp_step_origin(flow, position);
        let target_lane = lane_at(flow, clamped.y + step.height / 2.0).map(|l| l.id.clone());
        step.x = clamped.x;
        step.y = clamped.y;
        if let Some(lane_id) = target_lane {
            step.lane = lane_id;
        }
        step.pinned = true;
        moved_ids.insert(step.id.clone());
    }
    for id in &moved_ids {
        out = ensure_lane_fits_step(&out, id);
    }
    reorient_unpinned_lines(&out, &moved_ids)
}

/// Add a new step centered at `center` (clamped inside the lane body). Returns the updated flow and new step id.
pub fn add_step(flow: &Flow, kind: StepKind, center: Point) -> (Flow, String) {
    let (width, height) = kind.default_size();
    let origin = clamp_step_origin(
        flow,
        Point::new(center.x - width / 2.0, center.y - height / 2.0),
    );
    let lane_id = lane_at(flow, origin.y + height / 2.0)
        .map(|l| l.id.clone())
        .or_else(|| flow.lanes.first().map(|l| l.id.clone()))
        .unwrap_or_default();
    let id = next_step_id(flow);
    let step = Step {
        id: id.clone(),
        number: next_number(flow, kind),
        kind,
        text: kind.default_text().to_owned(),
        lane: lane_id,
        x: origin.x,
        y: origin.y,
        width,
        height,
        document: None,
        pinned: true,
    };
    let mut out = flow.clone();
    out.steps.push(step);
    let grown = ensure_lane_fits_step(&out, &id);
    (grown, id)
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
            step.number = number;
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
            step.document = if step.kind.allows_document() {
                clean
            } else {
                None
            };
            break;
        }
    }
    ensure_lane_fits_step(&out, id)
}

fn has_step(flow: &Flow, step_id: &str) -> bool {
    flow.steps.iter().any(|step| step.id == step_id)
}

/// Add a line between two distinct existing steps if one does not already exist between them (Rule D3).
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
        via: Vec::new(),
        pinned: false,
    };
    let mut out = flow.clone();
    out.lines.push(line);
    (out, Some(id))
}

/// Reconnect a line to new ends, clearing any manual bends.
///
/// Rejects unknown endpoints, self-loops, and duplicate directed lines between the same pair of steps.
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
            line.via.clear();
            line.pinned = false;
            break;
        }
    }
    out
}

/// Store user-adjusted bend points on a line and pin it (Rule C6).
///
/// An empty bend slice unpins the line so `pinned <=> !via.is_empty()` always holds.
pub fn set_bends(flow: &Flow, id: &str, via: &[Point]) -> Flow {
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.id == id {
            line.via = via
                .iter()
                .map(|p| Point::new(p.x.round(), p.y.round()))
                .collect();
            line.pinned = !line.via.is_empty();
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

/// Unpin a step or line; unpinning a line also resets its manual bends and reorients its sides.
pub fn unpin(flow: &Flow, id: &str) -> Flow {
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            step.pinned = false;
        }
    }
    let mut reset_steps = HashSet::new();
    for line in &mut out.lines {
        if line.id == id {
            line.via.clear();
            line.pinned = false;
            reset_steps.insert(line.from.step.clone());
        }
    }
    if reset_steps.is_empty() {
        out
    } else {
        reorient_unpinned_lines(&out, &reset_steps)
    }
}

/// Remove steps and lines by id. Lines attached to removed steps are also removed.
pub fn remove_items<S: std::hash::BuildHasher>(flow: &Flow, ids: &HashSet<String, S>) -> Flow {
    let mut out = flow.clone();
    out.steps.retain(|step| !ids.contains(&step.id));
    let kept: HashSet<&str> = out.steps.iter().map(|step| step.id.as_str()).collect();
    out.lines.retain(|line| {
        !ids.contains(&line.id)
            && kept.contains(line.from.step.as_str())
            && kept.contains(line.to.step.as_str())
    });
    out
}

pub fn set_field(flow: &Flow, key: &str, value: String) -> Flow {
    let mut out = flow.clone();
    out.fields.insert(key.to_owned(), value);
    out
}

/// Next step identifier that will be assigned to a newly added step.
pub fn next_step_id(flow: &Flow) -> String {
    new_id("s", flow.steps.iter().map(|step| step.id.as_str()))
}

/// Find the nearest step in `side` direction from `from_id` within its band up to 600 px (Rule D3).
pub fn step_toward<'a>(flow: &'a Flow, from_id: &str, side: Side) -> Option<&'a Step> {
    let from = flow.steps.iter().find(|step| step.id == from_id)?;
    let a = from.center();
    let mut best: Option<(&Step, f64)> = None;

    for step in &flow.steps {
        if step.id == from.id {
            continue;
        }
        let b = step.center();
        let ahead = match side {
            Side::Right => b.x - a.x,
            Side::Left => a.x - b.x,
            Side::Bottom => b.y - a.y,
            Side::Top => a.y - b.y,
        };
        let across = if side.is_horizontal() {
            (b.y - a.y).abs()
        } else {
            (b.x - a.x).abs()
        };
        let band = if side.is_horizontal() {
            from.height / 2.0
        } else {
            from.width / 2.0
        };
        if ahead <= 0.0 || across > band || ahead > 600.0 {
            continue;
        }
        if best.is_none_or(|(_, dist)| ahead < dist) {
            best = Some((step, ahead));
        }
    }
    best.map(|(step, _)| step)
}

/// Connect `from_id` to the nearest step in `side` direction (Rule D3).
pub fn connect_toward(flow: &Flow, from_id: &str, side: Side) -> (Flow, Option<String>) {
    let Some(target) = step_toward(flow, from_id, side) else {
        return (flow.clone(), None);
    };
    let target_id = target.id.clone();
    add_line(
        flow,
        End {
            step: from_id.to_owned(),
            side,
            at: 0.5,
        },
        End {
            step: target_id,
            side: side.opposite(),
            at: 0.5,
        },
    )
}

fn overlaps(a: &Step, b: &Step, gap: f64) -> bool {
    a.x < b.x + b.width + gap
        && b.x < a.x + a.width + gap
        && a.y < b.y + b.height + gap
        && b.y < a.y + a.height + gap
}

/// Visio-style `AutoConnect` quick add (Rules D4, D5, D8).
///
/// Left/right stay in the same lane 60 px away; top/bottom go to the adjacent lane center,
/// or expand within the current lane when no adjacent lane exists in that direction.
/// Shifts horizontally if overlapping an existing step. Returns `(new_flow, Some(new_step_id))`.
pub fn quick_add(flow: &Flow, from_id: &str, side: Side, kind: StepKind) -> (Flow, Option<String>) {
    let Some(from) = flow.steps.iter().find(|step| step.id == from_id) else {
        return (flow.clone(), None);
    };
    let (width, height) = kind.default_size();
    let frame = frame_of(flow);
    let lane_index = frame.lanes.iter().position(|lane| lane.id == from.lane);
    let a = from.center();

    let (lane_id, center) = if side.is_horizontal() {
        let sign = if side == Side::Right { 1.0 } else { -1.0 };
        (
            from.lane.clone(),
            Point::new(
                a.x + sign * (from.width / 2.0 + QUICK_GAP + width / 2.0),
                a.y,
            ),
        )
    } else {
        let Some(idx) = lane_index else {
            return (flow.clone(), None);
        };
        let target_idx = if side == Side::Bottom {
            idx.checked_add(1)
        } else {
            idx.checked_sub(1)
        };
        if let Some(target_lane) = target_idx.and_then(|i| frame.lanes.get(i)) {
            (
                target_lane.id.clone(),
                Point::new(a.x, target_lane.rect.y + target_lane.rect.height / 2.0),
            )
        } else {
            let sign = if side == Side::Bottom { 1.0 } else { -1.0 };
            (
                from.lane.clone(),
                Point::new(
                    a.x,
                    a.y + sign * (from.height / 2.0 + QUICK_GAP / 2.0 + height / 2.0),
                ),
            )
        }
    };

    let id = next_step_id(flow);
    let min_x = min_step_x(flow);
    let min_y = min_step_y(flow);
    let mut step = Step {
        id: id.clone(),
        number: next_number(flow, kind),
        kind,
        text: kind.default_text().to_owned(),
        lane: lane_id,
        x: (center.x - width / 2.0).max(min_x).round(),
        y: (center.y - height / 2.0).max(min_y).round(),
        width,
        height,
        document: None,
        pinned: false,
    };

    let mut shift = if side == Side::Left {
        -(width + QUICK_GAP)
    } else {
        width + QUICK_GAP
    };
    for _ in 0..20 {
        if !flow.steps.iter().any(|other| overlaps(&step, other, 10.0)) {
            break;
        }
        if step.x + shift < min_x {
            // Do not push a quick-added step over the lane header; search rightward instead.
            shift = width + QUICK_GAP;
        }
        step.x = (step.x + shift).max(min_x);
    }

    let mut with_step = flow.clone();
    with_step.steps.push(step);
    let with_step = ensure_lane_fits_step(&with_step, &id);
    let (final_flow, _) = add_line(
        &with_step,
        End {
            step: from_id.to_owned(),
            side,
            at: 0.5,
        },
        End {
            step: id.clone(),
            side: side.opposite(),
            at: 0.5,
        },
    );
    (final_flow, Some(id))
}
