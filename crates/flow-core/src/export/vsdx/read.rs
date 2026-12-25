//! Native Microsoft Visio `.vsdx` importer reconstructing a validated strict-grid `Flow`
//! from Visio CFF containers, swimlanes, master shapes, callouts, and `<Connects>`.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::model::{
    DEFAULT_LOGO_SCALE_PCT, DocumentStyle, End, Flow, Lane, LayoutSpacing, Line,
    MAX_ANCHOR_PERMILLE, MAX_LABEL_OFFSET_PX, MAX_LOGO_SCALE_PCT, MIN_ANCHOR_PERMILLE,
    MIN_LOGO_SCALE_PCT, Rect, Side, StepKind, TextStyle, Waypoint,
};
use crate::pagination::decode_page_breaks;
use crate::parse::FlowError;
use crate::quantize::{RawPlacedStep, detect_spanned_lanes, quantize_steps_to_grid};
use crate::template::SOP_TEMPLATE;
use crate::workbook::{Sheet, Workbook, default_sheet_name, is_default_sheet_name};

use super::media::extract_logo_from_vsdx;
use super::package::{Parts, unzip_parts};
use super::parse::{MasterDefaults, ParsedPage, parse_all_pages};
use super::resolve::{
    ResolvedShape, clean_visio_text, compute_frame_offset, extract_group_heading,
    find_callout_target, group_connects, infer_step_kind, is_cff_container, is_connector,
    is_structural_chrome, is_swimlane, is_swimlane_list, nearest_lane_band, resolve_shape, round2,
    unique_id,
};

fn is_simpul_split_page(page: &ParsedPage) -> bool {
    page.shapes
        .iter()
        .any(|shape| shape.props.get("SimpulSplitPage").map(String::as_str) == Some("1"))
}

/// Read any Microsoft Visio `.vsdx` archive natively into a validated strict-grid `Flow`.
///
/// Native Visio shapes, CFF swimlanes, master types, and `<Connects>` are always the
/// source of truth so edits made in Microsoft Visio are preserved.
pub fn read_vsdx(bytes: &[u8]) -> Result<Flow, FlowError> {
    let parts = unzip_parts(bytes)
        .map_err(|err| FlowError::Validation(format!("could not read Visio archive: {err}")))?;
    let parsed_wb = parse_all_pages(&parts)
        .map_err(|err| FlowError::Validation(format!("could not parse Visio page: {err}")))?;
    let chosen = parsed_wb
        .pages
        .iter()
        .position(|p| !is_simpul_split_page(p))
        .unwrap_or(0);
    let parsed = parsed_wb
        .pages
        .into_iter()
        .nth(chosen)
        .ok_or_else(|| FlowError::Validation("Visio archive has no pages".to_owned()))?;
    build_flow_from_page(parsed, &parsed_wb.masters, &parts)
}

/// Read every editable foreground page of a Microsoft Visio `.vsdx` archive into a multi-sheet
/// [`Workbook`], ignoring Simpul-generated split pages (`SimpulSplitPage="1"`) when full sheets exist.
pub(crate) fn read_workbook_vsdx(bytes: &[u8]) -> Result<Workbook, FlowError> {
    let parts = unzip_parts(bytes)
        .map_err(|err| FlowError::Validation(format!("could not read Visio archive: {err}")))?;
    let parsed_wb = parse_all_pages(&parts)
        .map_err(|err| FlowError::Validation(format!("could not parse Visio pages: {err}")))?;
    let has_non_split = parsed_wb.pages.iter().any(|p| !is_simpul_split_page(p));
    let pages: Vec<ParsedPage> = if has_non_split {
        parsed_wb
            .pages
            .into_iter()
            .filter(|p| !is_simpul_split_page(p))
            .collect()
    } else {
        parsed_wb.pages
    };

    let mut sheets = Vec::with_capacity(pages.len());
    for (idx, parsed) in pages.into_iter().enumerate() {
        let raw_name = parsed.page_name.trim().to_owned();
        let name = if raw_name.is_empty() {
            default_sheet_name(idx + 1)
        } else {
            raw_name
        };
        let flow = build_flow_from_page(parsed, &parsed_wb.masters, &parts)?;
        sheets.push(Sheet {
            id: format!("sheet-{}", idx + 1),
            name,
            flow,
        });
    }

    let wb = Workbook {
        sheets,
        active_sheet: 0,
    };
    wb.check_invariants().map_err(FlowError::Validation)?;
    Ok(wb)
}

