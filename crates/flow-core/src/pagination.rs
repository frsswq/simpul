//! Automatic multi-page column splitting with paired Off-Page Connectors (`A`, `p. 2` <-> `A`, `p. 1`).

use std::collections::{HashMap, HashSet};

use crate::edits::compact_lane_tracks_with_spacing;
use crate::geometry::{LaneLayout, compute_grid_geometry, step_visual_right_rect};
use crate::model::{Flow, Line, MAX_VERTICAL_SPACING, Step};
pub(crate) use crate::opc_layout::{
    OPC_BADGE_HEIGHT, OPC_BADGE_TIP, OPC_BADGE_WIDTH, OPC_CAPTION_HEIGHT, OPC_LANE_MARGIN,
    OPC_STACK_PITCH, RowShortfall, badge_row_shortfalls, is_opc_on_right,
};
pub use crate::opc_layout::{OpcBadgeLayout, compute_opc_layouts, opc_gutters};
use crate::template::SOP_TEMPLATE;

/// Default maximum number of grid columns placed on a single printed/exported page.
///
/// Matches landscape SOP readability while keeping the 6-column sample flowchart on 1 page.
pub const DEFAULT_MAX_COLS_PER_PAGE: u16 = 6;

/// Direction of an Off-Page Connector relative to the current page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OffPageDirection {
    /// Connector exits a step on this page and continues on `remote_page`.
    Outgoing,
    /// Connector arrives from `remote_page` into a step on this page.
    Incoming,
}

/// Paired Off-Page Connector badge generated when a connector crosses a page boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffPageConnector {
    /// Alphabetic reference tag (`"A"`, `"B"`, ..., `"Z"`, `"AA"`, ...).
    pub tag: String,
    pub direction: OffPageDirection,
    /// Step ID on this page attached to the off-page connector.
    pub local_step_id: String,
    /// 1-based page number of the paired counterpart (`"p. 2"` / `"p. 1"`).
    pub remote_page: usize,
    /// Optional label from the original crossing connector (e.g., `"Yes"`, `"No"`).
    pub line_label: Option<String>,
    /// Swimlane ID where the off-page badge is positioned.
    pub lane: String,
    /// Track index inside the swimlane where the local step sits.
    pub track: u16,
    /// `true` when the original edge flows left-to-right to a higher page number (or arrives
    /// from an earlier page); `false` for backward rework loops crossing to an earlier page.
    pub is_forward: bool,
}

/// One column-sliced page of a wide flowchart, ready for rendering or multi-page export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowPage {
    /// 1-based page index (`1..=total_pages`).
    pub page_number: usize,
    pub total_pages: usize,
    /// Inclusive starting column in the original flow.
    pub col_start: u16,
    /// Exclusive ending column in the original flow.
    pub col_end: u16,
    /// Valid standalone `Flow` containing this page's steps (rebased to `col - col_start`)
    /// and internal connectors, preserving all swimlanes and header fields.
    pub flow: Flow,
    /// Paired Off-Page Connectors for edges crossing into or out of this page.
    pub off_page_connectors: Vec<OffPageConnector>,
}

/// Convert a 0-based crossing index into an uppercase alphabetic Off-Page Connector tag
/// (`0 -> "A"`, `25 -> "Z"`, `26 -> "AA"`, ...).
pub fn off_page_tag(mut index: usize) -> String {
    let mut chars = Vec::new();
    loop {
        let rem = index % 26;
        chars.push((b'A' + rem as u8) as char);
        if index < 26 {
            break;
        }
        index = (index / 26) - 1;
    }
    chars.into_iter().rev().collect()
}

/// Automatic column break positions every `max_cols_per_page` columns when the user opts into
/// multi-page splitting (empty when the flowchart fits on 1 page).
pub fn auto_page_break_columns(flow: &Flow, max_cols_per_page: u16) -> Vec<u16> {
    let Some(max_col) = flow.steps.iter().map(|s| s.col).max() else {
        return Vec::new();
    };
    let per_page = max_cols_per_page.max(1);
    let mut breaks = Vec::new();
    let mut boundary = per_page;
    while boundary <= max_col {
        breaks.push(boundary);
        let Some(next) = boundary.checked_add(per_page) else {
            break;
        };
        boundary = next;
    }
    breaks
}

