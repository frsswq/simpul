//! Native Microsoft Visio `.vsdx` export and import.

mod geometry;
mod media;
mod package;
mod page;
mod parse;
mod read;
mod resolve;

use std::collections::HashMap;

use thiserror::Error;

use crate::geometry::{
    ComputedLayout, document_box_rect, document_stack_back_rect, end_point_rect, layout_flow,
    logo_fit_rect, logo_place, number_box_rect, shows_number,
};
use crate::model::{
    DocumentStyle, Flow, FlowLogo, Point, Rect, Side, StepKind, TextStyle, Waypoint,
};
use crate::pagination::encode_page_breaks;
use crate::style::{
    CODE_FONT_SIZE, DOCUMENT_FONT_SIZE, FONT, FRAME_LINE, FRAME_STROKE, INK, NUMBER_FONT_SIZE,
    PAPER, PX_PER_INCH, STROKE, TEXT_SPACING, TITLE_FONT,
};
use crate::svg_path::PathError;
use crate::template::template_for;

use package::{
    MasterInfo, clean_package, part_text, read_masters, unzip_parts, update_pages_xml,
    update_windows_xml, zip_parts,
};
use page::{Align, Glue, Margins, PageWriter, ShapeStyle};

const CFF_CONTAINER_MASTER: &str = "CFF Container";
const SWIMLANE_LIST_MASTER: &str = "Swimlane List";
const SWIMLANE_MASTER: &str = "Swimlane";
const PROCESS_MASTER: &str = "Process";
const DECISION_MASTER: &str = "Decision";
const SUBPROCESS_MASTER: &str = "Subprocess";
const START_END_MASTER: &str = "Start/End";
const DOCUMENT_MASTER: &str = "Document";
const CONNECTOR_MASTER: &str = "Dynamic connector";
/// Outer white page margin around the flowchart frame (matches Simpul canvas `PAGE_MARGIN_WORLD`).
const PAGE_MARGIN_PX: f64 = 24.0;

/// Clean Visio CFF + Basic Flowchart starter package embedded at compile time.
pub const STARTER_VSDX: &[u8] = include_bytes!("../../../assets/starter.vsdx");

#[derive(Debug, Error)]
pub enum VsdxError {
    #[error("zip archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("UTF-8 error in XML part {0}")]
    Utf8(String),
    #[error("missing required starter part: {0}")]
    MissingPart(String),
    #[error("starter file is missing master \"{0}\"")]
    MissingMaster(String),
    #[error("Visio archive exceeds safety limits: {0}")]
    ArchiveLimitExceeded(String),
    #[error("SVG path error: {0}")]
    SvgPath(#[from] PathError),
}

pub use geometry::padded_path;
pub use read::read_vsdx;

/// Export a flowchart to native Visio `.vsdx` bytes using the embedded CFF starter package.
pub fn write_vsdx(flow: &Flow) -> Result<Vec<u8>, VsdxError> {
    write_vsdx_with_starter(flow, STARTER_VSDX)
}

fn require_master<'a>(
    masters: &'a HashMap<String, MasterInfo>,
    name: &str,
) -> Result<&'a MasterInfo, VsdxError> {
    masters
        .get(name)
        .ok_or_else(|| VsdxError::MissingMaster(name.to_owned()))
}

fn step_master(
    masters: &HashMap<String, MasterInfo>,
    kind: StepKind,
) -> Result<&MasterInfo, VsdxError> {
    let name = match kind {
        StepKind::Process => PROCESS_MASTER,
        StepKind::Decision => DECISION_MASTER,
        StepKind::Subprocess => SUBPROCESS_MASTER,
        StepKind::Start | StepKind::End => START_END_MASTER,
    };
    require_master(masters, name)
}

const fn kind_tag(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Process => "process",
        StepKind::Decision => "decision",
        StepKind::Subprocess => "subprocess",
        StepKind::Start => "start",
        StepKind::End => "end",
    }
}

fn sheet_refs(ids: &[usize]) -> String {
    ids.iter()
        .map(|id| format!("Sheet.{id}!SheetRef()"))
        .collect::<Vec<_>>()
        .join(",")
}

fn sum_depends(clauses: &[String]) -> String {
    format!("SUM({})", clauses.join(","))
}

