//! Export a flowchart to a native Microsoft Visio `.vsdx` archive using `quick-xml`.

mod geometry;
mod package;
mod page;

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use thiserror::Error;

use crate::geometry::{
    document_box, end_point, frame_of, logo_place, number_box, route_all_lines, shows_number,
};
use crate::hops::line_hops;
use crate::model::{End, Flow, Point, Rect, Step};
use crate::parse::{FlowError, parse_flow_json, write_flow_json};
use crate::style::{
    CODE_FONT_SIZE, DOCUMENT_FONT_SIZE, FONT, FRAME_LINE, FRAME_STROKE, INK, LANE_DIVIDER,
    LANE_FONT, LANE_FONT_SIZE, NUMBER_FONT_SIZE, PAPER, PX_PER_INCH, STEP_FONT_SIZE, STROKE,
    TEXT_SPACING, TITLE_FONT, TITLE_FONT_SIZE,
};
use crate::svg_path::PathError;
use crate::template::template_for;

use geometry::Outline;
use package::{
    clean_package, embed_solution_xml, extract_solution_xml, part_text, read_masters, unzip_parts,
    update_pages_xml, zip_parts,
};
use page::{Align, Glue, Margins, PageWriter, ShapeStyle};

const CONNECTOR_MASTER: &str = "Dynamic connector";

/// Clean Visio starter package embedded at compile time.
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
    #[error("SVG path error: {0}")]
    SvgPath(#[from] PathError),
}

pub use geometry::padded_path;

/// Export a flowchart to `.vsdx` bytes using the embedded clean starter package.
pub fn write_vsdx(flow: &Flow) -> Result<Vec<u8>, VsdxError> {
    write_vsdx_with_starter(flow, STARTER_VSDX)
}

