//! Reconstruct a validated strict-grid `Flow` from parsed native draw.io cells.
//!
//! Simpul-exported `.drawio` diagrams restore exact `(lane, track, col)` coordinates and
//! optional port-side overrides losslessly. External `.drawio` files (such as legacy SOP
//! diagrams) are quantized onto the strict grid automatically.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::logo::decode_logo_png_base64;
use crate::model::{
    DEFAULT_LOGO_SCALE_PCT, DocumentStyle, End, Flow, FlowLogo, Lane, LayoutSpacing, Line,
    MAX_LOGO_SCALE_PCT, MIN_LOGO_SCALE_PCT, Point, Rect, Side, StepKind, TextStyle, Waypoint,
};
use crate::pagination::decode_page_breaks;
use crate::parse::{FlowError, LoadedFlow};
use crate::quantize::{RawPlacedStep, quantize_steps_to_grid};
use crate::template::template_for;
use crate::workbook::{Sheet, Workbook};

use super::parse::{ParsedDiagram, RawCell, parse_all_diagrams, parse_first_diagram};

/// Read any draw.io (`.drawio`) diagram natively into a validated strict-grid `Flow`.
///
/// Supports both uncompressed `<mxGraphModel>` XML and diagrams.net's default
/// base64 + raw-deflate + URL-encoded `<diagram>` payload.
pub fn read_drawio(xml: &str) -> Result<Flow, FlowError> {
    read_drawio_with_info(xml).map(|loaded| loaded.flow)
}

/// Read any draw.io (`.drawio`) diagram along with source page count and import warnings.
pub fn read_drawio_with_info(xml: &str) -> Result<LoadedFlow, FlowError> {
    let diagram = parse_first_diagram(xml)?;
    let source_pages = diagram.page_count;
    let flow = build_flow_from_diagram(diagram)?;
    Ok(LoadedFlow::from_pages(flow, source_pages))
}

/// Read all `<diagram>` tabs of a `.drawio` file into a multi-sheet [`Workbook`].
pub fn read_workbook_drawio(xml: &str) -> Result<Workbook, FlowError> {
    let diagrams = parse_all_diagrams(xml)?;
    let mut sheets = Vec::with_capacity(diagrams.len());
    let mut used_ids = HashSet::new();
    for (idx, diagram) in diagrams.into_iter().enumerate() {
        let raw_name = diagram.name.trim().to_owned();
        let raw_id = diagram.id.trim().to_owned();
        let flow = build_flow_from_diagram(diagram)?;
        let mut id = if raw_id.is_empty() {
            format!("sheet-{}", idx + 1)
        } else {
            raw_id
        };
        if !used_ids.insert(id.clone()) {
            let mut n = idx + 1;
            loop {
                let cand = format!("sheet-{n}");
                if used_ids.insert(cand.clone()) {
                    id = cand;
                    break;
                }
                n += 1;
            }
        }
        let name = if raw_name.is_empty() {
            format!("Page-{}", idx + 1)
        } else {
            raw_name
        };
        sheets.push(Sheet { id, name, flow });
    }
    let wb = Workbook {
        sheets,
        active_sheet: 0,
    };
    wb.check_invariants().map_err(FlowError::Validation)?;
    Ok(wb)
}

fn parse_drawio_text_style(style: &HashMap<String, String>) -> TextStyle {
    let font = style.get("simpulFont").cloned();
    let size = style
        .get("simpulFontSize")
        .and_then(|s| s.trim().parse::<u16>().ok());
    let bold = style
        .get("simpulBold")
        .and_then(|s| match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        });
    TextStyle { font, size, bold }.sanitized()
}