fn push_text_style_props<'a>(
    props: &mut Vec<(&'a str, &'a str)>,
    style: &'a TextStyle,
    size_storage: Option<&'a str>,
) {
    if let Some(ref font) = style.font {
        props.push(("SimpulFont", font.as_str()));
    }
    if let Some(sz) = size_storage {
        props.push(("SimpulFontSize", sz));
    }
    if let Some(bold) = style.bold {
        props.push(("SimpulBold", if bold { "1" } else { "0" }));
    }
}

/// Export a flowchart to native Visio `.vsdx` bytes using a supplied starter `.vsdx` archive.
pub fn write_vsdx_with_starter(flow: &Flow, starter: &[u8]) -> Result<Vec<u8>, VsdxError> {
    let mut parts = unzip_parts(starter)?;
    let masters = read_masters(&parts)?;
    let cff_master = require_master(&masters, CFF_CONTAINER_MASTER)?.clone();
    let list_master = require_master(&masters, SWIMLANE_LIST_MASTER)?.clone();
    let lane_master = require_master(&masters, SWIMLANE_MASTER)?.clone();
    let doc_master = require_master(&masters, DOCUMENT_MASTER)?.clone();
    let connector_master = require_master(&masters, CONNECTOR_MASTER)?.clone();

    let layout = layout_flow(flow);
    let frame = &layout.frame;
    let page_width = (frame.width + 2.0 * PAGE_MARGIN_PX) / PX_PER_INCH;
    let page_height = (frame.height + 2.0 * PAGE_MARGIN_PX) / PX_PER_INCH;
    let mut page = PageWriter::new(page_height, PAGE_MARGIN_PX);
    let template = template_for(&flow.template);
    let title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    let code = flow
        .fields
        .get(template.code_field)
        .map_or("", String::as_str);

    // Pre-allocate deterministic Visio sheet IDs so all container/list/callout relationships are exact.
    let mut next_id = 1usize;
    let mut alloc = || {
        let id = next_id;
        next_id += 1;
        id
    };

    let cff_id = alloc();
    let cff_body_id = alloc();
    let cff_title_id = alloc();
    let list_id = alloc();

    let mut lane_ids: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(frame.lanes.len());
    let mut lane_sheet_by_id: HashMap<&str, usize> = HashMap::with_capacity(frame.lanes.len());
    for lane in &frame.lanes {
        let lid = alloc();
        let body_id = alloc();
        let header_id = alloc();
        let divider_id = alloc();
        lane_ids.push((lid, body_id, header_id, divider_id));
        lane_sheet_by_id.insert(lane.id.as_str(), lid);
    }

    let mut step_sheet_ids: Vec<usize> = Vec::with_capacity(flow.steps.len());
    let mut step_sheet_by_id: HashMap<&str, usize> = HashMap::with_capacity(flow.steps.len());
    let mut badge_sheet_ids: Vec<Option<usize>> = Vec::with_capacity(flow.steps.len());
    let mut doc_back_sheet_ids: Vec<Option<usize>> = Vec::with_capacity(flow.steps.len());
    let mut doc_sheet_ids: Vec<Option<usize>> = Vec::with_capacity(flow.steps.len());

    for step in &flow.steps {
        let sid = alloc();
        step_sheet_ids.push(sid);
        step_sheet_by_id.insert(step.id.as_str(), sid);
        badge_sheet_ids.push(shows_number(step).then(&mut alloc));
        let has_doc = step.kind.allows_document() && step.document.is_some();
        doc_back_sheet_ids
            .push((has_doc && step.document_style == DocumentStyle::Multiple).then(&mut alloc));
        doc_sheet_ids.push(has_doc.then(&mut alloc));
    }

    let mut line_sheet_ids: Vec<usize> = Vec::with_capacity(flow.lines.len());
    for _ in &flow.lines {
        line_sheet_ids.push(alloc());
    }

    let title_border_id = alloc();
    let logo_box_id = alloc();
    let logo_id = alloc();
    let code_id = alloc();

    // Group members per lane for Visio Swimlane container relationships.
    let mut lane_members: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut all_list_members: Vec<usize> = Vec::new();
    for &(lid, _, _, divider_id) in &lane_ids {
        all_list_members.push(divider_id);
        lane_members.entry(lid).or_default().push(divider_id);
    }
    for (idx, step) in flow.steps.iter().enumerate() {
        let sid = step_sheet_ids[idx];
        all_list_members.push(sid);
        if let Some(&lsheet) = lane_sheet_by_id.get(step.lane.as_str()) {
            lane_members.entry(lsheet).or_default().push(sid);
            if let Some(bid) = badge_sheet_ids[idx] {
                all_list_members.push(bid);
                lane_members.entry(lsheet).or_default().push(bid);
            }
            if let Some(dbid) = doc_back_sheet_ids[idx] {
                all_list_members.push(dbid);
                lane_members.entry(lsheet).or_default().push(dbid);
            }
            if let Some(did) = doc_sheet_ids[idx] {
                all_list_members.push(did);
                lane_members.entry(lsheet).or_default().push(did);
            }
        }
    }

    let step_lane_map: HashMap<&str, &str> = flow
        .steps
        .iter()
        .map(|s| (s.id.as_str(), s.lane.as_str()))
        .collect();
    for (idx, line) in flow.lines.iter().enumerate() {
        let cid = line_sheet_ids[idx];
        all_list_members.push(cid);
        if let (Some(&fl), Some(&tl)) = (
            step_lane_map.get(line.from.step.as_str()),
            step_lane_map.get(line.to.step.as_str()),
        ) && fl == tl
            && let Some(&lsheet) = lane_sheet_by_id.get(fl)
        {
            lane_members.entry(lsheet).or_default().push(cid);
        }
    }

    // 1. Emit CFF Container with diagram-level custom properties.
    // Match the CFF title band height to `first_lane_y` so the native container stays flush over
    // `Swimlane List`, while bottom text margin + 52px title border render the exact 12px gap.
    let first_lane_y = frame.lanes.first().map_or(frame.title.height, |l| l.rect.y);
    let title_gap_px = (first_lane_y - frame.title.height).max(0.0);
    let cff_rel = format!("SUM(DEPENDSON(1,Sheet.{list_id}!SheetRef()))");
    let mut cff_prop_storage: Vec<(String, String)> = vec![
        ("SimpulFlowId".to_owned(), flow.id.clone()),
        ("SimpulTemplate".to_owned(), flow.template.clone()),
    ];
    if let Some(encoded) = encode_page_breaks(flow.page_breaks.as_deref()) {
        cff_prop_storage.push(("SimpulPageBreaks".to_owned(), encoded));
    }
    if let Some(h) = flow.spacing.horizontal {
        cff_prop_storage.push(("SimpulSpacingH".to_owned(), h.to_string()));
    }
    if let Some(v) = flow.spacing.vertical {
        cff_prop_storage.push(("SimpulSpacingV".to_owned(), v.to_string()));
    }
    for (key, val) in &flow.fields {
        if key != template.title_field && key != template.code_field {
            cff_prop_storage.push((format!("SimpulField_{key}"), val.clone()));
        }
    }
    let cff_props: Vec<(&str, &str)> = cff_prop_storage
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    page.cff_container(
        cff_id,
        cff_body_id,
        cff_title_id,
        &cff_master,
        Rect::new(0.0, 0.0, frame.width, frame.height),
        first_lane_y,
        title,
        frame.lanes.len(),
        Margins {
            left: Some(frame.logo.width + 40.0),
            right: Some(frame.code.width + 40.0),
            bottom: Some(title_gap_px),
            ..Margins::default()
        },
        &cff_rel,
        &cff_props,
    )?;

    // 2. Emit Swimlane List.
    let total_lanes_h: f64 = frame.lanes.iter().map(|l| l.rect.height).sum();
    let ordered_lane_sheets: Vec<usize> = lane_ids.iter().map(|(id, _, _, _)| *id).collect();
    let mut list_clauses = Vec::new();
    if !all_list_members.is_empty() {
        list_clauses.push(format!("DEPENDSON(1,{})", sheet_refs(&all_list_members)));
    }
    list_clauses.push(format!("DEPENDSON(2,{})", sheet_refs(&ordered_lane_sheets)));
    list_clauses.push(format!("DEPENDSON(4,Sheet.{cff_id}!SheetRef())"));
    let list_rel = sum_depends(&list_clauses);

    page.swimlane_list(
        list_id,
        &list_master,
        Rect::new(0.0, first_lane_y, frame.width, total_lanes_h),
        template.frame.lane_header_width,
        &list_rel,
    )?;

    // 3. Emit each native Swimlane container and its dashed grey body divider.
    for (idx, lane) in frame.lanes.iter().enumerate() {
        let (lid, body_id, header_id, divider_id) = lane_ids[idx];
        let mut clauses = vec![format!("DEPENDSON(5,Sheet.{list_id}!SheetRef())")];
        if let Some(members) = lane_members.get(&lid)
            && !members.is_empty()
        {
            clauses.push(format!("DEPENDSON(1,{})", sheet_refs(members)));
        }
        let lane_rel = sum_depends(&clauses);
        let lane_model = &flow.lanes[idx];
        let lane_size_s = lane_model.style.size.map(|s| s.to_string());
        let mut lane_props: Vec<(&str, &str)> = vec![("LaneId", lane.id.as_str())];
        push_text_style_props(&mut lane_props, &lane_model.style, lane_size_s.as_deref());
        page.swimlane(
            lid,
            body_id,
            header_id,
            list_id,
            &lane_master,
            lane.rect,
            lane.header.width,
            &lane.name,
            lane_model.effective_font(),
            lane_model.effective_font_size(),
            lane_model.effective_bold(),
            &lane_rel,
            &lane_props,
        )?;
        let div_rel =
            format!("SUM(DEPENDSON(4,Sheet.{list_id}!SheetRef(),Sheet.{lid}!SheetRef()))");
        page.lane_divider(
            divider_id,
            lane.header.right(),
            lane.rect.right(),
            lane.rect.y,
            &div_rel,
        )?;
    }

    // 4. Emit 52px header border, logo box, vector logo, and code box inside the CFF title band.
    page.box_shape(
        title_border_id,
        frame.title,
        ShapeStyle {
            fill: None,
            line: Some(FRAME_LINE),
            weight: FRAME_STROKE,
            props: &[("SimpulRole", "title-border")],
            ..ShapeStyle::default()
        },
    )?;
    page.box_shape(
        logo_box_id,
        frame.logo,
        ShapeStyle {
            fill: None,
            line: Some(FRAME_LINE),
            weight: FRAME_STROKE,
            props: &[("SimpulRole", "logo")],
            ..ShapeStyle::default()
        },
    )?;
    match &flow.logo {
        None => {
            page.logo(
                logo_id,
                logo_place(frame.logo, &template.logo),
                &template.logo,
            )?;
        }
        Some(FlowLogo::Hidden) => {}
        Some(FlowLogo::Png {
            width,
            height,
            data_base64,
        }) => {
            if media::embed_logo_png(&mut parts, data_base64)? {
                let mark = logo_fit_rect(frame.logo, f64::from(*width), f64::from(*height));
                page.foreign_logo(logo_id, mark)?;
            }
        }
    }
    page.box_shape(
        code_id,
        frame.code,
        ShapeStyle {
            fill: None,
            line: None,
            text: Some(code),
            font: TITLE_FONT,
            size: CODE_FONT_SIZE,
            bold: true,
            align: Align::Right,
            margins: Margins {
                right: Some(20.0),
                ..Margins::default()
            },
            props: &[("SimpulRole", "code")],
            ..ShapeStyle::default()
        },
    )?;

    // 5. Emit native `Dynamic connector` shapes BEFORE steps, badges, and Document callouts
    // so connectors render behind shapes and document callouts in Visio (1:1 with GPUI and SVG).
    let ends = connection_rows(flow, &layout);
    let paths = &layout.line_paths;
    for (index, line) in flow.lines.iter().enumerate() {
        let (Some(&from_sheet), Some(&to_sheet)) = (
            step_sheet_by_id.get(line.from.step.as_str()),
            step_sheet_by_id.get(line.to.step.as_str()),
        ) else {
            continue;
        };
        let (from_side, to_side) = layout
            .resolved_ends
            .get(index)
            .copied()
            .unwrap_or((Side::Right, Side::Left));
        let row_of = |step_id: &str, side: Side| -> usize {
            ends.get(step_id)
                .and_then(|list| list.iter().position(|&known| known == side))
                .unwrap_or(0)
        };
        let same_lane_sheet = match (
            step_lane_map.get(line.from.step.as_str()),
            step_lane_map.get(line.to.step.as_str()),
        ) {
            (Some(&fl), Some(&tl)) if fl == tl => lane_sheet_by_id.get(fl).copied(),
            _ => None,
        };
        let conn_rel = match same_lane_sheet {
            Some(ls) => {
                format!("SUM(DEPENDSON(4,Sheet.{list_id}!SheetRef(),Sheet.{ls}!SheetRef()))")
            }
            None => format!("SUM(DEPENDSON(4,Sheet.{list_id}!SheetRef()))"),
        };
        let via_encoded = Waypoint::encode_list(&line.via, ';');
        let line_size_s = line.style.size.map(|s| s.to_string());
        let mut props: Vec<(&str, &str)> = vec![("LineId", line.id.as_str())];
        if let Some(side) = line.from.side {
            props.push(("SimpulFromSide", side.as_str()));
        }
        if let Some(side) = line.to.side {
            props.push(("SimpulToSide", side.as_str()));
        }
        if let Some(ref encoded) = via_encoded {
            props.push(("SimpulVia", encoded.as_str()));
        }
        push_text_style_props(&mut props, &line.style, line_size_s.as_deref());

        page.line(
            line_sheet_ids[index],
            &paths[index],
            Glue {
                sheet: from_sheet,
                row: row_of(&line.from.step, from_side),
            },
            Glue {
                sheet: to_sheet,
                row: row_of(&line.to.step, to_side),
            },
            &connector_master,
            line.label.as_deref(),
            line.effective_font(),
            line.effective_font_size(),
            line.effective_bold(),
            Some(&conn_rel),
            &props,
        )?;
    }

    // 6. Emit native Visio master shapes for steps (`Process`, `Decision`, `Subprocess`, `Start/End`).
    for (idx, step) in flow.steps.iter().enumerate() {
        let Some(rect) = layout.step_rect(&step.id) else {
            continue;
        };
        let sid = step_sheet_ids[idx];
        let master = step_master(&masters, step.kind)?;
        let local_rect = Rect::new(0.0, 0.0, rect.width, rect.height);
        let connections: Vec<Point> = ends.get(step.id.as_str()).map_or_default(|list| {
            list.iter()
                .map(|&side| end_point_rect(local_rect, side))
                .collect()
        });
        let name = if step.number.is_empty() {
            format!("Step {}", step.id)
        } else {
            format!("Step {}", step.number)
        };

        let mut rel_clauses = Vec::new();
        if let Some(&lsheet) = lane_sheet_by_id.get(step.lane.as_str()) {
            rel_clauses.push(format!(
                "DEPENDSON(4,Sheet.{list_id}!SheetRef(),Sheet.{lsheet}!SheetRef())"
            ));
        }
        let mut callouts = Vec::new();
        if let Some(bid) = badge_sheet_ids[idx] {
            callouts.push(bid);
        }
        if let Some(dbid) = doc_back_sheet_ids[idx] {
            callouts.push(dbid);
        }
        if let Some(did) = doc_sheet_ids[idx] {
            callouts.push(did);
        }
        if !callouts.is_empty() {
            rel_clauses.push(format!("DEPENDSON(3,{})", sheet_refs(&callouts)));
        }
        let rel_str = (!rel_clauses.is_empty()).then(|| sum_depends(&rel_clauses));
        let col_s = step.col.to_string();
        let track_s = step.track.to_string();
        let step_size_s = step.style.size.map(|s| s.to_string());
        let mut props: Vec<(&str, &str)> = vec![
            ("StepId", step.id.as_str()),
            ("SimpulKind", kind_tag(step.kind)),
            ("SimpulCol", col_s.as_str()),
            ("SimpulTrack", track_s.as_str()),
            ("SimpulDocStyle", step.document_style.as_str()),
        ];
        push_text_style_props(&mut props, &step.style, step_size_s.as_deref());

        page.master_shape(
            sid,
            master,
            rect,
            ShapeStyle {
                fill: Some(PAPER),
                line: Some(INK),
                weight: STROKE,
                text: Some(&step.text),
                font: step.effective_font(),
                size: step.effective_font_size(),
                bold: step.effective_bold(),
                margins: Margins {
                    left: Some(TEXT_SPACING),
                    right: Some(TEXT_SPACING),
                    ..Margins::default()
                },
                name: Some(&name),
                connections: &connections,
                relationships: rel_str.as_deref(),
                props: &props,
                ..ShapeStyle::default()
            },
        )?;
    }

    // 7. Emit callout-linked step number badges and native `Document` master callouts.
    for (idx, step) in flow.steps.iter().enumerate() {
        let Some(rect) = layout.step_rect(&step.id) else {
            continue;
        };
        let sid = step_sheet_ids[idx];
        let lane_clause = lane_sheet_by_id.get(step.lane.as_str()).map(|lsheet| {
            format!("DEPENDSON(4,Sheet.{list_id}!SheetRef(),Sheet.{lsheet}!SheetRef())")
        });
        let callout_rel = match lane_clause {
            Some(lc) => format!("SUM(DEPENDSON(6,Sheet.{sid}!SheetRef()),{lc})"),
            None => format!("SUM(DEPENDSON(6,Sheet.{sid}!SheetRef()))"),
        };

        if let Some(bid) = badge_sheet_ids[idx] {
            let props = [("SimpulRole", "number"), ("ParentStepId", step.id.as_str())];
            page.box_shape(
                bid,
                number_box_rect(rect),
                ShapeStyle {
                    fill: Some(PAPER),
                    line: Some(INK),
                    weight: STROKE,
                    text: Some(&step.number),
                    font: FONT,
                    size: NUMBER_FONT_SIZE,
                    bold: true,
                    margins: Margins {
                        left: Some(0.0),
                        right: Some(0.0),
                        top: Some(0.0),
                        bottom: Some(0.0),
                    },
                    relationships: Some(&callout_rel),
                    props: &props,
                    ..ShapeStyle::default()
                },
            )?;
        }

        if let Some(dbid) = doc_back_sheet_ids[idx] {
            let props = [
                ("SimpulRole", "document-back"),
                ("ParentStepId", step.id.as_str()),
            ];
            page.master_shape(
                dbid,
                &doc_master,
                document_stack_back_rect(rect),
                ShapeStyle {
                    fill: Some(PAPER),
                    line: Some(INK),
                    weight: STROKE,
                    text: None,
                    font: FONT,
                    size: DOCUMENT_FONT_SIZE,
                    relationships: Some(&callout_rel),
                    props: &props,
                    ..ShapeStyle::default()
                },
            )?;
        }

        if let (Some(did), Some(document)) = (doc_sheet_ids[idx], step.document.as_deref()) {
            let props = [
                ("SimpulRole", "document"),
                ("ParentStepId", step.id.as_str()),
            ];
            page.master_shape(
                did,
                &doc_master,
                document_box_rect(rect),
                ShapeStyle {
                    fill: Some(PAPER),
                    line: Some(INK),
                    weight: STROKE,
                    text: Some(document),
                    font: FONT,
                    size: DOCUMENT_FONT_SIZE,
                    margins: Margins {
                        left: Some(TEXT_SPACING),
                        right: Some(TEXT_SPACING),
                        bottom: Some(8.0),
                        ..Margins::default()
                    },
                    relationships: Some(&callout_rel),
                    props: &props,
                    ..ShapeStyle::default()
                },
            )?;
        }
    }

    parts.insert("visio/pages/page1.xml".to_owned(), page.into_xml_bytes()?);
    let pages_xml = part_text(&parts, "visio/pages/pages.xml")?;
    let updated_pages = update_pages_xml(&pages_xml, page_width, page_height)?;
    parts.insert("visio/pages/pages.xml".to_owned(), updated_pages);
    if let Ok(windows_xml) = part_text(&parts, "visio/windows.xml") {
        let updated_windows = update_windows_xml(&windows_xml, page_width, page_height)?;
        parts.insert("visio/windows.xml".to_owned(), updated_windows);
    }

    let clean = clean_package(parts, title)?;
    zip_parts(&clean)
}

fn connection_rows<'a>(flow: &'a Flow, layout: &ComputedLayout) -> HashMap<&'a str, Vec<Side>> {
    let mut rows: HashMap<&'a str, Vec<Side>> = HashMap::new();
    for (idx, line) in flow.lines.iter().enumerate() {
        let (from_side, to_side) = layout
            .resolved_ends
            .get(idx)
            .copied()
            .unwrap_or((Side::Right, Side::Left));
        for (step_id, side) in [
            (line.from.step.as_str(), from_side),
            (line.to.step.as_str(), to_side),
        ] {
            let list = rows.entry(step_id).or_default();
            if !list.contains(&side) {
                list.push(side);
            }
        }
    }
    rows
}
