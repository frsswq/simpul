//! Pure functional flowchart edits returning new `Flow` values for undo/redo.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::geometry::frame_of;
use crate::model::{End, Flow, Lane, Line, Point, Rect, Side, Step, StepKind};
use crate::style::{MIN_STEP_HEIGHT, MIN_STEP_WIDTH};
use crate::template::template_for;

/// Space between a step and a quick-added neighbor step (Rule D5).
const QUICK_GAP: f64 = 60.0;

/// Minimum inset from the lane header and title bar into the swimlane body.
const BODY_PADDING_X: f64 = 12.0;
const BODY_PADDING_Y: f64 = 8.0;
/// Minimum clearance kept below a step before growing its lane height.
const LANE_BOTTOM_PADDING: f64 = 16.0;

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

/// If `step_id` extends past the bottom of its lane, grow that lane's height and shift
/// lower lanes downward so steps stay cleanly inside their lanes.
fn ensure_lane_fits_step(flow: &Flow, step_id: &str) -> Flow {
    let Some(step) = flow.steps.iter().find(|s| s.id == step_id) else {
        return flow.clone();
    };
    let frame = frame_of(flow);
    let Some(lane_box) = frame.lanes.iter().find(|l| l.id == step.lane) else {
        return flow.clone();
    };
    let needed_bottom = step.y + step.height + LANE_BOTTOM_PADDING;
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

fn new_id<'a>(prefix: &str, taken: impl IntoIterator<Item = &'a str>) -> String {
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

/// Highest existing process step number + 1; non-process steps get an empty number (Rule B3).
fn next_number(flow: &Flow, kind: StepKind) -> String {
    if kind != StepKind::Process {
        return String::new();
    }
    let max_num = flow
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::Process)
        .filter_map(|step| parse_leading_int(&step.number))
        .max()
        .unwrap_or(0);
    (max_num + 1).to_string()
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
        if step.kind == StepKind::Process {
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
    ensure_lane_fits_step(&out, id)
}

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

/// Move a step to a new top-left position clamped inside the lane body, reassign its lane,
/// grow the lane if near the bottom edge, and pin it (Rules B7, F3).
pub fn move_step(flow: &Flow, id: &str, position: Point) -> Flow {
    let mut out = flow.clone();
    let Some(step_height) = flow.steps.iter().find(|s| s.id == id).map(|s| s.height) else {
        return out;
    };
    let clamped = clamp_step_origin(flow, position);
    let target_lane = lane_at(flow, clamped.y + step_height / 2.0).map(|l| l.id.clone());
    for step in &mut out.steps {
        if step.id == id {
            step.x = clamped.x;
            step.y = clamped.y;
            if let Some(ref lane_id) = target_lane {
                step.lane.clone_from(lane_id);
            }
            step.pinned = true;
        }
    }
    ensure_lane_fits_step(&out, id)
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

pub fn update_step_kind(flow: &Flow, id: &str, kind: StepKind) -> Flow {
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            step.kind = kind;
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
            step.document = clean;
            break;
        }
    }
    out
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

/// Unpin a step or line; unpinning a line also resets its manual bends.
pub fn unpin(flow: &Flow, id: &str) -> Flow {
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.id == id {
            step.pinned = false;
        }
    }
    for line in &mut out.lines {
        if line.id == id {
            line.via.clear();
            line.pinned = false;
        }
    }
    out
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

    let steps = flow
        .steps
        .iter()
        .map(|step| {
            let mut next_step = step.clone();
            if known.contains(step.lane.as_str()) {
                next_step.y += shift(&step.lane);
            } else {
                next_step.lane.clone_from(&fallback);
            }
            next_step
        })
        .collect();

    let lines = flow
        .lines
        .iter()
        .map(|line| {
            let mut next_line = line.clone();
            if !line.via.is_empty()
                && let (Some(&from_lane), Some(&to_lane)) = (
                    lane_of_step.get(line.from.step.as_str()),
                    lane_of_step.get(line.to.step.as_str()),
                )
            {
                let dy_from = shift(from_lane);
                let dy_to = shift(to_lane);
                if (dy_from - dy_to).abs() < 0.5 {
                    for point in &mut next_line.via {
                        point.y += dy_from;
                    }
                } else {
                    // Relative lane order changed across this connector: reset stale bends so
                    // obstacle-aware routing computes a clean orthogonal path.
                    next_line.via.clear();
                    next_line.pinned = false;
                }
            }
            next_line
        })
        .collect();

    Flow {
        id: flow.id.clone(),
        template: flow.template.clone(),
        fields: flow.fields.clone(),
        lanes,
        steps,
        lines,
    }
}

pub fn add_lane(flow: &Flow, name: &str) -> Flow {
    let spec = template_for(&flow.template).frame;
    let id = new_id("lane-", flow.lanes.iter().map(|l| l.id.as_str()));
    let mut lanes = flow.lanes.clone();
    lanes.push(Lane {
        id,
        name: name.to_owned(),
        height: spec.lane_height,
    });
    set_lanes(flow, lanes)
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
/// Left/right stay in the same lane 60 px away; top/bottom go to the adjacent lane center.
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
        let Some(target_lane) = target_idx.and_then(|i| frame.lanes.get(i)) else {
            return (flow.clone(), None);
        };
        (
            target_lane.id.clone(),
            Point::new(a.x, target_lane.rect.y + target_lane.rect.height / 2.0),
        )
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