fn build_flow_from_diagram(diagram: ParsedDiagram) -> Result<Flow, FlowError> {
    let cells_by_id: HashMap<&str, &RawCell> = diagram
        .cells
        .iter()
        .filter(|c| !c.id.is_empty())
        .map(|c| (c.id.as_str(), c))
        .collect();

    let abs_pos = compute_abs_positions(&diagram.cells, &cells_by_id);

    let mut template_id = "sop".to_owned();
    let mut page_breaks: Option<Vec<u16>> = None;
    let mut spacing = LayoutSpacing::default();
    let mut logo_scale_pct: Option<u16> = None;
    let mut title_style = TextStyle::default();
    let mut code_style = TextStyle::default();
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut chrome_ids: HashSet<&str> = HashSet::new();
    let mut custom_logo: Option<FlowLogo> = None;

    for cell in &diagram.cells {
        match cell_role(cell) {
            Some("title") => {
                chrome_ids.insert(cell.id.as_str());
                let is_simpul = cell.object_attrs.contains_key("simpulTemplate");
                if let Some(t) = cell.object_attrs.get("simpulTemplate")
                    && !t.is_empty()
                {
                    template_id.clone_from(t);
                }
                if let Some(raw_breaks) = cell.object_attrs.get("simpulPageBreaks") {
                    page_breaks = decode_page_breaks(raw_breaks);
                }
                if let Some(raw_h) = cell.object_attrs.get("simpulSpacingH")
                    && let Ok(h) = raw_h.trim().parse::<u16>()
                {
                    spacing.horizontal = Some(h);
                }
                if let Some(raw_v) = cell.object_attrs.get("simpulSpacingV")
                    && let Ok(v) = raw_v.trim().parse::<u16>()
                {
                    spacing.vertical = Some(v);
                }
                if let Some(raw_cg) = cell.object_attrs.get("simpulColGaps") {
                    spacing.col_gaps = LayoutSpacing::decode_col_gaps(raw_cg);
                }
                if let Some(raw_rg) = cell.object_attrs.get("simpulRowGaps") {
                    spacing.row_gaps = LayoutSpacing::decode_row_gaps(raw_rg);
                }
                if let Some(raw_ls) = cell.object_attrs.get("simpulLogoScale")
                    && let Ok(ls) = raw_ls.trim().parse::<u16>()
                {
                    logo_scale_pct = Some(ls.clamp(MIN_LOGO_SCALE_PCT, MAX_LOGO_SCALE_PCT))
                        .filter(|&v| v != DEFAULT_LOGO_SCALE_PCT);
                }
                title_style = parse_drawio_text_style(&cell.style);
                if !cell.value.is_empty() || is_simpul {
                    fields.insert("title".to_owned(), cell.value.clone());
                }
                for (k, v) in &cell.object_attrs {
                    if let Some(field_key) = k.strip_prefix("simpulField_") {
                        fields.insert(field_key.to_owned(), v.clone());
                    }
                }
            }
            Some("code") => {
                chrome_ids.insert(cell.id.as_str());
                let is_simpul = cell.style.get("simpulRole").map(String::as_str) == Some("code");
                code_style = parse_drawio_text_style(&cell.style);
                if !cell.value.is_empty() || is_simpul {
                    fields.insert("code".to_owned(), cell.value.clone());
                }
            }
            Some("logo" | "document-back") => {
                chrome_ids.insert(cell.id.as_str());
            }
            Some("logo-image") => {
                chrome_ids.insert(cell.id.as_str());
                if let Some(img) = cell.style.get("image")
                    && let Some(b64) = img
                        .strip_prefix("data:image/png,")
                        .or_else(|| img.strip_prefix("data:image/png;base64,"))
                    && let Some((_, width, height)) = decode_logo_png_base64(b64)
                {
                    custom_logo = Some(FlowLogo::Png {
                        width,
                        height,
                        data_base64: b64.trim().to_owned(),
                    });
                }
            }
            _ => {
                if cell.vertex && cell.style.get("shape").map(String::as_str) == Some("image") {
                    chrome_ids.insert(cell.id.as_str());
                }
            }
        }
    }

    let swimlane_ids: HashSet<&str> = diagram
        .cells
        .iter()
        .filter(|c| c.vertex && !chrome_ids.contains(c.id.as_str()) && is_swimlane_cell(c))
        .map(|c| c.id.as_str())
        .collect();

    let mut pool_ids: HashSet<&str> = HashSet::new();
    for &lid in &swimlane_ids {
        if let Some(cell) = cells_by_id.get(lid)
            && swimlane_ids.contains(cell.parent.as_str())
        {
            pool_ids.insert(cell.parent.as_str());
        }
    }

    if !fields.contains_key("title") {
        if let Some(pool_title) = pool_ids
            .iter()
            .filter_map(|id| cells_by_id.get(id))
            .map(|c| c.value.trim())
            .find(|v| !v.is_empty())
        {
            fields.insert("title".to_owned(), pool_title.to_owned());
        } else if !diagram.name.is_empty()
            && diagram.name != "Page-1"
            && diagram.name != "Flowchart"
        {
            fields.insert("title".to_owned(), diagram.name.clone());
        }
    }

    let mut lane_cells: Vec<(&RawCell, Rect)> = swimlane_ids
        .iter()
        .filter(|id| !pool_ids.contains(*id))
        .filter_map(|id| cells_by_id.get(id).copied())
        .map(|c| {
            let p = abs_pos.get(c.id.as_str()).copied().unwrap_or(Point::ZERO);
            (
                c,
                Rect::new(p.x, p.y, c.width.max(200.0), c.height.max(40.0)),
            )
        })
        .collect();
    lane_cells.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then_with(|| a.0.id.cmp(&b.0.id)));

    let mut edge_endpoints: HashSet<&str> = HashSet::new();
    for cell in &diagram.cells {
        if cell.edge {
            if let Some(ref s) = cell.source {
                edge_endpoints.insert(s.as_str());
            }
            if let Some(ref t) = cell.target {
                edge_endpoints.insert(t.as_str());
            }
        }
    }

    let mut number_by_step_cell: HashMap<&str, String> = HashMap::new();
    let mut loose_numbers: Vec<(&RawCell, Rect)> = Vec::new();
    let mut doc_by_step_cell: HashMap<&str, String> = HashMap::new();
    let mut doc_count_by_step_cell: HashMap<&str, usize> = HashMap::new();
    let mut loose_docs: Vec<(&RawCell, Rect)> = Vec::new();
    let mut step_cells: Vec<(&RawCell, Rect)> = Vec::new();

    for cell in &diagram.cells {
        if !cell.vertex
            || cell.id == "0"
            || cell.id == "1"
            || chrome_ids.contains(cell.id.as_str())
            || swimlane_ids.contains(cell.id.as_str())
        {
            continue;
        }
        if cell.style.contains_key("edgeLabel") || cell.style.contains_key("group") {
            continue;
        }
        let role = cell_role(cell);
        if role == Some("number") || cell.id.starts_with("number-") {
            if !cell.parent.is_empty() && cell.parent != "1" {
                number_by_step_cell.insert(cell.parent.as_str(), cell.value.clone());
            }
            continue;
        }
        let is_doc = role == Some("document")
            || cell.id.starts_with("document-")
            || cell.style.get("shape").map(String::as_str) == Some("document");
        if is_doc && !edge_endpoints.contains(cell.id.as_str()) {
            let p = abs_pos
                .get(cell.id.as_str())
                .copied()
                .unwrap_or(Point::ZERO);
            let rect = Rect::new(p.x, p.y, cell.width, cell.height);
            if let Some(parent_cell) = cells_by_id.get(cell.parent.as_str())
                && parent_cell.vertex
                && !swimlane_ids.contains(parent_cell.id.as_str())
                && parent_cell.id != "1"
            {
                *doc_count_by_step_cell
                    .entry(parent_cell.id.as_str())
                    .or_insert(0) += 1;
                if !cell.value.trim().is_empty()
                    || !doc_by_step_cell.contains_key(parent_cell.id.as_str())
                {
                    doc_by_step_cell.insert(parent_cell.id.as_str(), cell.value.clone());
                }
            } else {
                loose_docs.push((cell, rect));
            }
            continue;
        }
        if cell.width <= 0.0 || cell.height <= 0.0 {
            continue;
        }
        let p = abs_pos
            .get(cell.id.as_str())
            .copied()
            .unwrap_or(Point::ZERO);
        let rect = Rect::new(p.x, p.y, cell.width, cell.height);

        // Treat tiny floating boxes (like legacy 16x14 step number badges) as step badges rather
        // than standalone steps when they carry short numeric codes.
        if !edge_endpoints.contains(cell.id.as_str())
            && cell.width <= 26.0
            && cell.height <= 30.0
            && cell.value.trim().len() <= 4
        {
            loose_numbers.push((cell, rect));
            continue;
        }
        // Ignore floating text annotations or off-page page tags not wired as steps.
        if cell.style.contains_key("text") && !edge_endpoints.contains(cell.id.as_str()) {
            continue;
        }
        step_cells.push((
            cell,
            Rect::new(p.x, p.y, cell.width.max(20.0), cell.height.max(20.0)),
        ));
    }

    for (num_cell, num_rect) in loose_numbers {
        let matched = step_cells.iter().find(|(_, srect)| {
            let corner = Rect::new(srect.x - 8.0, srect.y - 8.0, 36.0, 32.0);
            num_rect.intersects(corner)
        });
        if let Some((step_cell, _)) = matched
            && !num_cell.value.trim().is_empty()
        {
            number_by_step_cell
                .entry(step_cell.id.as_str())
                .or_insert_with(|| num_cell.value.trim().to_owned());
        }
    }

    for (doc_cell, doc_rect) in loose_docs {
        if let Some(step_suffix) = doc_cell.id.strip_prefix("document-") {
            let target_id = format!("step-{step_suffix}");
            if let Some(target_cell) = cells_by_id.get(target_id.as_str())
                && step_cells.iter().any(|(c, _)| c.id == target_cell.id)
            {
                *doc_count_by_step_cell
                    .entry(target_cell.id.as_str())
                    .or_insert(0) += 1;
                if !doc_cell.value.trim().is_empty()
                    || !doc_by_step_cell.contains_key(target_cell.id.as_str())
                {
                    doc_by_step_cell.insert(target_cell.id.as_str(), doc_cell.value.clone());
                }
                continue;
            }
        }
        let matched = step_cells.iter().find(|(_, srect)| {
            let expected = Rect::new(
                srect.x + srect.width - 66.0,
                srect.y + srect.height - 24.0,
                96.0,
                58.0,
            );
            doc_rect.intersects(expected)
        });
        if let Some((step_cell, _)) = matched {
            *doc_count_by_step_cell
                .entry(step_cell.id.as_str())
                .or_insert(0) += 1;
            if !doc_cell.value.trim().is_empty()
                || !doc_by_step_cell.contains_key(step_cell.id.as_str())
            {
                doc_by_step_cell.insert(step_cell.id.as_str(), doc_cell.value.clone());
            }
        }
    }

    let template = template_for(&template_id);
    let top_y = template.frame.title_height + template.frame.gap;
    let body_min_x = template.frame.lane_header_width;
    let (dx, dy) = compute_frame_offset(&lane_cells, &step_cells, top_y, body_min_x);

    let mut used_lane_ids: HashSet<String> = HashSet::new();
    let mut lane_cell_to_id: HashMap<&str, String> = HashMap::new();
    let mut lanes: Vec<Lane> = Vec::new();
    let mut lane_bands: Vec<(String, f64, f64)> = Vec::new();

    if lane_cells.is_empty() {
        lanes.push(Lane {
            id: "l0".to_owned(),
            name: "Process".to_owned(),
            style: TextStyle::default(),
        });
        lane_bands.push(("l0".to_owned(), top_y, top_y + template.frame.lane_height));
    } else {
        let mut cursor_y = top_y;
        for (idx, (cell, rect)) in lane_cells.iter().enumerate() {
            let base_id = cell
                .id
                .strip_prefix("lane-")
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("l{idx}"), ToOwned::to_owned);
            let lane_id = unique_id(base_id, &mut used_lane_ids);
            let height = rect.height.max(40.0);
            let band_top = cursor_y;
            let band_bottom = cursor_y + height;
            cursor_y = band_bottom;
            lane_cell_to_id.insert(cell.id.as_str(), lane_id.clone());
            lane_bands.push((lane_id.clone(), band_top, band_bottom));
            lanes.push(Lane {
                id: lane_id,
                name: if cell.value.trim().is_empty() {
                    format!("Lane {}", idx + 1)
                } else {
                    cell.value.clone()
                },
                style: parse_drawio_text_style(&cell.style),
            });
        }
    }

    let mut in_deg: HashMap<&str, usize> = HashMap::new();
    let mut out_deg: HashMap<&str, usize> = HashMap::new();
    for cell in &diagram.cells {
        if cell.edge
            && let (Some(s), Some(t)) = (&cell.source, &cell.target)
            && s != t
        {
            *out_deg.entry(s.as_str()).or_insert(0) += 1;
            *in_deg.entry(t.as_str()).or_insert(0) += 1;
        }
    }

    let mut used_step_ids: HashSet<String> = HashSet::new();
    let mut step_cell_to_id: HashMap<&str, String> = HashMap::new();
    let mut raw_steps: Vec<RawPlacedStep> = Vec::with_capacity(step_cells.len());

    for (idx, (cell, rect)) in step_cells.iter().enumerate() {
        let base_id = cell
            .id
            .strip_prefix("step-")
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("s{}", idx + 1), ToOwned::to_owned);
        let step_id = unique_id(base_id, &mut used_step_ids);
        let kind = infer_step_kind(
            cell,
            in_deg.get(cell.id.as_str()).copied().unwrap_or(0),
            out_deg.get(cell.id.as_str()).copied().unwrap_or(0),
        );
        let x = rect.x + dx;
        let y = rect.y + dy;
        let lane = find_owning_lane(
            cell,
            &cells_by_id,
            &lane_cell_to_id,
            &lane_bands,
            y + rect.height / 2.0,
        );
        let number = if matches!(kind, StepKind::Start | StepKind::End) {
            String::new()
        } else {
            number_by_step_cell
                .get(cell.id.as_str())
                .cloned()
                .unwrap_or_default()
        };
        let document = if kind.allows_document() {
            doc_by_step_cell
                .get(cell.id.as_str())
                .filter(|d| !d.is_empty())
                .cloned()
        } else {
            None
        };
        let explicit_doc_style = cell
            .style
            .get("simpulDocStyle")
            .and_then(|v| DocumentStyle::parse_str(v));
        let doc_count = doc_count_by_step_cell
            .get(cell.id.as_str())
            .copied()
            .unwrap_or(0);
        let document_style = if document.is_some() {
            explicit_doc_style.unwrap_or(if doc_count >= 2 {
                DocumentStyle::Multiple
            } else {
                DocumentStyle::Single
            })
        } else {
            DocumentStyle::Single
        };

        let explicit_col = cell
            .style
            .get("simpulCol")
            .and_then(|v| v.parse::<u16>().ok());
        let explicit_track = cell
            .style
            .get("simpulTrack")
            .and_then(|v| v.parse::<u16>().ok());

        step_cell_to_id.insert(cell.id.as_str(), step_id.clone());
        raw_steps.push(RawPlacedStep {
            id: step_id,
            number,
            kind,
            text: cell.value.clone(),
            lane,
            center_x: x + rect.width / 2.0,
            center_y: y + rect.height / 2.0,
            document,
            document_style,
            explicit_col,
            explicit_track,
            style: parse_drawio_text_style(&cell.style),
        });
    }

    let steps = quantize_steps_to_grid(&lanes, raw_steps);

    // Reserve step IDs so imported line IDs stay disjoint (`DisjointStepLineIds`).
    let mut used_line_ids: HashSet<String> = used_step_ids;
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    let mut lines: Vec<Line> = Vec::new();

    for (idx, cell) in diagram.cells.iter().filter(|c| c.edge).enumerate() {
        let (Some(src_raw), Some(tgt_raw)) = (cell.source.as_deref(), cell.target.as_deref())
        else {
            continue;
        };
        let (Some(from_id), Some(to_id)) =
            (step_cell_to_id.get(src_raw), step_cell_to_id.get(tgt_raw))
        else {
            continue;
        };
        if from_id == to_id || !seen_pairs.insert((from_id.clone(), to_id.clone())) {
            continue;
        }

        let from_side = cell
            .style
            .get("simpulFromSide")
            .and_then(|s| Side::parse_str(s));
        let to_side = cell
            .style
            .get("simpulToSide")
            .and_then(|s| Side::parse_str(s));

        let base_id = cell
            .id
            .strip_prefix("line-")
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("e{}", idx + 1), ToOwned::to_owned);
        let line_id = unique_id(base_id, &mut used_line_ids);
        let label = (!cell.value.is_empty()).then(|| cell.value.clone());
        let via = cell
            .style
            .get("simpulVia")
            .map_or_else(Vec::new, |raw| Waypoint::decode_list(raw, '|'));

        lines.push(Line {
            id: line_id,
            from: End {
                step: from_id.clone(),
                side: from_side,
            },
            to: End {
                step: to_id.clone(),
                side: to_side,
            },
            label,
            via,
            style: parse_drawio_text_style(&cell.style),
        });
    }

    let logo = custom_logo;

    let flow = Flow {
        id: if diagram.id.is_empty() {
            "imported".to_owned()
        } else {
            diagram.id
        },
        template: template_id,
        fields,
        logo,
        logo_scale_pct,
        title_style,
        code_style,
        page_breaks,
        spacing: spacing.sanitized(),
        lanes,
        steps,
        lines,
    };

    flow.check_invariants().map_err(FlowError::Validation)?;
    Ok(flow)
}

