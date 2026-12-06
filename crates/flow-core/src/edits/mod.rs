//! Pure functional strict-grid flowchart edits returning new `Flow` values for undo/redo.

mod clipboard;
mod columns;
mod grid;
mod lanes;
mod ports;
mod span;
mod vias;

use std::collections::{HashMap, HashSet, VecDeque};

pub use self::clipboard::{
    FlowClipboard, PastePlacement, duplicate_steps, extract_clipboard, paste_clipboard,
    paste_clipboard_at,
};
pub use self::columns::{compact_grid, delete_column, insert_column};
pub use self::grid::{
    chain_step, chain_step_same_lane, connect_toward, move_step_to_new_column,
    move_step_to_new_track, move_step_to_slot, move_steps_by_delta, place_step_in_new_column,
    place_step_in_new_track, step_toward,
};
pub(crate) use self::lanes::compact_lane_tracks;
pub use self::lanes::{
    add_lane, insert_lane_at, new_flow, remove_lane, rename_lane, reorder_lane, set_lanes,
};
pub(crate) use self::lanes::{compact_lane_tracks_with_spacing, prune_spacing_for_flow};
pub(crate) use self::ports::resolve_all_line_sides_with_geometry;
pub use self::ports::{
    best_sides_between, has_manual_routing, has_side_override, reset_line_routing,
    reset_line_sides, resolve_all_line_sides, set_line_anchors, set_line_sides,
};
pub use self::span::{
    expand_step_lane_span, expand_step_row_span, ordered_flow_rows, set_step_end_lane,
    set_step_lane_span, set_step_row_span,
};
pub(crate) use self::span::{
    lane_max_tracks, normalize_spans_for_lanes, span_conflicts, step_vertical_interval,
};
pub(crate) use self::vias::reconcile_line_vias;
pub use self::vias::{drag_path_segment, reset_line_via, set_line_via};
use crate::model::{
    DEFAULT_LOGO_SCALE_PCT, DocumentStyle, End, Flow, FlowLogo, GridSlot, LayoutSpacing, Line,
    MAX_FONT_SIZE, MAX_LOGO_SCALE_PCT, MIN_FONT_SIZE, MIN_LOGO_SCALE_PCT, Step, StepKind,
    TextStyle,
};
use crate::style::{
    CODE_FONT_SIZE, LANE_FONT_SIZE, LINE_FONT_SIZE, STEP_FONT_SIZE, TITLE_FONT_SIZE,
};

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
///
/// Excludes both step and line IDs so `DisjointStepLineIds` always holds.
pub(crate) fn next_step_id(flow: &Flow) -> String {
    new_id(
        "s",
        flow.steps
            .iter()
            .map(|step| step.id.as_str())
            .chain(flow.lines.iter().map(|line| line.id.as_str())),
    )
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

pub(super) fn has_lane(flow: &Flow, lane_id: &str) -> bool {
    flow.lanes.iter().any(|l| l.id == lane_id)
}

pub(super) fn has_step(flow: &Flow, step_id: &str) -> bool {
    flow.steps.iter().any(|step| step.id == step_id)
}

/// Find the step currently occupying `slot` (including any multi-row step spanning `slot`).
pub fn step_at_slot<'a>(flow: &'a Flow, slot: &GridSlot) -> Option<&'a Step> {
    let target_lo = flow
        .lanes
        .iter()
        .position(|l| l.id == slot.lane)
        .map(|i| (i, slot.track))?;
    flow.steps.iter().find(|s| {
        s.col == slot.col
            && step_vertical_interval(
                &flow.lanes,
                &s.lane,
                s.end_lane.as_deref(),
                s.track,
                s.end_track,
            )
            .is_some_and(|(lo, hi)| target_lo >= lo && target_lo <= hi)
    })
}

pub(super) fn is_slot_occupied(flow: &Flow, lane: &str, track: u16, col: u16) -> bool {
    span_conflicts(&flow.lanes, &flow.steps, lane, None, track, None, col, None)
}