fn parse_vsdx_text_style_with_prefix(props: &BTreeMap<String, String>, prefix: &str) -> TextStyle {
    let font = props.get(&format!("{prefix}Font")).cloned();
    let size = props
        .get(&format!("{prefix}FontSize"))
        .and_then(|s| s.trim().parse::<u16>().ok());
    let bold = props.get(&format!("{prefix}Bold")).and_then(|s| {
        match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        }
    });
    TextStyle { font, size, bold }.sanitized()
}

fn parse_vsdx_text_style(props: &BTreeMap<String, String>) -> TextStyle {
    parse_vsdx_text_style_with_prefix(props, "Simpul")
}

fn build_flow_from_page(
    page: ParsedPage,
    masters: &HashMap<String, MasterDefaults>,
    parts: &Parts,
) -> Result<Flow, FlowError> {
    let resolved: Vec<ResolvedShape<'_>> = page
        .shapes
        .iter()
        .map(|raw| resolve_shape(raw, masters, page.page_height_in))
        .collect();

    let mut flow_id = "imported".to_owned();
    let mut template_id = "sop".to_owned();
    let mut page_breaks: Option<Vec<u16>> = None;
    let mut spacing = LayoutSpacing::default();
    let mut logo_scale_pct: Option<u16> = None;
    let mut title_style = TextStyle::default();
    let mut code_style = TextStyle::default();
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut chrome_sheets: HashSet<usize> = HashSet::new();
    let mut ordered_lane_sheets: Vec<usize> = Vec::new();
    let mut lane_sheets: Vec<&ResolvedShape<'_>> = Vec::new();

    for shape in &resolved {
        if is_cff_container(shape) {
            chrome_sheets.insert(shape.raw.id);
            let is_simpul = shape.raw.props.contains_key("SimpulTemplate");
            if let Some(id) = shape.raw.props.get("SimpulFlowId")
                && !id.is_empty()
            {
                flow_id.clone_from(id);
            }
            if let Some(t) = shape.raw.props.get("SimpulTemplate")
                && !t.is_empty()
            {
                template_id.clone_from(t);
            }
            if let Some(raw_breaks) = shape.raw.props.get("SimpulPageBreaks") {
                page_breaks = decode_page_breaks(raw_breaks);
            }
            if let Some(raw_h) = shape.raw.props.get("SimpulSpacingH")
                && let Ok(h) = raw_h.trim().parse::<u16>()
            {
                spacing.horizontal = Some(h);
            }
            if let Some(raw_v) = shape.raw.props.get("SimpulSpacingV")
                && let Ok(v) = raw_v.trim().parse::<u16>()
            {
                spacing.vertical = Some(v);
            }
            if let Some(raw_ml) = shape.raw.props.get("SimpulMarginL")
                && let Ok(ml) = raw_ml.trim().parse::<u16>()
            {
                spacing.left_margin = Some(ml);
            }
            if let Some(raw_mr) = shape.raw.props.get("SimpulMarginR")
                && let Ok(mr) = raw_mr.trim().parse::<u16>()
            {
                spacing.right_margin = Some(mr);
            }
            if let Some(raw_cg) = shape.raw.props.get("SimpulColGaps") {
                spacing.col_gaps = LayoutSpacing::decode_col_gaps(raw_cg);
            }
            if let Some(raw_rg) = shape.raw.props.get("SimpulRowGaps") {
                spacing.row_gaps = LayoutSpacing::decode_row_gaps(raw_rg);
            }
            if let Some(raw_ls) = shape.raw.props.get("SimpulLogoScale")
                && let Ok(ls) = raw_ls.trim().parse::<u16>()
            {
                logo_scale_pct = Some(ls.clamp(MIN_LOGO_SCALE_PCT, MAX_LOGO_SCALE_PCT))
                    .filter(|&v| v != DEFAULT_LOGO_SCALE_PCT);
            }
            title_style = parse_vsdx_text_style_with_prefix(&shape.raw.props, "SimpulTitle");
            for (k, v) in &shape.raw.props {
                if let Some(field_key) = k.strip_prefix("SimpulField_") {
                    fields.insert(field_key.to_owned(), v.clone());
                }
            }
            let title = extract_group_heading(shape.raw);
            if !title.is_empty() || is_simpul {
                fields.insert("title".to_owned(), title);
            }
        } else if is_swimlane_list(shape) {
            chrome_sheets.insert(shape.raw.id);
            for (code, refs) in &shape.depends {
                if *code == 2 && ordered_lane_sheets.is_empty() {
                    ordered_lane_sheets.clone_from(refs);
                }
            }
        } else if is_structural_chrome(shape) {
            chrome_sheets.insert(shape.raw.id);
            if shape.raw.props.get("SimpulRole").map(String::as_str) == Some("code") {
                code_style = parse_vsdx_text_style(&shape.raw.props);
                let code_txt = clean_visio_text(&shape.raw.text);
                fields.insert("code".to_owned(), code_txt);
            }
        } else if is_swimlane(shape) {
            lane_sheets.push(shape);
        }
    }

    if !fields.contains_key("title")
        && !page.page_name.is_empty()
        && !is_default_sheet_name(&page.page_name)
        && page.page_name != "Flowchart"
    {
        fields.insert("title".to_owned(), page.page_name.clone());
    }

    if ordered_lane_sheets.is_empty() {
        lane_sheets.sort_by(|a, b| {
            a.rect
                .y
                .total_cmp(&b.rect.y)
                .then_with(|| a.raw.id.cmp(&b.raw.id))
        });
    } else {
        let rank: HashMap<usize, usize> = ordered_lane_sheets
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();
        lane_sheets.sort_by(|a, b| {
            let ra = rank.get(&a.raw.id).copied().unwrap_or(usize::MAX);
            let rb = rank.get(&b.raw.id).copied().unwrap_or(usize::MAX);
            ra.cmp(&rb)
                .then_with(|| a.rect.y.total_cmp(&b.rect.y))
                .then_with(|| a.raw.id.cmp(&b.raw.id))
        });
    }

    let lane_sheet_set: HashSet<usize> = lane_sheets.iter().map(|s| s.raw.id).collect();
    let mut member_to_lane_sheet: HashMap<usize, usize> = HashMap::new();
    for lane in &lane_sheets {
        for (code, refs) in &lane.depends {
            if *code == 1 {
                for &member_id in refs {
                    member_to_lane_sheet.insert(member_id, lane.raw.id);
                }
            }
        }
    }
    for shape in &resolved {
        for (code, refs) in &shape.depends {
            if *code == 4 {
                for &container_id in refs {
                    if lane_sheet_set.contains(&container_id) {
                        member_to_lane_sheet
                            .entry(shape.raw.id)
                            .or_insert(container_id);
                    }
                }
            }
        }
    }

    let mut connector_sheets: HashSet<usize> = HashSet::new();
    let mut connected_targets: HashSet<usize> = HashSet::new();
    for c in &page.connects {
        connector_sheets.insert(c.from_sheet);
        connected_targets.insert(c.to_sheet);
    }
    for shape in &resolved {
        if is_connector(shape) {
            connector_sheets.insert(shape.raw.id);
        }
    }

    let mut badge_shapes: Vec<&ResolvedShape<'_>> = Vec::new();
    let mut doc_shapes: Vec<&ResolvedShape<'_>> = Vec::new();
    let mut step_shapes: Vec<&ResolvedShape<'_>> = Vec::new();

    for shape in &resolved {
        let sid = shape.raw.id;
        if chrome_sheets.contains(&sid)
            || lane_sheet_set.contains(&sid)
            || connector_sheets.contains(&sid)
        {
            continue;
        }
        let role = shape.raw.props.get("SimpulRole").map(String::as_str);
        if role == Some("document-back") {
            continue;
        }
        if role == Some("number") {
            badge_shapes.push(shape);
            continue;
        }
        let is_doc_master = shape.master_name.eq_ignore_ascii_case("Document");
        if role == Some("document") || (is_doc_master && !connected_targets.contains(&sid)) {
            doc_shapes.push(shape);
            continue;
        }
        if shape.rect.width <= 0.0 || shape.rect.height <= 0.0 {
            continue;
        }
        step_shapes.push(shape);
    }

    let template = &SOP_TEMPLATE;
    let top_y = template.frame.title_height + template.frame.gap;
    let body_min_x = template.frame.lane_header_width;
    let (dx, dy) = compute_frame_offset(&lane_sheets, &step_shapes, top_y, body_min_x);

    let mut used_lane_ids: HashSet<String> = HashSet::new();
    let mut lane_sheet_to_id: HashMap<usize, String> = HashMap::new();
    let mut lanes: Vec<Lane> = Vec::new();
    let mut lane_bands: Vec<(String, f64, f64)> = Vec::new();

    if lane_sheets.is_empty() {
        lanes.push(Lane {
            id: "l0".to_owned(),
            name: "Process".to_owned(),
            style: TextStyle::default(),
        });
        lane_bands.push(("l0".to_owned(), top_y, top_y + template.frame.lane_height));
    } else {
        let mut cursor_y = top_y;
        for (idx, lane) in lane_sheets.iter().enumerate() {
            let base_id = lane
                .raw
                .props
                .get("LaneId")
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("l{idx}"));
            let lane_id = unique_id(base_id, &mut used_lane_ids);
            let height = round2(lane.rect.height.max(40.0));
            let band_top = cursor_y;
            let band_bottom = cursor_y + height;
            cursor_y = band_bottom;
            lane_sheet_to_id.insert(lane.raw.id, lane_id.clone());
            lane_bands.push((lane_id.clone(), band_top, band_bottom));

            let mut name = extract_group_heading(lane.raw);
            if name.is_empty()
                && let Some(vh) = lane.raw.user.get("visHeadingText")
            {
                name = clean_visio_text(vh);
            }
            if name.is_empty() {
                name = format!("Lane {}", idx + 1);
            }
            let style = parse_vsdx_text_style(&lane.raw.props);
            lanes.push(Lane {
                id: lane_id,
                name,
                style,
            });
        }
    }

    let conn_map = group_connects(&page.connects);
    let mut in_deg: HashMap<usize, usize> = HashMap::new();
    let mut out_deg: HashMap<usize, usize> = HashMap::new();
    for endpoints in conn_map.values() {
        if let (Some(b), Some(e)) = (&endpoints.begin, &endpoints.end)
            && b.to_sheet != e.to_sheet
        {
            *out_deg.entry(b.to_sheet).or_insert(0) += 1;
            *in_deg.entry(e.to_sheet).or_insert(0) += 1;
        }
    }

    let mut used_step_ids: HashSet<String> = HashSet::new();
    let mut step_sheet_to_id: HashMap<usize, String> = HashMap::new();
    let mut step_id_to_idx: HashMap<String, usize> = HashMap::new();
    let mut step_sheet_to_idx: HashMap<usize, usize> = HashMap::new();
    let mut step_rects: Vec<Rect> = Vec::with_capacity(step_shapes.len());
    let mut raw_steps: Vec<RawPlacedStep> = Vec::with_capacity(step_shapes.len());

    for shape in &step_shapes {
        let base_id = shape
            .raw
            .props
            .get("StepId")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("s{}", shape.raw.id));
        let step_id = unique_id(base_id, &mut used_step_ids);
        let kind = infer_step_kind(
            shape,
            in_deg.get(&shape.raw.id).copied().unwrap_or(0),
            out_deg.get(&shape.raw.id).copied().unwrap_or(0),
        );
        let x = round2(shape.rect.x + dx);
        let y = round2(shape.rect.y + dy);
        let width = round2(shape.rect.width.max(20.0));
        let height = round2(shape.rect.height.max(20.0));
        let (lane, end_lane) = if let Some(el) = shape
            .raw
            .props
            .get("SimpulEndLane")
            .filter(|s| !s.is_empty())
        {
            let start = shape
                .raw
                .props
                .get("SimpulLane")
                .filter(|s| !s.is_empty())
                .cloned()
                .or_else(|| {
                    member_to_lane_sheet
                        .get(&shape.raw.id)
                        .and_then(|ls| lane_sheet_to_id.get(ls))
                        .cloned()
                })
                .unwrap_or_else(|| nearest_lane_band(&lane_bands, y + 10.0));
            (start, Some(el.clone()))
        } else if kind.allows_document()
            && let Some(spanned) = detect_spanned_lanes(&lane_bands, y, y + height)
        {
            spanned
        } else {
            let l = member_to_lane_sheet
                .get(&shape.raw.id)
                .and_then(|ls| lane_sheet_to_id.get(ls))
                .cloned()
                .unwrap_or_else(|| nearest_lane_band(&lane_bands, y + height / 2.0));
            (l, None)
        };
        let explicit_col = shape
            .raw
            .props
            .get("SimpulCol")
            .and_then(|v| v.parse::<u16>().ok());
        let explicit_track = shape
            .raw
            .props
            .get("SimpulTrack")
            .and_then(|v| v.parse::<u16>().ok());
        let explicit_end_track = shape
            .raw
            .props
            .get("SimpulEndTrack")
            .and_then(|v| v.parse::<u16>().ok());
        let document_style = shape
            .raw
            .props
            .get("SimpulDocStyle")
            .and_then(|v| DocumentStyle::parse_str(v))
            .unwrap_or(DocumentStyle::Single);

        let idx = raw_steps.len();
        step_sheet_to_id.insert(shape.raw.id, step_id.clone());
        step_id_to_idx.insert(step_id.clone(), idx);
        step_sheet_to_idx.insert(shape.raw.id, idx);
        step_rects.push(Rect::new(x, y, width, height));
        raw_steps.push(RawPlacedStep {
            id: step_id,
            number: String::new(),
            kind,
            text: clean_visio_text(&shape.raw.text),
            lane,
            end_lane,
            center_x: x + width / 2.0,
            center_y: y + height / 2.0,
            document: None,
            document_style,
            explicit_col,
            explicit_track,
            explicit_end_track,
            style: parse_vsdx_text_style(&shape.raw.props),
        });
    }

    for badge in badge_shapes {
        let text = clean_visio_text(&badge.raw.text);
        if text.is_empty() {
            continue;
        }
        if let Some(step_idx) = find_callout_target(
            badge,
            &step_sheet_to_idx,
            &step_id_to_idx,
            &step_rects,
            dx,
            dy,
        ) && !matches!(raw_steps[step_idx].kind, StepKind::Start | StepKind::End)
        {
            raw_steps[step_idx].number = text;
        }
    }

    for doc in doc_shapes {
        let text = clean_visio_text(&doc.raw.text);
        if text.is_empty() {
            continue;
        }
        if let Some(step_idx) = find_callout_target(
            doc,
            &step_sheet_to_idx,
            &step_id_to_idx,
            &step_rects,
            dx,
            dy,
        ) && raw_steps[step_idx].kind.allows_document()
        {
            raw_steps[step_idx].document = Some(text);
        }
    }

    let steps = quantize_steps_to_grid(&lanes, raw_steps);

    // Reserve step IDs so imported line IDs stay disjoint (`DisjointStepLineIds`).
    let mut used_line_ids: HashSet<String> = used_step_ids;
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    let mut lines: Vec<Line> = Vec::new();

    for shape in &resolved {
        if !connector_sheets.contains(&shape.raw.id) {
            continue;
        }
        let Some(endpoints) = conn_map.get(&shape.raw.id) else {
            continue;
        };
        let (Some(begin_rec), Some(end_rec)) = (&endpoints.begin, &endpoints.end) else {
            continue;
        };
        let (Some(from_id), Some(to_id)) = (
            step_sheet_to_id.get(&begin_rec.to_sheet),
            step_sheet_to_id.get(&end_rec.to_sheet),
        ) else {
            continue;
        };
        if from_id == to_id || !seen_pairs.insert((from_id.clone(), to_id.clone())) {
            continue;
        }

        let from_side = shape
            .raw
            .props
            .get("SimpulFromSide")
            .and_then(|s| Side::parse_str(s));
        let to_side = shape
            .raw
            .props
            .get("SimpulToSide")
            .and_then(|s| Side::parse_str(s));
        let from_anchor = shape
            .raw
            .props
            .get("SimpulFromAnchor")
            .and_then(|s| s.parse::<u16>().ok())
            .map(|a| a.clamp(MIN_ANCHOR_PERMILLE, MAX_ANCHOR_PERMILLE));
        let to_anchor = shape
            .raw
            .props
            .get("SimpulToAnchor")
            .and_then(|s| s.parse::<u16>().ok())
            .map(|a| a.clamp(MIN_ANCHOR_PERMILLE, MAX_ANCHOR_PERMILLE));

        let base_id = shape
            .raw
            .props
            .get("LineId")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("e{}", shape.raw.id));
        let line_id = unique_id(base_id, &mut used_line_ids);
        let label_txt = clean_visio_text(&shape.raw.text);
        let label = (!label_txt.is_empty()).then_some(label_txt);
        let via = shape
            .raw
            .props
            .get("SimpulVia")
            .map_or_else(Vec::new, |raw| Waypoint::decode_list(raw, ';'));
        let label_offset = shape
            .raw
            .props
            .get("SimpulLabelOffset")
            .and_then(|raw| Waypoint::decode_one(raw))
            .map(|wp| {
                Waypoint::new(
                    wp.x.clamp(-MAX_LABEL_OFFSET_PX, MAX_LABEL_OFFSET_PX),
                    wp.y.clamp(-MAX_LABEL_OFFSET_PX, MAX_LABEL_OFFSET_PX),
                )
            })
            .filter(|wp| wp.x != 0 || wp.y != 0);

        lines.push(Line {
            id: line_id,
            from: End {
                step: from_id.clone(),
                side: from_side,
                anchor: from_anchor,
            },
            to: End {
                step: to_id.clone(),
                side: to_side,
                anchor: to_anchor,
            },
            label,
            label_offset,
            via,
            style: parse_vsdx_text_style(&shape.raw.props),
        });
    }

    let logo = extract_logo_from_vsdx(&resolved, parts, &page.page_path);
    let mut spacing = spacing.sanitized();
    crate::edits::prune_spacing_for_flow(&lanes, &steps, &mut spacing);
    let flow = Flow {
        id: flow_id,
        template: template_id,
        fields,
        logo,
        logo_scale_pct,
        title_style,
        code_style,
        page_breaks,
        spacing,
        lanes,
        steps,
        lines,
    };

    flow.check_invariants().map_err(FlowError::Validation)?;
    Ok(flow)
}