fn compute_frame_offset(
    lane_cells: &[(&RawCell, Rect)],
    step_cells: &[(&RawCell, Rect)],
    top_y: f64,
    body_min_x: f64,
) -> (f64, f64) {
    if let Some((_, first_lane)) = lane_cells.first() {
        let shift_y = if (first_lane.y - top_y).abs() < 0.5 {
            0.0
        } else {
            top_y - first_lane.y
        };
        let min_step_x = step_cells
            .iter()
            .map(|(_, r)| r.x)
            .fold(f64::INFINITY, f64::min);
        let shift_x = if min_step_x.is_finite() && min_step_x < body_min_x {
            (body_min_x + 32.0) - min_step_x
        } else {
            0.0
        };
        (shift_x, shift_y)
    } else {
        let min_x = step_cells
            .iter()
            .map(|(_, r)| r.x)
            .fold(f64::INFINITY, f64::min);
        let min_y = step_cells
            .iter()
            .map(|(_, r)| r.y)
            .fold(f64::INFINITY, f64::min);
        let shift_x = if min_x.is_finite() && min_x < body_min_x {
            (body_min_x + 32.0) - min_x
        } else {
            0.0
        };
        let shift_y = if min_y.is_finite() {
            (top_y + 32.0) - min_y
        } else {
            0.0
        };
        (shift_x, shift_y)
    }
}

