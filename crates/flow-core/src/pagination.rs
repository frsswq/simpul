//! Automatic multi-page column splitting with paired Off-Page Connectors (`A`, `p. 2` <-> `A`, `p. 1`).

use std::collections::{HashMap, HashSet};

use crate::edits::compact_lane_tracks_with_spacing;
use crate::geometry::ComputedLayout;
use crate::model::{Flow, Line, Point, Rect, Side, Step, StepKind};
use crate::route::{orthogonal_path, route_orthogonal_avoiding, segment_hits_any_obstacle};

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
/// - `None` (automatic splitting) returns `None` so the property is omitted.
/// - `Some(&[])` (explicit single-page override) encodes as `"none"`.
/// - `Some(cols)` encodes as comma-separated column indices (e.g. `"4,9"`).
pub(crate) fn encode_page_breaks(breaks: Option<&[u16]>) -> Option<String> {
    let cols = breaks?;
    if cols.is_empty() {
        return Some("none".to_owned());
    }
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
    let mut crossing_idx = 0usize;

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
                logo_scale_pct: flow.logo_scale_pct,
                title_style: flow.title_style.clone(),
                code_style: flow.code_style.clone(),
                page_breaks: None,
                spacing: page_spacing,
                lanes: flow.lanes.clone(),
                steps,
                lines: valid_lines,
            },
            off_page_connectors: opcs,
        });
    }

    pages
}

/// World-space geometry for one rendered horizontal Off-Page Reference badge
/// (home-plate pentagon pointing in the flow direction) and its connecting arrow.
#[derive(Debug, Clone)]
pub struct OpcBadgeLayout {
    pub tag: String,
    pub page_ref: String,
    pub line_label: Option<String>,
    pub badge_rect: Rect,
    /// Five vertices of the horizontal home-plate pentagon pointing in the flow direction.
    pub pentagon: [Point; 5],
    /// Center point for the bold alphabetic tag (`A`, `B`, ...) inside the flat body.
    pub tag_center: Point,
    /// Center point for the `"p. N"` caption below the flat bottom edge.
    pub page_ref_center: Point,
    /// Routed polyline from source to target (straight horizontal when aligned, zero Z-jog).
    pub connector_path: Vec<Point>,
    /// Label anchor above the connector segment when `line_label` is present.
    pub label_center: Point,
}

/// Horizontal Off-Page Reference badge dimensions (width, height, pointed nose length).
pub(crate) const OPC_BADGE_WIDTH: f64 = 34.0;
pub(crate) const OPC_BADGE_HEIGHT: f64 = 26.0;
pub(crate) const OPC_BADGE_TIP: f64 = 11.0;

/// Return whether an Off-Page Connector belongs in the right margin (`true`) or left margin (`false`).
pub(crate) fn is_opc_on_right(opc: &OffPageConnector) -> bool {
    (opc.direction == OffPageDirection::Outgoing && opc.is_forward)
        || (opc.direction == OffPageDirection::Incoming && !opc.is_forward)
}

/// Return `(left_gutter, right_gutter)` world-pixel expansion required by Off-Page Connectors.
pub fn opc_gutters(connectors: &[OffPageConnector]) -> (f64, f64) {
    let has_right = connectors.iter().any(is_opc_on_right);
    let has_left = connectors.iter().any(|opc| !is_opc_on_right(opc));
    (
        if has_left { 96.0 } else { 0.0 },
        if has_right { 96.0 } else { 0.0 },
    )
}