/// Export a flowchart to `.vsdx` bytes using a supplied starter `.vsdx` archive.
pub fn write_vsdx_with_starter(flow: &Flow, starter: &[u8]) -> Result<Vec<u8>, VsdxError> {
    let mut parts = unzip_parts(starter)?;
    let masters = read_masters(&parts)?;
    let connector = masters
        .get(CONNECTOR_MASTER)
        .ok_or_else(|| VsdxError::MissingMaster(CONNECTOR_MASTER.to_owned()))?
        .clone();

    let frame = frame_of(flow);
    let page_width = frame.width / PX_PER_INCH;
    let page_height = frame.height / PX_PER_INCH;
    let mut page = PageWriter::new(page_height);
    let template = template_for(&flow.template);
    let title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    let code = flow
        .fields
        .get(template.code_field)
        .map_or("", String::as_str);

    // Title bar, logo, and code
    page.shape(
        frame.title,
        Outline::Box,
        ShapeStyle {
            fill: Some(PAPER),
            line: Some(FRAME_LINE),
            weight: FRAME_STROKE,
            text: Some(title),
            font: TITLE_FONT,
            size: TITLE_FONT_SIZE,
            bold: true,
            margins: Margins {
                left: Some(frame.logo.width + 40.0),
                right: Some(frame.code.width + 40.0),
                ..Margins::default()
            },
            ..ShapeStyle::default()
        },
    )?;
    page.shape(
        frame.logo,
        Outline::Box,
        ShapeStyle {
            fill: None,
            line: Some(FRAME_LINE),
            weight: FRAME_STROKE,
            ..ShapeStyle::default()
        },
    )?;
    page.logo(logo_place(frame.logo, &template.logo), &template.logo)?;
    page.shape(
        frame.code,
        Outline::Box,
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
            ..ShapeStyle::default()
        },
    )?;

    // Swimlanes
    for lane in &frame.lanes {
        page.shape(
            lane.rect,
            Outline::Box,
            ShapeStyle {
                fill: Some(PAPER),
                line: Some(FRAME_LINE),
                weight: FRAME_STROKE,
                ..ShapeStyle::default()
            },
        )?;
        page.shape(
            lane.header,
            Outline::Box,
            ShapeStyle {
                fill: Some(PAPER),
                line: Some(FRAME_LINE),
                weight: FRAME_STROKE,
                text: Some(&lane.name),
                font: LANE_FONT,
                size: LANE_FONT_SIZE,
                bold: true,
                vertical: true,
                ..ShapeStyle::default()
            },
        )?;
        let right = lane.header.x + lane.header.width;
        page.shape(
            Rect::new(right, lane.rect.y, lane.rect.width - right, 0.0),
            Outline::Top,
            ShapeStyle {
                fill: None,
                line: Some(LANE_DIVIDER),
                weight: 1.0,
                dashed: true,
                ..ShapeStyle::default()
            },
        )?;
    }

    // Steps and connection rows
    let ends = connection_rows(flow);
    let mut shape_ids: HashMap<&str, usize> = HashMap::new();
    for step in &flow.steps {
        let local_step = Step {
            x: 0.0,
            y: 0.0,
            ..step.clone()
        };
        let connections: Vec<Point> = ends
            .get(step.id.as_str())
            .map_or_default(|list| list.iter().map(|end| end_point(&local_step, end)).collect());
        let name = format!("Step {}", step.number);
        let id = page.shape(
            step.rect(),
            Outline::from(step.kind),
            ShapeStyle {
                fill: Some(PAPER),
                line: Some(INK),
                weight: STROKE,
                text: Some(&step.text),
                font: FONT,
                size: STEP_FONT_SIZE,
                margins: Margins {
                    left: Some(TEXT_SPACING),
                    right: Some(TEXT_SPACING),
                    ..Margins::default()
                },
                name: Some(&name),
                connections: &connections,
                step_id: Some(&step.id),
                ..ShapeStyle::default()
            },
        )?;
        shape_ids.insert(step.id.as_str(), id);
    }

    // Number boxes and documents
    for step in &flow.steps {
        if shows_number(step) {
            page.shape(
                number_box(step),
                Outline::Box,
                ShapeStyle {
                    fill: None,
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
                    ..ShapeStyle::default()
                },
            )?;
        }
        if step.kind.allows_document()
            && let Some(ref document) = step.document
        {
            page.shape(
                document_box(step),
                Outline::Document,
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
                    ..ShapeStyle::default()
                },
            )?;
        }
    }

    // Connectors and crossing hops
    let paths = route_all_lines(flow);
    let hops = line_hops(&paths);
    for (index, line) in flow.lines.iter().enumerate() {
        let (Some(&from_sheet), Some(&to_sheet)) = (
            shape_ids.get(line.from.step.as_str()),
            shape_ids.get(line.to.step.as_str()),
        ) else {
            continue;
        };
        let row_of = |end: &End| -> usize {
            ends.get(end.step.as_str())
                .and_then(|list| list.iter().position(|known| same_end(known, end)))
                .unwrap_or(0)
        };
        page.line(
            &paths[index],
            &hops[index],
            Glue {
                sheet: from_sheet,
                row: row_of(&line.from),
            },
            Glue {
                sheet: to_sheet,
                row: row_of(&line.to),
            },
            &connector,
            line.label.as_deref(),
        )?;
    }

    parts.insert("visio/pages/page1.xml".to_owned(), page.into_xml_bytes()?);
    let pages_xml = part_text(&parts, "visio/pages/pages.xml")?;
    let updated_pages = update_pages_xml(&pages_xml, page_width, page_height)?;
    parts.insert("visio/pages/pages.xml".to_owned(), updated_pages);

    if let Ok(json) = write_flow_json(flow) {
        let encoded = STANDARD.encode(json.as_bytes());
        let doc_xml = part_text(&parts, "visio/document.xml")?;
        let updated_doc = embed_solution_xml(&doc_xml, &encoded)?;
        parts.insert("visio/document.xml".to_owned(), updated_doc);
    }
    let clean = clean_package(parts, title)?;
    zip_parts(&clean)
}

/// Read a flowchart saved by Simpul from a `.vsdx` archive (`visio/document.xml` `<SolutionXML>`).
pub fn read_vsdx(bytes: &[u8]) -> Result<Flow, FlowError> {
    let parts = unzip_parts(bytes)
        .map_err(|err| FlowError::Validation(format!("could not read Visio archive: {err}")))?;
    if let Ok(doc_xml) = part_text(&parts, "visio/document.xml")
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
    if let Ok(json) = part_text(&parts, "simpul/flow.json") {
        return parse_flow_json(&json);
    }
    Err(FlowError::Validation(
        "this Visio file does not contain editable Simpul flowchart data".to_owned(),
    ))
}

fn same_end(a: &End, b: &End) -> bool {
    a.side == b.side && (a.at - b.at).abs() < 1e-6
}

fn connection_rows(flow: &Flow) -> HashMap<&str, Vec<&End>> {
    let mut rows: HashMap<&str, Vec<&End>> = HashMap::new();
    for line in &flow.lines {
        for end in [&line.from, &line.to] {
            let list = rows.entry(end.step.as_str()).or_default();
            if !list.iter().any(|known| same_end(known, end)) {
                list.push(end);
            }
        }
    }
    rows
}