fn compute_abs_positions<'a>(
    cells: &'a [RawCell],
    by_id: &HashMap<&'a str, &'a RawCell>,
) -> HashMap<&'a str, Point> {
    let mut out: HashMap<&'a str, Point> = HashMap::with_capacity(cells.len());
    for cell in cells {
        if cell.id.is_empty() {
            continue;
        }
        let mut x = cell.x;
        let mut y = cell.y;
        let mut cursor = cell.parent.as_str();
        let mut depth = 0usize;
        while !cursor.is_empty() && cursor != "0" && cursor != "1" && depth < 16 {
            let Some(parent) = by_id.get(cursor) else {
                break;
            };
            x += parent.x;
            y += parent.y;
            cursor = parent.parent.as_str();
            depth += 1;
        }
        out.insert(cell.id.as_str(), Point::new(x, y));
    }
    out
}

fn cell_role(cell: &RawCell) -> Option<&str> {
    cell.object_attrs
        .get("simpulRole")
        .map(String::as_str)
        .or_else(|| cell.style.get("simpulRole").map(String::as_str))
        .or(match cell.id.as_str() {
            "title" => Some("title"),
            "code" => Some("code"),
            "logo" => Some("logo"),
            "logo-image" => Some("logo-image"),
            _ => None,
        })
}