/// Active column indices where page breaks fall in the full canvas.
///
/// Page splitting is OFF by default (`flow.page_breaks == None` returns an empty list so the
/// flowchart remains a single unified page until the user enables page splitting or inserts a break).
pub fn page_break_columns(flow: &Flow, _max_cols_per_page: u16) -> Vec<u16> {
    let Some(max_col) = flow.steps.iter().map(|s| s.col).max() else {
        return Vec::new();
    };
    let Some(ref manual) = flow.page_breaks else {
        return Vec::new();
    };
    let mut breaks: Vec<u16> = manual
        .iter()
        .copied()
        .filter(|&col| col > 0 && col <= max_col)
        .collect();
    breaks.sort_unstable();
    breaks.dedup();
    breaks
}

/// Encode explicit `Flow::page_breaks` for `.vsdx` / `.drawio` custom metadata.
///
/// - `None` or empty returns `None` so the property is omitted (page splitting off).
/// - `Some(cols)` encodes as comma-separated column indices (e.g. `"4,9"`).
pub(crate) fn encode_page_breaks(breaks: Option<&[u16]>) -> Option<String> {
    let cols = breaks.filter(|c| !c.is_empty())?;
    Some(
        cols.iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(","),
    )
}

/// Decode explicit `Flow::page_breaks` from `.vsdx` / `.drawio` custom metadata.
///
/// Invalid values return `None` (falling back to automatic splitting) and valid lists are
/// sorted and deduplicated so `ValidPageBreaks` always holds.
pub(crate) fn decode_page_breaks(raw: &str) -> Option<Vec<u16>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("none") {
        return None;
    }
    let mut cols = Vec::new();
    for part in trimmed.split(',') {
        let col: u16 = part.trim().parse().ok()?;
        if col == 0 {
            return None;
        }
        cols.push(col);
    }
    cols.sort_unstable();
    cols.dedup();
    Some(cols)
}

