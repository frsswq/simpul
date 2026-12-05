//! Native Microsoft Visio `.vsdx` importer reconstructing a validated `Flow`
//! from Visio CFF containers, swimlanes, master shapes, callouts, and `<Connects>`.

use std::collections::{BTreeMap, HashMap, HashSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::edits::best_sides_between;
use crate::geometry::route_all_lines;
use crate::model::{Flow, Lane, Line, Point, Step, StepKind};
use crate::parse::{FlowError, parse_flow_json};
use crate::template::template_for;

use super::package::{extract_solution_xml, part_text, unzip_parts};
use super::parse::{ParsedPage, parse_first_page};
use super::resolve::{
    ResolvedShape, clean_visio_text, compute_frame_offset, extract_connector_bends,
    extract_group_heading, find_callout_target, group_connects, infer_step_kind, is_cff_container,
    is_connector, is_structural_chrome, is_swimlane, is_swimlane_list, nearest_lane_band,
    points_match, resolve_connector_end, resolve_shape, round2, unique_id,
};

/// Read any Microsoft Visio `.vsdx` archive natively into a validated `Flow`.
///
/// Native Visio shapes, CFF swimlanes, master types, and `<Connects>` are always the
/// source of truth so edits made in Microsoft Visio are preserved. Falls back to legacy
/// `<SolutionXML Name="simpul">` only if no native flowchart shapes are present.
pub fn read_vsdx(bytes: &[u8]) -> Result<Flow, FlowError> {
    let parts = unzip_parts(bytes)
        .map_err(|err| FlowError::Validation(format!("could not read Visio archive: {err}")))?;

    let parsed = parse_first_page(&parts)
        .map_err(|err| FlowError::Validation(format!("could not parse Visio page: {err}")))?;

    let flow = build_flow_from_page(parsed)?;
    if flow.steps.is_empty()
        && let Ok(doc_xml) = part_text(&parts, "visio/document.xml")
        && let Ok(Some(encoded)) = extract_solution_xml(&doc_xml)
    {
        let decoded = STANDARD
            .decode(encoded.trim().as_bytes())
            .map_err(|err| FlowError::Validation(format!("corrupt Simpul Visio payload: {err}")))?;
        let json = String::from_utf8(decoded).map_err(|_| {
            FlowError::Validation("invalid UTF-8 in Simpul Visio payload".to_owned())
        })?;
        return parse_flow_json(&json);
    }

    Ok(flow)
}

fn build_flow_from_page(page: ParsedPage) -> Result<Flow, FlowError> {
    let resolved: Vec<ResolvedShape<'_>> = page
        .shapes
        .iter()
        .map(|raw| resolve_shape(raw, &page.masters, page.page_height_in))
        .collect();
    let by_sheet: HashMap<usize, &ResolvedShape<'_>> =
        resolved.iter().map(|s| (s.raw.id, s)).collect();

    let mut flow_id = "imported".to_owned();
    let mut template_id = "sop".to_owned();
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut chrome_sheets: HashSet<usize> = HashSet::new();
    let mut ordered_lane_sheets: Vec<usize> = Vec::new();
    let mut lane_sheets: Vec<&ResolvedShape<'_>> = Vec::new();

    for shape in &resolved {
        if is_cff_container(shape) {
            chrome_sheets.insert(shape.raw.id);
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
            for (k, v) in &shape.raw.props {
                if let Some(field_key) = k.strip_prefix("SimpulField_") {
                    fields.insert(field_key.to_owned(), v.clone());
                }
            }
            let title = extract_group_heading(shape.raw);
            if !title.is_empty() {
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
                let code_txt = clean_visio_text(&shape.raw.text);
                if !code_txt.is_empty() {
                    fields.insert("code".to_owned(), code_txt);
                }
            }
        } else if is_swimlane(shape) {
            lane_sheets.push(shape);
        }
    }

    if !fields.contains_key("title")
        && !page.page_name.is_empty()
        && page.page_name != "Page-1"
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

    let template = template_for(&template_id);
    let top_y = template.frame.title_height + template.frame.gap;
    let body_min_x = template.frame.lane_header_width;
    let (dx, dy) = compute_frame_offset(&lane_sheets, &step_shapes, top_y, body_min_x);

    let mut used_lane_ids: HashSet<String> = HashSet::new();
    let mut lane_sheet_to_id: HashMap<usize, String> = HashMap::new();
    let mut lanes: Vec<Lane> = Vec::new();
    let mut lane_bands: Vec<(String, f64, f64)> = Vec::new();

    if lane_sheets.is_empty() {
        let max_bottom = step_shapes
            .iter()
            .map(|s| s.rect.y + dy + s.rect.height)
            .fold(top_y + template.frame.lane_height, f64::max);
        let height = round2((max_bottom - top_y + 32.0).max(template.frame.lane_height));
        lanes.push(Lane {
            id: "l0".to_owned(),
            name: "Process".to_owned(),
            height,
        });
        lane_bands.push(("l0".to_owned(), top_y, top_y + height));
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
            lanes.push(Lane {
                id: lane_id,
                name,
                height,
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
    let mut steps: Vec<Step> = Vec::with_capacity(step_shapes.len());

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
        let lane = member_to_lane_sheet
            .get(&shape.raw.id)
            .and_then(|ls| lane_sheet_to_id.get(ls))
            .cloned()
            .unwrap_or_else(|| nearest_lane_band(&lane_bands, y + height / 2.0));
        let pinned = shape.raw.props.get("SimpulPinned").map(String::as_str) == Some("1");
        let idx = steps.len();
        step_sheet_to_id.insert(shape.raw.id, step_id.clone());
        step_id_to_idx.insert(step_id.clone(), idx);
        step_sheet_to_idx.insert(shape.raw.id, idx);
        steps.push(Step {
            id: step_id,
            number: String::new(),
            kind,
            text: clean_visio_text(&shape.raw.text),
            lane,
            x,
            y,
            width,
            height,
            document: None,
            pinned,
        });
    }

    for badge in badge_shapes {
        let text = clean_visio_text(&badge.raw.text);
        if text.is_empty() {
            continue;
        }
        if let Some(step_idx) =
            find_callout_target(badge, &step_sheet_to_idx, &step_id_to_idx, &steps, dx, dy)
            && !matches!(steps[step_idx].kind, StepKind::Start | StepKind::End)
        {
            steps[step_idx].number = text;
        }
    }

    for doc in doc_shapes {
        let text = clean_visio_text(&doc.raw.text);
        if text.is_empty() {
            continue;
        }
        if let Some(step_idx) =
            find_callout_target(doc, &step_sheet_to_idx, &step_id_to_idx, &steps, dx, dy)
            && steps[step_idx].kind.allows_document()
        {
            steps[step_idx].document = Some(text);
        }
    }

    let mut used_line_ids: HashSet<String> = HashSet::new();
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut candidate_auto_points: Vec<Option<Vec<Point>>> = Vec::new();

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
        let (Some(&from_idx), Some(&to_idx)) = (
            step_sheet_to_idx.get(&begin_rec.to_sheet),
            step_sheet_to_idx.get(&end_rec.to_sheet),
        ) else {
            continue;
        };
        let from_step = &steps[from_idx];
        let to_step = &steps[to_idx];
        let (fallback_from, fallback_to) = best_sides_between(from_step, to_step);

        let from_end = resolve_connector_end(
            begin_rec,
            by_sheet.get(&begin_rec.to_sheet).copied(),
            from_step,
            shape.raw.begin_x,
            shape.raw.begin_y,
            page.page_height_in,
            dx,
            dy,
            fallback_from,
        );
        let to_end = resolve_connector_end(
            end_rec,
            by_sheet.get(&end_rec.to_sheet).copied(),
            to_step,
            shape.raw.end_x,
            shape.raw.end_y,
            page.page_height_in,
            dx,
            dy,
            fallback_to,
        );

        let bends = extract_connector_bends(shape.raw, page.page_height_in, dx, dy);
        let pinned_prop = shape.raw.props.get("SimpulPinned").map(String::as_str);
        let (via, pinned, deferred) = match pinned_prop {
            Some("1") => {
                let has_via = !bends.is_empty();
                (bends, has_via, None)
            }
            _ => (Vec::new(), false, Some(bends)),
        };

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

        lines.push(Line {
            id: line_id,
            from: from_end,
            to: to_end,
            label,
            via,
            pinned,
        });
        candidate_auto_points.push(deferred);
    }

    let mut flow = Flow {
        id: flow_id,
        template: template_id,
        fields,
        lanes,
        steps,
        lines,
    };

    if candidate_auto_points.iter().any(Option::is_some) {
        let auto_paths = route_all_lines(&flow);
        for (idx, maybe_pts) in candidate_auto_points.into_iter().enumerate() {
            if let Some(pts) = maybe_pts
                && !pts.is_empty()
            {
                let expected: &[Point] = if auto_paths[idx].len() > 2 {
                    &auto_paths[idx][1..auto_paths[idx].len() - 1]
                } else {
                    &[]
                };
                if !points_match(&pts, expected) {
                    flow.lines[idx].via = pts;
                    flow.lines[idx].pinned = true;
                }
            }
        }
    }

    flow.check_invariants().map_err(FlowError::Validation)?;
    Ok(flow)
}
