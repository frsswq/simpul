//! Automatic multi-page column splitting with paired Off-Page Connectors (`A`, `p. 2` <-> `A`, `p. 1`).

use std::collections::{HashMap, HashSet};

use crate::edits::compact_lane_tracks;
use crate::model::{Flow, Line, Step};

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

/// Column indices where page breaks fall in the full canvas (empty when the flow fits on 1 page).
pub fn page_break_columns(flow: &Flow, max_cols_per_page: u16) -> Vec<u16> {
    let per_page = max_cols_per_page.max(1);
    let Some(max_col) = flow.steps.iter().map(|s| s.col).max() else {
        return Vec::new();
    };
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

/// Split `flow` at column boundaries into 1 or more valid `FlowPage` slices, generating
/// paired Off-Page Connectors (`A`, `p. 2` <-> `A`, `p. 1`) for every line crossing a page break.
pub fn split_flow_pages(flow: &Flow, max_cols_per_page: u16) -> Vec<FlowPage> {
    let per_page = usize::from(max_cols_per_page.max(1));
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
    let total_pages = total_cols.div_ceil(per_page).max(1);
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

    // Map each step to its 0-based page index.
    let mut step_page: HashMap<&str, usize> = HashMap::with_capacity(flow.steps.len());
    let mut page_steps: Vec<Vec<Step>> = vec![Vec::new(); total_pages];
    for step in &flow.steps {
        let p_idx = usize::from(step.col) / per_page;
        let col_start = (p_idx * per_page) as u16;
        step_page.insert(step.id.as_str(), p_idx);
        let mut sliced = step.clone();
        sliced.col = step.col.saturating_sub(col_start);
        page_steps[p_idx].push(sliced);
    }

    // Compact tracks per page so each page's `Flow` independently satisfies `CompactLaneTracks`.
    let mut rebased_track: HashMap<&str, u16> = HashMap::with_capacity(flow.steps.len());
    for steps in &mut page_steps {
        compact_lane_tracks(steps);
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
    let mut crossing_idx = 0usize;

    for line in &flow.lines {
        let (Some(&from_p), Some(&to_p)) = (
            step_page.get(line.from.step.as_str()),
            step_page.get(line.to.step.as_str()),
        ) else {
            continue;
        };
        if from_p == to_p {
            page_lines[from_p].push(line.clone());
            continue;
        }
        let tag = off_page_tag(crossing_idx);
        crossing_idx += 1;
        let is_forward = to_p > from_p;

        if let Some(&from_step) = step_by_id.get(line.from.step.as_str()) {
            page_opcs[from_p].push(OffPageConnector {
                tag: tag.clone(),
                direction: OffPageDirection::Outgoing,
                local_step_id: from_step.id.clone(),
                remote_page: to_p + 1,
                line_label: line.label.clone(),
                lane: from_step.lane.clone(),
                track: rebased_track
                    .get(from_step.id.as_str())
                    .copied()
                    .unwrap_or(from_step.track),
                is_forward,
            });
        }
        if let Some(&to_step) = step_by_id.get(line.to.step.as_str()) {
            page_opcs[to_p].push(OffPageConnector {
                tag,
                direction: OffPageDirection::Incoming,
                local_step_id: to_step.id.clone(),
                remote_page: from_p + 1,
                line_label: line.label.clone(),
                lane: to_step.lane.clone(),
                track: rebased_track
                    .get(to_step.id.as_str())
                    .copied()
                    .unwrap_or(to_step.track),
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
        let col_start = (p_idx * per_page) as u16;
        let col_end = ((p_idx + 1) * per_page).min(total_cols) as u16;
        let page_step_ids: HashSet<&str> = steps.iter().map(|s| s.id.as_str()).collect();
        let valid_lines: Vec<Line> = lines
            .into_iter()
            .filter(|l| {
                page_step_ids.contains(l.from.step.as_str())
                    && page_step_ids.contains(l.to.step.as_str())
            })
            .collect();

        pages.push(FlowPage {
            page_number: p_idx + 1,
            total_pages,
            col_start,
            col_end,
            flow: Flow {
                id: format!("{}-p{}", flow.id, p_idx + 1),
                template: flow.template.clone(),
                fields: flow.fields.clone(),
                logo: flow.logo.clone(),
                lanes: flow.lanes.clone(),
                steps,
                lines: valid_lines,
            },
            off_page_connectors: opcs,
        });
    }

    pages
}