fn is_swimlane_cell(cell: &RawCell) -> bool {
    cell.style.contains_key("swimlane")
        || cell.style.get("shape").map(String::as_str) == Some("swimlane")
        || cell.style.get("simpulRole").map(String::as_str) == Some("lane")
}

fn infer_step_kind(cell: &RawCell, in_deg: usize, out_deg: usize) -> StepKind {
    if let Some(tag) = cell.style.get("simpulKind").map(String::as_str) {
        return match tag {
            "decision" => StepKind::Decision,
            "subprocess" => StepKind::Subprocess,
            "start" => StepKind::Start,
            "end" => StepKind::End,
            _ => StepKind::Process,
        };
    }
    let shape = cell.style.get("shape").map_or("", String::as_str);
    if cell.style.contains_key("rhombus")
        || shape == "rhombus"
        || shape == "mxgraph.flowchart.decision"
    {
        return StepKind::Decision;
    }
    if shape == "process" || shape == "mxgraph.flowchart.predefined_process" {
        return StepKind::Subprocess;
    }
    let is_terminal = shape == "mxgraph.dfd.start"
        || shape == "mxgraph.flowchart.terminator"
        || shape == "mxgraph.flowchart.start_1"
        || shape == "mxgraph.flowchart.start_2"
        || cell.style.contains_key("ellipse")
        || shape == "ellipse";
    if is_terminal {
        let lower = cell.value.trim().to_ascii_lowercase();
        let looks_like_end = lower == "end"
            || lower == "finish"
            || lower == "stop"
            || lower == "selesai"
            || (in_deg > 0 && out_deg == 0);
        return if looks_like_end {
            StepKind::End
        } else {
            StepKind::Start
        };
    }
    StepKind::Process
}

fn find_owning_lane(
    cell: &RawCell,
    by_id: &HashMap<&str, &RawCell>,
    lane_cell_to_id: &HashMap<&str, String>,
    lane_bands: &[(String, f64, f64)],
    center_y: f64,
) -> String {
    let mut cursor = cell.parent.as_str();
    let mut depth = 0usize;
    while !cursor.is_empty() && cursor != "0" && cursor != "1" && depth < 16 {
        if let Some(lane_id) = lane_cell_to_id.get(cursor) {
            return lane_id.clone();
        }
        let Some(parent) = by_id.get(cursor) else {
            break;
        };
        cursor = parent.parent.as_str();
        depth += 1;
    }

    for (lane_id, top, bottom) in lane_bands {
        if center_y >= *top && center_y <= *bottom {
            return lane_id.clone();
        }
    }
    lane_bands
        .iter()
        .min_by(|a, b| {
            let da = (center_y - f64::midpoint(a.1, a.2)).abs();
            let db = (center_y - f64::midpoint(b.1, b.2)).abs();
            da.total_cmp(&db)
        })
        .map_or_else(|| "l0".to_owned(), |entry| entry.0.clone())
}

fn unique_id(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}
