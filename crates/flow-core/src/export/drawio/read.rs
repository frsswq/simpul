//! Reconstruct a validated `Flow` from parsed native draw.io cells.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::edits::best_sides_between;
use crate::geometry::{document_box, route_all_lines};
use crate::model::{End, Flow, Lane, Line, Point, Rect, Side, Step, StepKind};
use crate::parse::FlowError;
use crate::template::template_for;

use super::parse::{ParsedDiagram, RawCell, parse_first_diagram};

/// Read any draw.io (`.drawio`) diagram natively into a validated `Flow`.
///
/// Supports both uncompressed `<mxGraphModel>` XML and diagrams.net's default
/// base64 + raw-deflate + URL-encoded `<diagram>` payload.
pub fn read_drawio(xml: &str) -> Result<Flow, FlowError> {
    let diagram = parse_first_diagram(xml)?;
    build_flow_from_diagram(diagram)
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
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut chrome_ids: HashSet<&str> = HashSet::new();

    for cell in &diagram.cells {
        match cell_role(cell) {
            Some("title") => {
                chrome_ids.insert(cell.id.as_str());
                if let Some(t) = cell.object_attrs.get("simpulTemplate")
                    && !t.is_empty()
                {
                    template_id.clone_from(t);
                }
                if !cell.value.is_empty() {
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
                if !cell.value.is_empty() {
                    fields.insert("code".to_owned(), cell.value.clone());
                }
            }
            Some("logo" | "logo-image") => {
                chrome_ids.insert(cell.id.as_str());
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
    let mut doc_by_step_cell: HashMap<&str, String> = HashMap::new();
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
        let role = cell_role(cell);
        if role == Some("number") || cell.id.starts_with("number-") {
            if !cell.parent.is_empty() {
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
                doc_by_step_cell.insert(parent_cell.id.as_str(), cell.value.clone());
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
        step_cells.push((
            cell,
            Rect::new(p.x, p.y, cell.width.max(20.0), cell.height.max(20.0)),
        ));
    }

    for (doc_cell, doc_rect) in loose_docs {
        if let Some(step_suffix) = doc_cell.id.strip_prefix("document-") {
            let target_id = format!("step-{step_suffix}");
            if let Some(target_cell) = cells_by_id.get(target_id.as_str())
                && step_cells.iter().any(|(c, _)| c.id == target_cell.id)
            {
                doc_by_step_cell.insert(target_cell.id.as_str(), doc_cell.value.clone());
                continue;
            }
        }
        let matched = step_cells.iter().find(|(_, srect)| {
            let expected = Rect::new(
                srect.x + srect.width - 66.0,
                srect.y + srect.height - 20.0,
                88.0,
                50.0,
            );
            doc_rect.intersects(expected)
        });
        if let Some((step_cell, _)) = matched {
            doc_by_step_cell.insert(step_cell.id.as_str(), doc_cell.value.clone());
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
        let max_bottom = step_cells
            .iter()
            .map(|(_, r)| r.y + dy + r.height)
            .fold(top_y + template.frame.lane_height, f64::max);
        let height = (max_bottom - top_y + 32.0).max(template.frame.lane_height);
        lanes.push(Lane {
            id: "l0".to_owned(),
            name: "Process".to_owned(),
            height,
        });
        lane_bands.push(("l0".to_owned(), top_y, top_y + height));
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
                height,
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
    let mut steps: Vec<Step> = Vec::with_capacity(step_cells.len());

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
        let pinned = cell.style.get("simpulPinned").map(String::as_str) == Some("1");
        step_cell_to_id.insert(cell.id.as_str(), step_id.clone());
        steps.push(Step {
            id: step_id,
            number,
            kind,
            text: cell.value.clone(),
            lane,
            x,
            y,
            width: rect.width,
            height: rect.height,
            document,
            pinned,
        });
    }

    let step_map: HashMap<&str, &Step> = steps.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut used_line_ids: HashSet<String> = HashSet::new();
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut candidate_auto_points: Vec<Option<Vec<Point>>> = Vec::new();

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
        let (Some(from_step), Some(to_step)) =
            (step_map.get(from_id.as_str()), step_map.get(to_id.as_str()))
        else {
            continue;
        };

        let (fallback_from, fallback_to) = best_sides_between(from_step, to_step);
        let (from_side, from_at) =
            parse_port(&cell.style, "exitX", "exitY").unwrap_or((fallback_from, 0.5));
        let (to_side, to_at) =
            parse_port(&cell.style, "entryX", "entryY").unwrap_or((fallback_to, 0.5));

        let shifted_points: Vec<Point> = cell
            .points
            .iter()
            .map(|pt| Point::new(pt.x + dx, pt.y + dy))
            .collect();

        let is_explicit_pinned = cell.style.get("simpulPinned").map(String::as_str) == Some("1");
        let is_marked_auto = cell.style.get("simpulAuto").map(String::as_str) == Some("1");

        let (via, pinned, deferred_check) = if is_explicit_pinned {
            let has_via = !shifted_points.is_empty();
            (shifted_points, has_via, None)
        } else if is_marked_auto {
            (Vec::new(), false, Some(shifted_points))
        } else {
            let has_via = !shifted_points.is_empty();
            (shifted_points, has_via, None)
        };

        let base_id = cell
            .id
            .strip_prefix("line-")
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("e{}", idx + 1), ToOwned::to_owned);
        let line_id = unique_id(base_id, &mut used_line_ids);
        let label = (!cell.value.is_empty()).then(|| cell.value.clone());

        lines.push(Line {
            id: line_id,
            from: End {
                step: from_id.clone(),
                side: from_side,
                at: from_at.clamp(0.0, 1.0),
            },
            to: End {
                step: to_id.clone(),
                side: to_side,
                at: to_at.clamp(0.0, 1.0),
            },
            label,
            via,
            pinned,
        });
        candidate_auto_points.push(deferred_check);
    }

    let mut flow = Flow {
        id: if diagram.id.is_empty() {
            "imported".to_owned()
        } else {
            diagram.id
        },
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

    for step in &mut flow.steps {
        if step.kind.allows_document()
            && step.document.is_some()
            && !document_box(step).width.is_finite()
        {
            step.document = None;
        }
    }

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

fn points_match(a: &[Point], b: &[Point]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.distance(*q) <= 1.5)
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

fn parse_port(style: &HashMap<String, String>, x_key: &str, y_key: &str) -> Option<(Side, f64)> {
    let x = style.get(x_key)?.parse::<f64>().ok()?;
    let y = style.get(y_key)?.parse::<f64>().ok()?;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let eps = 1e-3;
    if x <= eps {
        Some((Side::Left, y.clamp(0.0, 1.0)))
    } else if (x - 1.0).abs() <= eps {
        Some((Side::Right, y.clamp(0.0, 1.0)))
    } else if y <= eps {
        Some((Side::Top, x.clamp(0.0, 1.0)))
    } else if (y - 1.0).abs() <= eps {
        Some((Side::Bottom, x.clamp(0.0, 1.0)))
    } else {
        let dl = x.abs();
        let dr = (1.0 - x).abs();
        let dt = y.abs();
        let db = (1.0 - y).abs();
        let m = dl.min(dr).min(dt).min(db);
        if m == dl {
            Some((Side::Left, y.clamp(0.0, 1.0)))
        } else if m == dr {
            Some((Side::Right, y.clamp(0.0, 1.0)))
        } else if m == dt {
            Some((Side::Top, x.clamp(0.0, 1.0)))
        } else {
            Some((Side::Bottom, x.clamp(0.0, 1.0)))
        }
    }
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