/// Split `flow` at column boundaries into 1 or more valid `FlowPage` slices, generating
/// paired Off-Page Connectors (`A`, `p. 2` <-> `A`, `p. 1`) for every line crossing a page break.
pub fn split_flow_pages(flow: &Flow, max_cols_per_page: u16) -> Vec<FlowPage> {
    let Some(max_col) = flow.steps.iter().map(|s| s.col).max() else {
        return vec![FlowPage {
            page_number: 1,
            total_pages: 1,
            col_start: 0,
            col_end: max_cols_per_page.max(1),
            flow: flow.clone(),
            off_page_connectors: Vec::new(),
        }];
    };

    let total_cols = usize::from(max_col) + 1;
    let breaks = page_break_columns(flow, max_cols_per_page);
    let total_pages = breaks.len() + 1;
    if total_pages == 1 {
        return vec![FlowPage {
            page_number: 1,
            total_pages: 1,
            col_start: 0,
            col_end: total_cols.min(usize::from(u16::MAX)) as u16,
            flow: flow.clone(),
            off_page_connectors: Vec::new(),
        }];
    }

    let mut page_starts: Vec<u16> = Vec::with_capacity(total_pages);
    page_starts.push(0);
    page_starts.extend(breaks.iter().copied());
    let mut page_ends: Vec<u16> = Vec::with_capacity(total_pages);
    page_ends.extend(breaks.iter().copied());
    page_ends.push(total_cols.min(usize::from(u16::MAX)) as u16);

    // Map each step to its 0-based page index using the active break columns.
    let mut step_page: HashMap<&str, usize> = HashMap::with_capacity(flow.steps.len());
    let mut page_steps: Vec<Vec<Step>> = vec![Vec::new(); total_pages];
    for step in &flow.steps {
        let p_idx = breaks.partition_point(|&b| b <= step.col);
        let col_start = page_starts[p_idx];
        step_page.insert(step.id.as_str(), p_idx);
        let mut sliced = step.clone();
        sliced.col = step.col.saturating_sub(col_start);
        page_steps[p_idx].push(sliced);
    }

    // Compact tracks per page so each page's `Flow` independently satisfies `CompactLaneTracks`
    // and keeps per-row spacing overrides aligned with the compacted track indices.
    let mut rebased_track: HashMap<&str, u16> = HashMap::with_capacity(flow.steps.len());
    let mut page_spacings: Vec<crate::model::LayoutSpacing> =
        vec![flow.spacing.clone(); total_pages];
    for (steps, spacing) in page_steps.iter_mut().zip(page_spacings.iter_mut()) {
        compact_lane_tracks_with_spacing(steps, spacing);
    }
    let step_by_id: HashMap<&str, &Step> = flow.steps.iter().map(|s| (s.id.as_str(), s)).collect();
    for steps in &page_steps {
        for s in steps {
            if let Some(&orig) = step_by_id.get(s.id.as_str()) {
                rebased_track.insert(orig.id.as_str(), s.track);
            }
        }
    }

    let mut page_lines: Vec<Vec<Line>> = vec![Vec::new(); total_pages];
    let mut page_opcs: Vec<Vec<OffPageConnector>> = vec![Vec::new(); total_pages];
    // One reference tag per destination: every crossing into the same step from the same page
    // shares a tag, a single incoming marker, and one outgoing marker per source step.
    let mut dest_tags: HashMap<(&str, usize), String> = HashMap::new();
    let mut outgoing_at: HashMap<(&str, String), usize> = HashMap::new();
    let mut incoming_at: HashMap<String, usize> = HashMap::new();

    for line in &flow.lines {
        let (Some(&from_p), Some(&to_p)) = (
            step_page.get(line.from.step.as_str()),
            step_page.get(line.to.step.as_str()),
        ) else {
            continue;
        };
        if from_p == to_p {
            let mut sliced_line = line.clone();
            if page_starts[from_p] > 0 {
                sliced_line.via.clear();
            }
            page_lines[from_p].push(sliced_line);
            continue;
        }
        let (Some(&from_step), Some(&to_step)) = (
            step_by_id.get(line.from.step.as_str()),
            step_by_id.get(line.to.step.as_str()),
        ) else {
            continue;
        };
        let next_tag = off_page_tag(dest_tags.len());
        let tag = dest_tags
            .entry((to_step.id.as_str(), from_p))
            .or_insert(next_tag)
            .clone();
        let is_forward = to_p > from_p;
        let track_of = |s: &Step| rebased_track.get(s.id.as_str()).copied().unwrap_or(s.track);

        let out_key = (from_step.id.as_str(), tag.clone());
        if let Some(&k) = outgoing_at.get(&out_key) {
            merge_label(&mut page_opcs[from_p][k].line_label, line.label.as_ref());
        } else {
            outgoing_at.insert(out_key, page_opcs[from_p].len());
            page_opcs[from_p].push(OffPageConnector {
                tag: tag.clone(),
                direction: OffPageDirection::Outgoing,
                local_step_id: from_step.id.clone(),
                remote_page: to_p + 1,
                line_label: line.label.clone(),
                lane: from_step.lane.clone(),
                track: track_of(from_step),
                is_forward,
            });
        }
        if let Some(&k) = incoming_at.get(&tag) {
            merge_label(&mut page_opcs[to_p][k].line_label, line.label.as_ref());
        } else {
            incoming_at.insert(tag.clone(), page_opcs[to_p].len());
            page_opcs[to_p].push(OffPageConnector {
                tag,
                direction: OffPageDirection::Incoming,
                local_step_id: to_step.id.clone(),
                remote_page: from_p + 1,
                line_label: line.label.clone(),
                lane: to_step.lane.clone(),
                track: track_of(to_step),
                is_forward,
            });
        }
    }

    let mut pages = Vec::with_capacity(total_pages);
    for (p_idx, ((steps, lines), opcs)) in page_steps
        .into_iter()
        .zip(page_lines)
        .zip(page_opcs)
        .enumerate()
    {
        let col_start = page_starts[p_idx];
        let col_end = page_ends[p_idx];
        let page_step_ids: HashSet<&str> = steps.iter().map(|s| s.id.as_str()).collect();
        let valid_lines: Vec<Line> = lines
            .into_iter()
            .filter(|l| {
                page_step_ids.contains(l.from.step.as_str())
                    && page_step_ids.contains(l.to.step.as_str())
            })
            .collect();

        let mut page_spacing = std::mem::take(&mut page_spacings[p_idx]);
        page_spacing.col_gaps = flow
            .spacing
            .col_gaps
            .iter()
            .filter(|&(&c, _)| c >= col_start && c < col_end)
            .map(|(&c, &gap)| (c - col_start, gap))
            .collect();

        let mut page_flow = Flow {
            id: format!("{}-p{}", flow.id, p_idx + 1),
            template: flow.template.clone(),
            fields: flow.fields.clone(),
            logo: flow.logo.clone(),
            logo_scale_pct: flow.logo_scale_pct,
            title_style: flow.title_style.clone(),
            code_style: flow.code_style.clone(),
            page_breaks: None,
            spacing: page_spacing,
            lanes: flow.lanes.clone(),
            steps,
            lines: valid_lines,
        };
        grow_lanes_for_markers(&mut page_flow, &opcs);

        pages.push(FlowPage {
            page_number: p_idx + 1,
            total_pages,
            col_start,
            col_end,
            flow: page_flow,
            off_page_connectors: opcs,
        });
    }

    pages
}

