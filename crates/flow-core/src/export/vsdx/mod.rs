//! Native Microsoft Visio `.vsdx` export and import.

mod geometry;
mod media;
mod package;
mod page;
mod parse;
mod read;
mod resolve;
mod span;
mod split;

use std::collections::HashMap;

use thiserror::Error;

use crate::geometry::{layout_flow, shows_number};
use crate::header_layout::logo_fit_rect_scaled;
use crate::model::{DocumentStyle, Flow, FlowLogo, Rect, Side, StepKind, TextStyle, Waypoint};
use crate::pagination::{DEFAULT_MAX_COLS_PER_PAGE, split_flow_pages};
use crate::style::{FRAME_LINE, FRAME_STROKE, INK, PAPER, PX_PER_INCH, STROKE, TEXT_SPACING};
use crate::template::SOP_TEMPLATE;
use crate::workbook::Workbook;

use package::{
    MasterInfo, PageMeta, build_multi_pages_xml, build_pages_rels_xml, cached_default_starter,
    clean_package, ensure_page_content_types, part_text, read_masters, unzip_parts,
    update_windows_xml, zip_parts,
};
use page::{Align, Glue, GlueTarget, Margins, PageWriter, ShapeStyle};

const fn connection_row(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
        Side::Top => 2,
        Side::Bottom => 3,
    }
}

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
pub(crate) const STARTER_VSDX: &[u8] = include_bytes!("../../../assets/starter.vsdx");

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
}

pub use read::read_vsdx;
pub(crate) use read::read_workbook_vsdx;

/// Export a single flowchart to native Visio `.vsdx` bytes using the embedded CFF starter package.
pub fn write_vsdx(flow: &Flow) -> Result<Vec<u8>, VsdxError> {
    write_vsdx_with_starter(flow, STARTER_VSDX)
}