pub(super) fn first_free_track(flow: &Flow, lane: &str, col: u16) -> Option<u16> {
    let mut track = 0u16;
    while is_slot_occupied(flow, lane, track, col) {
        track = track.checked_add(1)?;
    }
    Some(track)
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
        end_lane: None,
        track: slot.track,
        end_track: None,
        col: slot.col,
        document: None,
        document_style: DocumentStyle::Single,
        style: TextStyle::default(),
    };
    let mut out = flow.clone();
    out.steps.push(step);
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    (out, Some(id))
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

/// Clear row or lane spans on steps whose kind may not span (older drafts allowed spanned
/// decisions), then compact the rows they left empty.
pub(crate) fn clear_disallowed_spans(flow: &mut Flow) {
    let mut cleared = false;
    for step in &mut flow.steps {
        if !step.kind.allows_span() && step.is_multi_row() {
            step.end_lane = None;
            step.end_track = None;
            cleared = true;
        }
    }
    if cleared {
        compact_lane_tracks_with_spacing(&mut flow.steps, &mut flow.spacing);
        prune_spacing_for_flow(&flow.lanes, &flow.steps, &mut flow.spacing);
    }
}

pub fn update_step_kind(flow: &Flow, id: &str, kind: StepKind) -> Flow {
    let mut out = flow.clone();
    let mut cleared_span = false;
    for step in &mut out.steps {
        if step.id == id {
            step.kind = kind;
            if !kind.allows_document() {
                step.document = None;
                step.document_style = DocumentStyle::Single;
                step.number.clear();
            }
            if !kind.allows_span() && step.is_multi_row() {
                step.end_lane = None;
                step.end_track = None;
                cleared_span = true;
            }
            break;
        }
    }
    if cleared_span {
        compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
        prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    }
    reconcile_line_vias(flow, &mut out);
    out
}

pub fn set_document(flow: &Flow, id: &str, document: Option<String>) -> Flow {
    let clean = document
        .map(|s| s.replace("\r\n", "\n").replace('\r', "\n"))
        .filter(|s| !s.is_empty());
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
    reconcile_line_vias(flow, &mut out);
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
    reconcile_line_vias(flow, &mut out);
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
    let id = new_id(
        "l",
        flow.lines
            .iter()
            .map(|line| line.id.as_str())
            .chain(flow.steps.iter().map(|step| step.id.as_str())),
    );
    let line = Line {
        id: id.clone(),
        from,
        to,
        label: None,
        via: Vec::new(),
        style: TextStyle::default(),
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
            line.via.clear();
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
    reconcile_line_vias(flow, &mut out);
    out
}

/// Patch operation applied to one or more items' [`TextStyle`] (supports single and multi-select).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextStylePatch {
    Font(Option<String>),
    Size(Option<u16>),
    Bold(Option<bool>),
    /// Adjust font size by `delta` (`+1` / `-1`) relative to each item's current effective size.
    StepSize(i16),
    Reset,
}

fn apply_style_patch(style: &mut TextStyle, patch: &TextStylePatch, default_size: f64) {
    match patch {
        TextStylePatch::Font(font) => {
            style.font = font
                .as_ref()
                .map(|f| f.trim().to_owned())
                .filter(|f| !f.is_empty());
        }
        TextStylePatch::Size(size) => {
            style.size = size.map(|s| s.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE));
        }
        TextStylePatch::Bold(bold) => {
            style.bold = *bold;
        }
        TextStylePatch::StepSize(delta) => {
            let current = i32::from(style.size.unwrap_or(default_size.round() as u16));
            let next = (current + i32::from(*delta))
                .clamp(i32::from(MIN_FONT_SIZE), i32::from(MAX_FONT_SIZE))
                as u16;
            style.size = Some(next);
        }
        TextStylePatch::Reset => {
            *style = TextStyle::default();
        }
    }
}