/// Compute horizontal flow-direction Off-Page Reference pentagon geometry and straight
/// horizontal connectors for every badge on a page.
pub fn compute_opc_layouts(
    flow: &Flow,
    layout: &ComputedLayout,
    connectors: &[OffPageConnector],
    frame_width: f64,
    left_gutter: f64,
) -> Vec<OpcBadgeLayout> {
    if connectors.is_empty() {
        return Vec::new();
    }
    let badge_w = OPC_BADGE_WIDTH;
    let badge_h = OPC_BADGE_HEIGHT;
    let tip = OPC_BADGE_TIP;
    let port_offset_y = badge_h * 0.5;
    let stack_pitch = badge_h + 18.0;

    let step_kinds: HashMap<&str, StepKind> =
        flow.steps.iter().map(|s| (s.id.as_str(), s.kind)).collect();

    let mut group_totals: HashMap<(&str, u16, bool), usize> = HashMap::new();
    for opc in connectors {
        let on_right = is_opc_on_right(opc);
        *group_totals
            .entry((opc.lane.as_str(), opc.track, on_right))
            .or_insert(0) += 1;
    }
    let mut group_seen: HashMap<(&str, u16, bool), usize> = HashMap::new();
    let lane_header_r = layout
        .frame
        .lanes
        .first()
        .map_or(128.0, |lane| lane.header.right());

    let mut result = Vec::with_capacity(connectors.len());
    for opc in connectors {
        let Some(raw_step_rect) = layout.step_rect(&opc.local_step_id) else {
            continue;
        };
        let step_rect = Rect::new(
            raw_step_rect.x + left_gutter,
            raw_step_rect.y,
            raw_step_rect.width,
            raw_step_rect.height,
        );
        let on_right = is_opc_on_right(opc);
        let key = (opc.lane.as_str(), opc.track, on_right);
        let total = group_totals.get(&key).copied().unwrap_or(1);
        let stack_idx = {
            let entry = group_seen.entry(key).or_insert(0);
            let cur = *entry;
            *entry += 1;
            cur
        };

        let is_diamond = matches!(
            step_kinds.get(opc.local_step_id.as_str()),
            Some(StepKind::Decision)
        );
        let can_dual_straight = !is_diamond && step_rect.height >= 60.0;

        let bx = if on_right {
            frame_width - badge_w - 18.0
        } else {
            lane_header_r + 18.0
        };

        let (port_y, by) = if total == 1 {
            let py = step_rect.center().y;
            (py, py - port_offset_y)
        } else if total == 2 && can_dual_straight {
            let py = if stack_idx == 0 {
                step_rect.y + 22.0
            } else {
                step_rect.bottom() - 15.0
            };
            (py, py - port_offset_y)
        } else {
            let stack_offset = ((stack_idx as f64) - (total as f64 - 1.0) / 2.0) * stack_pitch;
            let by = step_rect.center().y + stack_offset - port_offset_y;
            let py = if is_diamond {
                step_rect.center().y
            } else {
                let frac = (stack_idx as f64 + 1.0) / (total as f64 + 1.0);
                step_rect.y + step_rect.height * frac
            };
            (py, by)
        };

        let badge_rect = Rect::new(bx, by, badge_w, badge_h);
        let badge_port_y = by + port_offset_y;
        let step_port = Point::new(
            if on_right {
                step_rect.right()
            } else {
                step_rect.x
            },
            port_y,
        );
        let badge_port = Point::new(
            if on_right {
                badge_rect.x
            } else {
                badge_rect.right()
            },
            badge_port_y,
        );

        let (start_pt, from_side, end_pt, to_side) = match (opc.direction, on_right) {
            (OffPageDirection::Outgoing, true) => (step_port, Side::Right, badge_port, Side::Left),
            (OffPageDirection::Outgoing, false) => (step_port, Side::Left, badge_port, Side::Right),
            (OffPageDirection::Incoming, false) => (badge_port, Side::Right, step_port, Side::Left),
            (OffPageDirection::Incoming, true) => (badge_port, Side::Left, step_port, Side::Right),
        };
        let other_obstacles: Vec<Rect> = flow
            .steps
            .iter()
            .filter(|s| s.id != opc.local_step_id)
            .filter_map(|s| layout.step_rect(&s.id))
            .map(|r| Rect::new(r.x + left_gutter, r.y, r.width, r.height))
            .collect();
        let direct_path = if (start_pt.y - end_pt.y).abs() < 0.5 {
            vec![start_pt, end_pt]
        } else {
            orthogonal_path(start_pt, from_side, end_pt, to_side, None)
        };
        let blocked = direct_path.windows(2).any(|pair| {
            segment_hits_any_obstacle(pair[0], pair[1], &other_obstacles, false, false)
        });
        let connector_path = if blocked {
            route_orthogonal_avoiding(start_pt, from_side, end_pt, to_side, &other_obstacles, &[])
        } else {
            direct_path
        };

        let x0 = badge_rect.x;
        let y0 = badge_rect.y;
        let x1 = badge_rect.right();
        let y1 = badge_rect.bottom();
        let cy = badge_rect.center().y;
        // Horizontal home-plate pentagon pointing in the flow direction:
        // forward (`is_forward`) points right `[A>`; return (`!is_forward`) points left `<B]`.
        let pentagon = if opc.is_forward {
            [
                Point::new(x0, y0),
                Point::new(x1 - tip, y0),
                Point::new(x1, cy),
                Point::new(x1 - tip, y1),
                Point::new(x0, y1),
            ]
        } else {
            [
                Point::new(x0 + tip, y0),
                Point::new(x1, y0),
                Point::new(x1, y1),
                Point::new(x0 + tip, y1),
                Point::new(x0, cy),
            ]
        };
        let tag_cx = if opc.is_forward {
            x0 + (badge_w - tip * 0.65) * 0.5
        } else {
            x1 - (badge_w - tip * 0.65) * 0.5
        };

        let horiz_gap = (badge_port.x - step_port.x).abs();
        let label_x = if horiz_gap <= 110.0 {
            f64::midpoint(step_port.x, badge_port.x)
        } else if on_right {
            badge_port.x - 44.0
        } else {
            badge_port.x + 44.0
        };
        let label_center = Point::new(label_x, badge_port_y - 9.0);

        result.push(OpcBadgeLayout {
            tag: opc.tag.clone(),
            page_ref: format!("p. {}", opc.remote_page),
            line_label: opc.line_label.clone(),
            badge_rect,
            pentagon,
            tag_center: Point::new(tag_cx, cy),
            page_ref_center: Point::new(badge_rect.center().x, y1 + 7.5),
            connector_path,
            label_center,
        });
    }
    result
}