/// Export a multi-sheet [`Workbook`] to a multi-page Visio `.vsdx` archive.
pub fn write_workbook_vsdx(workbook: &Workbook) -> Result<Vec<u8>, VsdxError> {
    write_workbook_vsdx_with_starter(workbook, STARTER_VSDX)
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
pub(crate) fn write_vsdx_with_starter(flow: &Flow, starter: &[u8]) -> Result<Vec<u8>, VsdxError> {
    let wb = Workbook::from_single_flow(flow.clone(), Some("Page-1".to_owned()));
    write_workbook_vsdx_with_starter(&wb, starter)
}

/// Export a multi-sheet [`Workbook`] to native Visio `.vsdx` bytes using a supplied starter archive.
pub(crate) fn write_workbook_vsdx_with_starter(
    workbook: &Workbook,
    starter: &[u8],
) -> Result<Vec<u8>, VsdxError> {
    let is_default_starter = std::ptr::eq(starter.as_ptr(), STARTER_VSDX.as_ptr())
        && starter.len() == STARTER_VSDX.len();
    let owned_masters: HashMap<String, MasterInfo>;
    let (mut parts, masters): (package::Parts, &HashMap<String, MasterInfo>) = if is_default_starter
    {
        let cached = cached_default_starter(STARTER_VSDX)?;
        (cached.parts.clone(), &cached.masters)
    } else {
        let unpacked = unzip_parts(starter)?;
        owned_masters = read_masters(&unpacked)?;
        (unpacked, &owned_masters)
    };

    let mut page_metas: Vec<(String, f64, f64)> = Vec::with_capacity(workbook.sheets.len());
    for sheet in &workbook.sheets {
        let page_num = page_metas.len() + 1;
        let (page_bytes, page_w, page_h) =
            build_vsdx_page_xml(&sheet.flow, page_num, masters, &mut parts, None)?;
        parts.insert(format!("visio/pages/page{page_num}.xml"), page_bytes);
        page_metas.push((sheet.name.clone(), page_w, page_h));

        let split_pages = split_flow_pages(&sheet.flow, DEFAULT_MAX_COLS_PER_PAGE);
        if split_pages.len() > 1 {
            for sp in &split_pages {
                let sp_num = page_metas.len() + 1;
                let sp_name = format!(
                    "{} - Page {} of {}",
                    sheet.name, sp.page_number, sp.total_pages
                );
                let ctx = split::VsdxSplitPageContext {
                    page_number: sp.page_number,
                    total_pages: sp.total_pages,
                    connectors: &sp.off_page_connectors,
                };
                let (sp_bytes, sp_w, sp_h) =
                    build_vsdx_page_xml(&sp.flow, sp_num, masters, &mut parts, Some(ctx))?;
                parts.insert(format!("visio/pages/page{sp_num}.xml"), sp_bytes);
                page_metas.push((sp_name, sp_w, sp_h));
            }
        }
    }

    let metas_ref: Vec<PageMeta<'_>> = page_metas
        .iter()
        .map(|(name, w, h)| PageMeta {
            name: name.as_str(),
            width_in: *w,
            height_in: *h,
        })
        .collect();
    let pages_xml = part_text(&parts, "visio/pages/pages.xml")?;
    let updated_pages = build_multi_pages_xml(&pages_xml, &metas_ref)?;
    parts.insert("visio/pages/pages.xml".to_owned(), updated_pages);
    parts.insert(
        "visio/pages/_rels/pages.xml.rels".to_owned(),
        build_pages_rels_xml(page_metas.len())?,
    );
    let ct_xml = part_text(&parts, "[Content_Types].xml")?;
    parts.insert(
        "[Content_Types].xml".to_owned(),
        ensure_page_content_types(&ct_xml, page_metas.len())?,
    );

    if let Some((_, first_w, first_h)) = page_metas.first()
        && let Ok(windows_xml) = part_text(&parts, "visio/windows.xml")
    {
        let updated_windows = update_windows_xml(&windows_xml, *first_w, *first_h)?;
        parts.insert("visio/windows.xml".to_owned(), updated_windows);
    }

    let doc_title = workbook
        .active_flow()
        .and_then(|f| f.fields.get(SOP_TEMPLATE.title_field))
        .map_or("", String::as_str);
    let clean = clean_package(parts, doc_title)?;
    zip_parts(&clean)
}

fn build_vsdx_page_xml(
    flow: &Flow,
    page_num: usize,
    masters: &HashMap<String, MasterInfo>,
    parts: &mut package::Parts,
    split_ctx: Option<split::VsdxSplitPageContext<'_>>,
) -> Result<(Vec<u8>, f64, f64), VsdxError> {
    let cff_master = require_master(masters, CFF_CONTAINER_MASTER)?.clone();
    let list_master = require_master(masters, SWIMLANE_LIST_MASTER)?.clone();
    let lane_master = require_master(masters, SWIMLANE_MASTER)?.clone();
    let doc_master = require_master(masters, DOCUMENT_MASTER)?.clone();
    let connector_master = require_master(masters, CONNECTOR_MASTER)?.clone();

    let unshifted_layout = layout_flow(flow);
    let (layout, left_gutter) = split::expand_split_layout(&unshifted_layout, split_ctx.as_ref());
    let frame = &layout.frame;
    let page_width = (frame.width + 2.0 * PAGE_MARGIN_PX) / PX_PER_INCH;
    let page_height = (frame.height + 2.0 * PAGE_MARGIN_PX) / PX_PER_INCH;
    let mut page = PageWriter::new(page_height, PAGE_MARGIN_PX);
    let template = &SOP_TEMPLATE;
    let base_title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    let owned_split_title = split_ctx
        .as_ref()
        .map(|ctx| split::split_page_title(base_title, ctx.page_number, ctx.total_pages));
    let title = owned_split_title.as_deref().unwrap_or(base_title);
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
        if let Some(bid) = badge_sheet_ids[idx] {
            all_list_members.push(bid);
        }
        if let Some(dbid) = doc_back_sheet_ids[idx] {
            all_list_members.push(dbid);
        }
        if let Some(did) = doc_sheet_ids[idx] {
            all_list_members.push(did);
        }
        // Only single-lane steps belong inside a single Swimlane container; cross-lane steps
        // stay at Swimlane List level so Visio CFF does not auto-expand one lane around them.
        if !step.is_multi_lane()
            && let Some(&lsheet) = lane_sheet_by_id.get(step.lane.as_str())
        {
            lane_members.entry(lsheet).or_default().push(sid);
            if let Some(bid) = badge_sheet_ids[idx] {
                lane_members.entry(lsheet).or_default().push(bid);
            }
            if let Some(dbid) = doc_back_sheet_ids[idx] {
                lane_members.entry(lsheet).or_default().push(dbid);
            }
            if let Some(did) = doc_sheet_ids[idx] {
                lane_members.entry(lsheet).or_default().push(did);
            }
        }
    }

    let step_lane_map: HashMap<&str, Option<&str>> = flow
        .steps
        .iter()
        .map(|s| {
            (
                s.id.as_str(),
                (!s.is_multi_lane()).then_some(s.lane.as_str()),
            )
        })
        .collect();
    for (idx, line) in flow.lines.iter().enumerate() {
        let cid = line_sheet_ids[idx];
        all_list_members.push(cid);
        if let (Some(fl), Some(tl)) = (
            step_lane_map
                .get(line.from.step.as_str())
                .copied()
                .flatten(),
            step_lane_map.get(line.to.step.as_str()).copied().flatten(),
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
    let cff_prop_storage = split::build_cff_props(flow, template, split_ctx.is_some());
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
        flow.effective_title_font(),
        flow.effective_title_font_size(),
        flow.effective_title_bold(),
        frame.lanes.len(),
        Margins {
            left: Some(frame.logo.width + 28.0),
            right: Some(frame.code.width + 28.0),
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
            lid,
            list_id,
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
        &ShapeStyle {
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
        &ShapeStyle {
            fill: None,
            line: Some(FRAME_LINE),
            weight: FRAME_STROKE,
            props: &[("SimpulRole", "logo")],
            ..ShapeStyle::default()
        },
    )?;
    let logo_scale = flow.effective_logo_scale();
    if let Some(FlowLogo::Png {
        width,
        height,
        data_base64,
    }) = &flow.logo
        && media::embed_logo_png_for_page(parts, page_num, data_base64)?
    {
        let mark = logo_fit_rect_scaled(
            frame.logo,
            f64::from(*width),
            f64::from(*height),
            logo_scale,
        );
        page.foreign_logo(logo_id, mark)?;
    }
    let code_size_s = flow.code_style.size.map(|s| s.to_string());
    let mut code_props: Vec<(&str, &str)> = vec![("SimpulRole", "code")];
    push_text_style_props(&mut code_props, &flow.code_style, code_size_s.as_deref());
    page.box_shape(
        code_id,
        frame.code,
        &ShapeStyle {
            fill: None,
            line: None,
            text: Some(code),
            font: flow.effective_code_font(),
            size: flow.effective_code_font_size(),
            bold: flow.effective_code_bold(),
            align: Align::Right,
            margins: Margins {
                right: Some(16.0),
                ..Margins::default()
            },
            props: &code_props,
            ..ShapeStyle::default()
        },
    )?;

    // 5. Emit native `Dynamic connector` shapes BEFORE steps, badges, and Document callouts
    // so connectors render behind shapes and document callouts in Visio (1:1 with GPUI and SVG).
    let conn_table = span::StepConnectionTable::build(flow, &layout);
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
        let (from_frac, to_frac) = layout
            .resolved_anchors
            .get(index)
            .copied()
            .unwrap_or((0.5, 0.5));
        let glue_target = |step_id: &str,
                           explicit_side: Option<Side>,
                           explicit_anchor: Option<u16>,
                           resolved_side: Side,
                           resolved_frac: f64|
         -> GlueTarget {
            let permille = crate::anchors::frac_to_anchor_permille(resolved_frac);
            if explicit_side.is_none()
                && explicit_anchor.is_none()
                && line.via.is_empty()
                && permille == crate::model::DEFAULT_ANCHOR_PERMILLE
            {
                GlueTarget::Dynamic
            } else {
                GlueTarget::ConnectionRow(conn_table.row_for(step_id, resolved_side, permille))
            }
        };
        let same_lane_sheet = match (
            step_lane_map
                .get(line.from.step.as_str())
                .copied()
                .flatten(),
            step_lane_map.get(line.to.step.as_str()).copied().flatten(),
        ) {
            (Some(fl), Some(tl)) if fl == tl => lane_sheet_by_id.get(fl).copied(),
            _ => None,
        };
        let conn_rel = match same_lane_sheet {
            Some(ls) => {
                format!("SUM(DEPENDSON(4,Sheet.{list_id}!SheetRef(),Sheet.{ls}!SheetRef()))")
            }
            None => format!("SUM(DEPENDSON(4,Sheet.{list_id}!SheetRef()))"),
        };
        let via_encoded = Waypoint::encode_list(&line.via, ';');
        let label_offset_encoded = line.label_offset.map(Waypoint::encode_one);
        let from_anchor_s = line.from.anchor.map(|a| a.to_string());
        let to_anchor_s = line.to.anchor.map(|a| a.to_string());
        let line_size_s = line.style.size.map(|s| s.to_string());
        let mut props: Vec<(&str, &str)> = vec![("LineId", line.id.as_str())];
        if let Some(side) = line.from.side {
            props.push(("SimpulFromSide", side.as_str()));
        }
        if let Some(side) = line.to.side {
            props.push(("SimpulToSide", side.as_str()));
        }
        if let Some(ref a) = from_anchor_s {
            props.push(("SimpulFromAnchor", a.as_str()));
        }
        if let Some(ref a) = to_anchor_s {
            props.push(("SimpulToAnchor", a.as_str()));
        }
        if let Some(ref encoded) = via_encoded {
            props.push(("SimpulVia", encoded.as_str()));
        }
        if let Some(ref encoded) = label_offset_encoded {
            props.push(("SimpulLabelOffset", encoded.as_str()));
        }
        push_text_style_props(&mut props, &line.style, line_size_s.as_deref());

        page.line(
            line_sheet_ids[index],
            &paths[index],
            Glue {
                sheet: from_sheet,
                target: glue_target(
                    &line.from.step,
                    line.from.side,
                    line.from.anchor,
                    from_side,
                    from_frac,
                ),
            },
            Glue {
                sheet: to_sheet,
                target: glue_target(
                    &line.to.step,
                    line.to.side,
                    line.to.anchor,
                    to_side,
                    to_frac,
                ),
            },
            &connector_master,
            line.label.as_deref(),
            line.label_offset,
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
        let master = step_master(masters, step.kind)?;
        let connections = conn_table.points_for(&step.id);
        let name = if step.number.is_empty() {
            format!("Step {}", step.id)
        } else {
            format!("Step {}", step.number)
        };

        let mut rel_clauses = Vec::new();
        let soft_span = if let Some(ref end_lane_id) = step.end_lane
            && let (Some(&top_sheet), Some(&bot_sheet)) = (
                lane_sheet_by_id.get(step.lane.as_str()),
                lane_sheet_by_id.get(end_lane_id.as_str()),
            )
            && let (Some(top_lane), Some(bot_lane)) = (
                frame.lanes.iter().find(|l| l.id == step.lane),
                frame.lanes.iter().find(|l| l.id == *end_lane_id),
            ) {
            rel_clauses.push(format!("DEPENDSON(4,Sheet.{list_id}!SheetRef())"));
            let top_inset_in = (rect.y - top_lane.rect.y) / PX_PER_INCH;
            let bot_inset_in = (bot_lane.rect.bottom() - rect.bottom()) / PX_PER_INCH;
            Some(span::multi_lane_step_formulas(
                top_sheet,
                bot_sheet,
                top_inset_in,
                bot_inset_in,
            ))
        } else {
            if let Some(&lsheet) = lane_sheet_by_id.get(step.lane.as_str()) {
                rel_clauses.push(format!(
                    "DEPENDSON(4,Sheet.{list_id}!SheetRef(),Sheet.{lsheet}!SheetRef())"
                ));
            }
            None
        };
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
        let end_track_s = step.end_track.map(|et| et.to_string());
        let step_size_s = step.style.size.map(|s| s.to_string());
        let mut props: Vec<(&str, &str)> = vec![
            ("StepId", step.id.as_str()),
            ("SimpulKind", kind_tag(step.kind)),
            ("SimpulCol", col_s.as_str()),
            ("SimpulTrack", track_s.as_str()),
            ("SimpulDocStyle", step.document_style.as_str()),
        ];
        if let Some(ref end_lane_id) = step.end_lane {
            props.push(("SimpulLane", step.lane.as_str()));
            props.push(("SimpulEndLane", end_lane_id.as_str()));
        }
        if let Some(ref et) = end_track_s {
            props.push(("SimpulEndTrack", et.as_str()));
        }
        push_text_style_props(&mut props, &step.style, step_size_s.as_deref());

        page.master_shape(
            sid,
            master,
            rect,
            &ShapeStyle {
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
                pin_y_formula: soft_span.as_ref().and_then(|f| f.pin_y.as_deref()),
                height_formula: soft_span.as_ref().and_then(|f| f.height.as_deref()),
                ..ShapeStyle::default()
            },
        )?;
    }

    // 7. Emit callout-linked step number badges and native `Document` master callouts.
    span::emit_step_callouts(
        &mut page,
        flow,
        &layout,
        list_id,
        &doc_master,
        &lane_sheet_by_id,
        &step_sheet_ids,
        &badge_sheet_ids,
        &doc_back_sheet_ids,
        &doc_sheet_ids,
    )?;

    // 8. Emit native Visio Off-Page Reference pentagons, `p. N` labels, and glued connectors.
    if let Some(ref ctx) = split_ctx {
        split::emit_vsdx_off_page_connectors(
            &mut page,
            flow,
            &unshifted_layout,
            ctx.connectors,
            frame.width,
            left_gutter,
            &step_sheet_by_id,
            &connector_master,
            &mut alloc,
        )?;
    }

    Ok((page.into_xml_bytes()?, page_width, page_height))
}