/// Apply a [`TextStylePatch`] to all selected steps and connectors in `ids` (single or multi-select).
pub fn apply_text_style_to_items<S: std::hash::BuildHasher>(
    flow: &Flow,
    ids: &HashSet<String, S>,
    patch: &TextStylePatch,
) -> Flow {
    if ids.is_empty() {
        return flow.clone();
    }
    let mut out = flow.clone();
    for step in &mut out.steps {
        if ids.contains(&step.id) {
            apply_style_patch(&mut step.style, patch, STEP_FONT_SIZE);
        }
    }
    for line in &mut out.lines {
        if ids.contains(&line.id) {
            apply_style_patch(&mut line.style, patch, LINE_FONT_SIZE);
        }
    }
    out
}

/// Apply a [`TextStylePatch`] to a swimlane header (`lane_id`).
pub fn apply_text_style_to_lane(flow: &Flow, lane_id: &str, patch: &TextStylePatch) -> Flow {
    let mut out = flow.clone();
    for lane in &mut out.lanes {
        if lane.id == lane_id {
            apply_style_patch(&mut lane.style, patch, LANE_FONT_SIZE);
            break;
        }
    }
    out
}

/// Apply a [`TextStylePatch`] to the header title.
pub fn apply_text_style_to_title(flow: &Flow, patch: &TextStylePatch) -> Flow {
    let mut out = flow.clone();
    apply_style_patch(&mut out.title_style, patch, TITLE_FONT_SIZE);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Apply a [`TextStylePatch`] to the header code.
pub fn apply_text_style_to_code(flow: &Flow, patch: &TextStylePatch) -> Flow {
    let mut out = flow.clone();
    apply_style_patch(&mut out.code_style, patch, CODE_FONT_SIZE);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Change shape kind across all selected steps in `ids` while upholding terminal shape policy.
pub fn update_steps_kind<S: std::hash::BuildHasher>(
    flow: &Flow,
    ids: &HashSet<String, S>,
    kind: StepKind,
) -> Flow {
    let mut out = flow.clone();
    let mut cleared_span = false;
    for step in &mut out.steps {
        if ids.contains(&step.id) {
            step.kind = kind;
            if !kind.allows_document() {
                step.document = None;
                step.document_style = DocumentStyle::Single;
                step.number.clear();
            }
            if !kind.allows_span() && step.is_multi_row() {
                step.end_lane = None;
                step.end_track = None;
                cleared_span = true;
            }
        }
    }
    if cleared_span {
        compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
        prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    }
    reconcile_line_vias(flow, &mut out);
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
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}

pub fn set_field(flow: &Flow, key: &str, value: String) -> Flow {
    let mut out = flow.clone();
    out.fields.insert(key.to_owned(), value);
    out
}

/// Replace, hide, or restore (`None`) the top-left flowchart brand logo.
pub fn set_logo(flow: &Flow, logo: Option<FlowLogo>) -> Flow {
    let mut out = flow.clone();
    out.logo = logo;
    out
}

/// Update the top-left brand logo scale percentage (`40..=160`; `100` or `None` resets to default).
pub fn set_logo_scale_pct(flow: &Flow, pct: Option<u16>) -> Flow {
    let mut out = flow.clone();
    out.logo_scale_pct = pct
        .map(|v| v.clamp(MIN_LOGO_SCALE_PCT, MAX_LOGO_SCALE_PCT))
        .filter(|&v| v != DEFAULT_LOGO_SCALE_PCT);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Set explicit manual page-break column indices (normalized to strictly increasing values `> 0`).
/// An empty list disables page splitting (`page_breaks = None`).
pub fn set_page_breaks(flow: &Flow, breaks: Vec<u16>) -> Flow {
    let mut normalized: Vec<u16> = breaks.into_iter().filter(|&c| c > 0).collect();
    normalized.sort_unstable();
    normalized.dedup();
    let mut out = flow.clone();
    out.page_breaks = (!normalized.is_empty()).then_some(normalized);
    out
}

/// Enable automatic page splitting at multiples of `max_cols_per_page` columns.
pub fn enable_auto_page_breaks(flow: &Flow, max_cols_per_page: u16) -> Flow {
    let breaks = crate::pagination::auto_page_break_columns(flow, max_cols_per_page);
    set_page_breaks(flow, breaks)
}

/// Toggle a manual page break before column `col`.
pub fn toggle_page_break(flow: &Flow, col: u16, default_max_cols: u16) -> Flow {
    if col == 0 {
        return flow.clone();
    }
    let mut breaks = crate::pagination::page_break_columns(flow, default_max_cols);
    if let Some(pos) = breaks.iter().position(|&c| c == col) {
        breaks.remove(pos);
    } else {
        breaks.push(col);
    }
    set_page_breaks(flow, breaks)
}

/// Move an existing page break from `old_col` to `new_col`.
pub fn move_page_break(flow: &Flow, old_col: u16, new_col: u16, default_max_cols: u16) -> Flow {
    if new_col == 0 || old_col == new_col {
        return flow.clone();
    }
    let mut breaks = crate::pagination::page_break_columns(flow, default_max_cols);
    if let Some(pos) = breaks.iter().position(|&c| c == old_col) {
        breaks[pos] = new_col;
    } else {
        breaks.push(new_col);
    }
    set_page_breaks(flow, breaks)
}

/// Disable page splitting (return to a single unified flowchart canvas).
pub fn reset_page_breaks(flow: &Flow) -> Flow {
    let mut out = flow.clone();
    out.page_breaks = None;
    out
}

/// Update diagram-level horizontal and vertical margin/spacing overrides.
pub fn set_layout_spacing(flow: &Flow, spacing: LayoutSpacing) -> Flow {
    let mut out = flow.clone();
    let mut cleaned = spacing.sanitized();
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut cleaned);
    out.spacing = cleaned;
    reconcile_line_vias(flow, &mut out);
    out
}

/// Set or clear (`None`) a per-column horizontal gap override after `col`.
pub fn set_column_gap(flow: &Flow, col: u16, gap: Option<u16>) -> Flow {
    let mut spacing = flow.spacing.clone();
    if let Some(px) = gap {
        spacing.col_gaps.insert(col, px);
    } else {
        spacing.col_gaps.remove(&col);
    }
    set_layout_spacing(flow, spacing)
}

/// Set or clear (`None`) the leftmost margin override between the swimlane header and column 0.
pub fn set_left_margin(flow: &Flow, margin: Option<u16>) -> Flow {
    let mut spacing = flow.spacing.clone();
    spacing.left_margin = margin;
    set_layout_spacing(flow, spacing)
}

/// Set or clear (`None`) the rightmost margin override past the rightmost shape/connector.
pub fn set_right_margin(flow: &Flow, margin: Option<u16>) -> Flow {
    let mut spacing = flow.spacing.clone();
    spacing.right_margin = margin;
    set_layout_spacing(flow, spacing)
}

/// Set or clear (`None`) a per-row / per-lane vertical gap override for `(lane_id, track)`.
pub fn set_row_gap(flow: &Flow, lane_id: &str, track: u16, gap: Option<u16>) -> Flow {
    if !has_lane(flow, lane_id) {
        return flow.clone();
    }
    let mut spacing = flow.spacing.clone();
    if let Some(px) = gap {
        spacing
            .row_gaps
            .entry(lane_id.to_owned())
            .or_default()
            .insert(track, px);
    } else if let Some(tracks) = spacing.row_gaps.get_mut(lane_id) {
        tracks.remove(&track);
        if tracks.is_empty() {
            spacing.row_gaps.remove(lane_id);
        }
    }
    set_layout_spacing(flow, spacing)
}

/// Reset diagram-level horizontal and vertical spacing back to template defaults.
pub fn reset_layout_spacing(flow: &Flow) -> Flow {
    set_layout_spacing(flow, LayoutSpacing::default())
}