/// Keep one label on a merged marker only when every merged connector has the same label.
fn merge_label(slot: &mut Option<String>, next: Option<&String>) {
    if slot.as_ref() != next {
        *slot = None;
    }
}

/// Add vertical spacing to any swimlane that is too short for the badge stack on one margin,
/// or whose blocked runs cannot clear their shapes, so every badge stays inside its swimlane.
fn grow_lanes_for_markers(flow: &mut Flow, opcs: &[OffPageConnector]) {
    if opcs.is_empty() {
        return;
    }
    let mut counts: HashMap<(&str, bool), usize> = HashMap::new();
    for opc in opcs {
        *counts
            .entry((opc.lane.as_str(), is_opc_on_right(opc)))
            .or_insert(0) += 1;
    }
    let mut geom = compute_grid_geometry(flow);
    let mut requests: Vec<RowShortfall> = Vec::new();
    for ((lane_id, _), n) in counts {
        let Some(lane) = geom.lanes.iter().find(|l| l.id == lane_id) else {
            continue;
        };
        let needed = (n as f64 - 1.0) * OPC_STACK_PITCH
            + OPC_BADGE_HEIGHT
            + OPC_CAPTION_HEIGHT
            + 2.0 * OPC_LANE_MARGIN;
        let deficit = needed - lane.rect.height;
        if deficit > 0.0 {
            let last = lane
                .track_ys
                .len()
                .saturating_sub(1)
                .min(usize::from(u16::MAX)) as u16;
            requests.push(RowShortfall {
                lane_id: lane_id.to_owned(),
                track: last,
                px: deficit,
            });
        }
    }
    if apply_row_growth(flow, &geom.lanes, &requests) {
        geom = compute_grid_geometry(flow);
    }
    // Blocked runs may still lack room; grow those rows and re-plan a few times using
    // grid geometry only (no A* connector routing required).
    let (lg, rg) = opc_gutters(opcs);
    let mut right = SOP_TEMPLATE.frame.lane_header_width + 440.0;
    for step in &flow.steps {
        if let Some(&rect) = geom.step_rects.get(&step.id) {
            right = right.max(step_visual_right_rect(step, rect));
        }
    }
    let frame_width = right + flow.spacing.margin_right() + lg + rg;
    for _ in 0..3 {
        let shortfalls =
            badge_row_shortfalls(flow, &geom.lanes, &geom.step_rects, opcs, frame_width, lg);
        if !apply_row_growth(flow, &geom.lanes, &shortfalls) {
            break;
        }
        geom = compute_grid_geometry(flow);
    }
}

/// Grow the space below each requested row (largest request per row). Returns `false` when no
/// row could grow any further.
fn apply_row_growth(flow: &mut Flow, lanes: &[LaneLayout], requests: &[RowShortfall]) -> bool {
    if requests.is_empty() {
        return false;
    }
    let mut merged: Vec<RowShortfall> = Vec::new();
    for r in requests {
        match merged
            .iter_mut()
            .find(|m| m.lane_id == r.lane_id && m.track == r.track)
        {
            Some(m) => m.px = m.px.max(r.px),
            None => merged.push(r.clone()),
        }
    }
    let mut grew = false;
    for r in merged {
        let Some(lane) = lanes.iter().find(|l| l.id == r.lane_id) else {
            continue;
        };
        let last = lane.track_ys.len().saturating_sub(1);
        let cur = f64::from(flow.spacing.effective_row_gap_px(&r.lane_id, r.track));
        let next = if usize::from(r.track) < last {
            cur + r.px.ceil()
        } else {
            // The last row grows through the lane bottom padding (36/56 of the gap, max 140 px).
            let pad = (cur * 36.0 / 56.0).round().clamp(16.0, 140.0);
            let target = (pad + r.px).min(140.0);
            (target * 56.0 / 36.0).ceil()
        };
        // Row gaps stay inside the valid spacing range of the model.
        let next = next.min(f64::from(MAX_VERTICAL_SPACING));
        if next > cur + 0.5 {
            grew = true;
            flow.spacing
                .row_gaps
                .entry(r.lane_id.clone())
                .or_default()
                .insert(r.track, next as u16);
        }
    }
    grew
}
