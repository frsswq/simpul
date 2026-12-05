//! Export a flowchart to a native Microsoft Visio `.vsdx` archive using `quick-xml`.
//!
//! Parses the embedded clean `starter.vsdx` package structurally (masters, relationships,
//! page definitions, content types), generates `visio/pages/page1.xml`, updates
//! `visio/pages/pages.xml` with page size and line-jump settings, and writes neutral
//! document metadata (`docProps/core.xml`, `docProps/app.xml`).

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::FRAC_PI_2;
use std::io::{Cursor, Read as _, Write as _};

use quick_xml::events::{BytesDecl, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::geometry::{
    document_box, end_point, frame_of, logo_place, number_box, route_all_lines, shows_number,
};
use crate::hops::{HOP_RADIUS, Hop, line_hops};
use crate::logo::Logo;
use crate::model::{End, Flow, Point, Rect, Step, StepKind};
use crate::style::{
    CODE_FONT_SIZE, DOCUMENT_FONT_SIZE, FONT, FRAME_LINE, FRAME_STROKE, INK, LANE_DIVIDER,
    LANE_FONT, LANE_FONT_SIZE, LINE_FONT_SIZE, NUMBER_FONT_SIZE, PAPER, PX_PER_INCH,
    STEP_FONT_SIZE, STROKE, SUBPROCESS_BAR, TEXT_SPACING, TITLE_FONT, TITLE_FONT_SIZE,
};
use crate::svg_path::{PathError, path_polygons};
use crate::template::template_for;

const CONNECTOR_MASTER: &str = "Dynamic connector";

/// Clean Visio starter package embedded at compile time.
pub const STARTER_VSDX: &[u8] = include_bytes!("../../assets/starter.vsdx");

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

#[derive(Debug, Clone)]
struct MasterInfo {
    id: String,
    geometry_rows: usize,
}

type Parts = BTreeMap<String, Vec<u8>>;
type XmlWriter = Writer<Cursor<Vec<u8>>>;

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

    // Title bar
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

    // Logo frame and vector logo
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

    // Code text (no border)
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

    // Steps and connection points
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
        if let Some(ref document) = step.document {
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

    // Connectors and crossing hops using obstacle-aware routing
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

    let clean = clean_package(parts, title)?;
    zip_parts(&clean)
}

/// Structurally transform `visio/pages/pages.xml` with `quick-xml`: update `PageWidth`,
/// `PageHeight`, `DrawingResizeType`, `Page` name attributes, and inject line jump rules.
fn update_pages_xml(xml: &str, page_width: f64, page_height: f64) -> Result<Vec<u8>, VsdxError> {
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    let pw_s = num(page_width);
    let ph_s = num(page_height);

    let jump_cells = [
        ("LineJumpCode", "4"),
        ("LineJumpStyle", "1"),
        ("PageLineJumpDirX", "1"),
        ("PageLineJumpDirY", "2"),
    ];
    let has_jump_code = xml_has_cell(xml, "LineJumpCode")?;

    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"Page" => {
                let mut rebuilt = BytesStart::new("Page");
                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    if key == b"NameU" || key == b"Name" {
                        let k = std::str::from_utf8(key).unwrap_or("Name");
                        rebuilt.push_attribute((k, "Flowchart"));
                    } else {
                        rebuilt.push_attribute(attr);
                    }
                }
                writer.write_event(Event::Start(rebuilt))?;
            }
            Event::Empty(e) if e.name().as_ref() == b"Cell" => {
                let cell_name = attr_string(&e, b"N");
                if cell_name.as_deref() == Some("RouteStyle") && !has_jump_code {
                    for (name, val) in jump_cells {
                        write_cell_str(&mut writer, name, val, None)?;
                    }
                }
                let replacement = match cell_name.as_deref() {
                    Some("PageWidth") => Some(pw_s.as_str()),
                    Some("PageHeight") => Some(ph_s.as_str()),
                    Some("DrawingResizeType") => Some("2"),
                    _ => None,
                };
                if let Some(new_val) = replacement {
                    let mut rebuilt = BytesStart::new("Cell");
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"V" {
                            rebuilt.push_attribute(("V", new_val));
                        } else {
                            rebuilt.push_attribute(attr);
                        }
                    }
                    writer.write_event(Event::Empty(rebuilt))?;
                } else {
                    writer.write_event(Event::Empty(e))?;
                }
            }
            other => writer.write_event(other)?,
        }
    }
    Ok(writer.into_inner().into_inner())
}

fn xml_has_cell(xml: &str, target_name: &str) -> Result<bool, VsdxError> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event()? {
            Event::Eof => return Ok(false),
            Event::Empty(e) | Event::Start(e)
                if e.name().as_ref() == b"Cell"
                    && attr_string(&e, b"N").as_deref() == Some(target_name) =>
            {
                return Ok(true);
            }
            _ => {}
        }
    }
}

/// Structurally read Visio masters from `masters.xml`, `masters.xml.rels`, and `masterN.xml`.
fn read_masters(parts: &Parts) -> Result<HashMap<String, MasterInfo>, VsdxError> {
    let index = part_text(parts, "visio/masters/masters.xml")?;
    let rels = part_text(parts, "visio/masters/_rels/masters.xml.rels")?;

    let mut targets: HashMap<String, String> = HashMap::new();
    let mut rel_reader = Reader::from_str(&rels);
    loop {
        match rel_reader.read_event()? {
            Event::Eof => break,
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"Relationship" => {
                if let (Some(id), Some(target)) =
                    (attr_string(&e, b"Id"), attr_string(&e, b"Target"))
                {
                    targets.insert(id, target);
                }
            }
            _ => {}
        }
    }

    let mut masters = HashMap::new();
    let mut reader = Reader::from_str(&index);
    let mut current_master: Option<(String, String)> = None;
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"Master" => {
                let id = attr_string(&e, b"ID").unwrap_or_default();
                let name_u = attr_string(&e, b"NameU").unwrap_or_default();
                current_master = Some((id, name_u));
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"Rel" => {
                if let (Some((id, name_u)), Some(rel_id)) =
                    (current_master.as_ref(), attr_string(&e, b"r:id"))
                    && let Some(target) = targets.get(&rel_id)
                {
                    let master_path = format!("visio/masters/{target}");
                    let content = part_text(parts, &master_path)?;
                    let geometry_rows = count_first_geometry_rows(&content)?;
                    masters.insert(
                        name_u.clone(),
                        MasterInfo {
                            id: id.clone(),
                            geometry_rows,
                        },
                    );
                }
            }
            Event::End(e) if e.name().as_ref() == b"Master" => {
                current_master = None;
            }
            _ => {}
        }
    }
    Ok(masters)
}

fn count_first_geometry_rows(master_xml: &str) -> Result<usize, VsdxError> {
    let mut reader = Reader::from_str(master_xml);
    let mut in_geom0 = false;
    let mut count = 0usize;
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"Section" => {
                if attr_string(&e, b"N").as_deref() == Some("Geometry")
                    && attr_string(&e, b"IX").as_deref() == Some("0")
                {
                    in_geom0 = true;
                }
            }
            Event::Start(e) | Event::Empty(e) if in_geom0 && e.name().as_ref() == b"Row" => {
                if attr_string(&e, b"T").is_some() {
                    count += 1;
                }
            }
            Event::End(e) if in_geom0 && e.name().as_ref() == b"Section" => {
                break;
            }
            _ => {}
        }
    }
    Ok(count)
}

fn attr_string(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == name {
            return attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(std::borrow::Cow::into_owned);
        }
    }
    None
}

fn unzip_parts(bytes: &[u8]) -> Result<Parts, VsdxError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut parts = Parts::new();
    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx)?;
        if entry.is_dir() {
            continue;
        }
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut buf)?;
        parts.insert(entry.name().to_owned(), buf);
    }
    Ok(parts)
}

fn zip_parts(parts: &Parts) -> Result<Vec<u8>, VsdxError> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(6));

        // Write [Content_Types].xml first because some OPC readers expect it at entry 0.
        if let Some(ct) = parts.get("[Content_Types].xml") {
            writer.start_file("[Content_Types].xml", options)?;
            writer.write_all(ct)?;
        }
        for (name, data) in parts {
            if name == "[Content_Types].xml" {
                continue;
            }
            writer.start_file(name, options)?;
            writer.write_all(data)?;
        }
        writer.finish()?;
    }
    Ok(cursor.into_inner())
}

fn part_text(parts: &Parts, name: &str) -> Result<String, VsdxError> {
    let bytes = parts
        .get(name)
        .ok_or_else(|| VsdxError::MissingPart(name.to_owned()))?;
    String::from_utf8(bytes.clone()).map_err(|_| VsdxError::Utf8(name.to_owned()))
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

/// Remove starter author/thumbnail/custom metadata and emit clean OPC package XML.
fn clean_package(mut parts: Parts, title: &str) -> Result<Parts, VsdxError> {
    parts.remove("docProps/thumbnail.emf");
    parts.remove("docProps/custom.xml");

    let content_types = part_text(&parts, "[Content_Types].xml")?;
    let cleaned_ct = strip_custom_content_type(&content_types)?;
    parts.insert("[Content_Types].xml".to_owned(), cleaned_ct);

    parts.insert("_rels/.rels".to_owned(), build_root_rels_xml()?);
    parts.insert("docProps/core.xml".to_owned(), build_core_props_xml(title)?);
    parts.insert("docProps/app.xml".to_owned(), build_app_props_xml()?);

    Ok(parts)
}

fn strip_custom_content_type(xml: &str) -> Result<Vec<u8>, VsdxError> {
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Empty(e) if e.name().as_ref() == b"Override" => {
                if attr_string(&e, b"PartName").as_deref() == Some("/docProps/custom.xml") {
                    continue;
                }
                writer.write_event(Event::Empty(e))?;
            }
            other => writer.write_event(other)?,
        }
    }
    Ok(writer.into_inner().into_inner())
}

fn build_root_rels_xml() -> Result<Vec<u8>, VsdxError> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new(
        "1.0",
        Some("UTF-8"),
        Some("yes"),
    )))?;
    writer
        .create_element("Relationships")
        .with_attribute((
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        ))
        .write_inner_content(|w| {
            for (id, ty, target) in [
                (
                    "rId1",
                    "http://schemas.microsoft.com/visio/2010/relationships/document",
                    "visio/document.xml",
                ),
                (
                    "rId2",
                    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties",
                    "docProps/core.xml",
                ),
                (
                    "rId3",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties",
                    "docProps/app.xml",
                ),
            ] {
                w.create_element("Relationship")
                    .with_attributes([("Id", id), ("Type", ty), ("Target", target)])
                    .write_empty()?;
            }
            Ok(())
        })?;
    Ok(writer.into_inner().into_inner())
}

fn build_core_props_xml(title: &str) -> Result<Vec<u8>, VsdxError> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new(
        "1.0",
        Some("UTF-8"),
        Some("yes"),
    )))?;
    writer
        .create_element("cp:coreProperties")
        .with_attributes([
            (
                "xmlns:cp",
                "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
            ),
            ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
        ])
        .write_inner_content(|w| {
            w.create_element("dc:title")
                .write_text_content(BytesText::new(title))?;
            w.create_element("dc:language")
                .write_text_content(BytesText::new("en-US"))?;
            Ok(())
        })?;
    Ok(writer.into_inner().into_inner())
}

fn build_app_props_xml() -> Result<Vec<u8>, VsdxError> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new(
        "1.0",
        Some("UTF-8"),
        Some("yes"),
    )))?;
    writer
        .create_element("Properties")
        .with_attribute((
            "xmlns",
            "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties",
        ))
        .write_inner_content(|w| {
            w.create_element("Application")
                .write_text_content(BytesText::new("Microsoft Visio"))?;
            Ok(())
        })?;
    Ok(writer.into_inner().into_inner())
}

#[derive(Debug, Clone, Copy)]
enum Outline {
    Box,
    Process,
    Decision,
    Subprocess,
    Start,
    End,
    Document,
    Top,
}

impl From<StepKind> for Outline {
    fn from(kind: StepKind) -> Self {
        match kind {
            StepKind::Process => Self::Process,
            StepKind::Decision => Self::Decision,
            StepKind::Subprocess => Self::Subprocess,
            StepKind::Start => Self::Start,
            StepKind::End => Self::End,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum RowKind {
    Move,
    Line,
    Arc,
}

impl RowKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Move => "MoveTo",
            Self::Line => "LineTo",
            Self::Arc => "ArcTo",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Vertex {
    kind: RowKind,
    x: f64,
    y: f64,
    a: Option<f64>,
}

fn outline_vertices(kind: Outline, width: f64, height: f64) -> Vec<Vertex> {
    match kind {
        Outline::Box | Outline::Process | Outline::Subprocess => vec![
            Vertex {
                kind: RowKind::Move,
                x: 0.0,
                y: 0.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 0.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.0,
                y: 0.0,
                a: None,
            },
        ],
        Outline::Decision => vec![
            Vertex {
                kind: RowKind::Move,
                x: 0.5,
                y: 0.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 0.5,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.5,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.0,
                y: 0.5,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.5,
                y: 0.0,
                a: None,
            },
        ],
        Outline::Start | Outline::End => {
            let r = if width > 0.0 {
                (height / 2.0 / width).min(0.5)
            } else {
                0.5
            };
            vec![
                Vertex {
                    kind: RowKind::Move,
                    x: r,
                    y: 0.0,
                    a: None,
                },
                Vertex {
                    kind: RowKind::Line,
                    x: 1.0 - r,
                    y: 0.0,
                    a: None,
                },
                Vertex {
                    kind: RowKind::Arc,
                    x: 1.0 - r,
                    y: 1.0,
                    a: Some(0.5),
                },
                Vertex {
                    kind: RowKind::Line,
                    x: r,
                    y: 1.0,
                    a: None,
                },
                Vertex {
                    kind: RowKind::Arc,
                    x: r,
                    y: 0.0,
                    a: Some(0.5),
                },
            ]
        }
        Outline::Top => vec![
            Vertex {
                kind: RowKind::Move,
                x: 0.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 1.0,
                a: None,
            },
        ],
        Outline::Document => vec![
            Vertex {
                kind: RowKind::Move,
                x: 0.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 0.15,
                a: None,
            },
            Vertex {
                kind: RowKind::Arc,
                x: 0.5,
                y: 0.15,
                a: Some(-0.12),
            },
            Vertex {
                kind: RowKind::Arc,
                x: 0.0,
                y: 0.15,
                a: Some(0.12),
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.0,
                y: 1.0,
                a: None,
            },
        ],
    }
}

#[derive(Debug, Clone, Copy)]
struct Glue {
    sheet: usize,
    row: usize,
}

#[derive(Debug, Clone, Copy, Default)]
enum Align {
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default)]
struct Margins {
    left: Option<f64>,
    right: Option<f64>,
    top: Option<f64>,
    bottom: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct ShapeStyle<'a> {
    fill: Option<&'a str>,
    line: Option<&'a str>,
    weight: f64,
    dashed: bool,
    text: Option<&'a str>,
    font: &'a str,
    color: &'a str,
    bold: bool,
    size: f64,
    align: Align,
    vertical: bool,
    margins: Margins,
    name: Option<&'a str>,
    connections: &'a [Point],
    step_id: Option<&'a str>,
}

impl Default for ShapeStyle<'_> {
    fn default() -> Self {
        Self {
            fill: Some(PAPER),
            line: Some(INK),
            weight: STROKE,
            dashed: false,
            text: None,
            font: FONT,
            color: INK,
            bold: false,
            size: STEP_FONT_SIZE,
            align: Align::Center,
            vertical: false,
            margins: Margins::default(),
            name: None,
            connections: &[],
            step_id: None,
        }
    }
}

struct ConnectRecord {
    from_sheet: usize,
    from_cell: &'static str,
    from_part: usize,
    to_sheet: usize,
    to_row: usize,
}

struct PageWriter {
    next_id: usize,
    shapes_writer: XmlWriter,
    connects: Vec<ConnectRecord>,
    page_height: f64,
}

impl PageWriter {
    fn new(page_height: f64) -> Self {
        Self {
            next_id: 1,
            shapes_writer: Writer::new(Cursor::new(Vec::new())),
            connects: Vec::new(),
            page_height,
        }
    }

    fn x(px: f64) -> f64 {
        px / PX_PER_INCH
    }

    fn y(&self, px: f64) -> f64 {
        self.page_height - px / PX_PER_INCH
    }

    fn shape(
        &mut self,
        rect: Rect,
        kind: Outline,
        style: ShapeStyle<'_>,
    ) -> Result<usize, VsdxError> {
        let id = self.next_id;
        self.next_id += 1;
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let pin_x = Self::x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        let id_s = id.to_string();

        let line_pattern = if style.line.is_none() {
            0.0
        } else if style.dashed {
            2.0
        } else {
            1.0
        };

        let mut shape_elem = self
            .shapes_writer
            .create_element("Shape")
            .with_attribute(("ID", id_s.as_str()));
        if let Some(name) = style.name {
            shape_elem = shape_elem.with_attributes([("NameU", name), ("Name", name)]);
        }
        shape_elem
            .with_attributes([
                ("Type", "Shape"),
                ("LineStyle", "3"),
                ("FillStyle", "3"),
                ("TextStyle", "3"),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", pin_x, None)?;
                write_cell_num(w, "PinY", pin_y, None)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, None)?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Width*0.5"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Height*0.5"))?;
                write_cell_str(w, "LayerMember", "0", None)?;
                write_cell_str(w, "FillForegnd", style.fill.unwrap_or(PAPER), None)?;
                write_cell_num(
                    w,
                    "FillPattern",
                    if style.fill.is_none() { 0.0 } else { 1.0 },
                    None,
                )?;
                write_cell_str(w, "LineColor", style.line.unwrap_or(INK), None)?;
                write_cell_num(w, "LineWeight", style.weight / PX_PER_INCH, None)?;
                write_cell_num(w, "LinePattern", line_pattern, None)?;
                write_text_block(w, &style, width, height)?;
                write_text_style(w, style.font, style.size, style.bold, style.color)?;
                write_paragraph(w, style.align)?;

                if !style.connections.is_empty() && rect.width > 0.0 && rect.height > 0.0 {
                    w.create_element("Section")
                        .with_attribute(("N", "Connection"))
                        .write_inner_content(|w| {
                            for (index, pt) in style.connections.iter().enumerate() {
                                let fx = pt.x / rect.width;
                                let fy = 1.0 - pt.y / rect.height;
                                let ix_s = index.to_string();
                                let xf = format!("Width*{}", num(fx));
                                let yf = format!("Height*{}", num(fy));
                                w.create_element("Row")
                                    .with_attributes([("T", "Connection"), ("IX", ix_s.as_str())])
                                    .write_inner_content(|w| {
                                        write_cell_num(w, "X", fx * width, Some(&xf))?;
                                        write_cell_num(w, "Y", fy * height, Some(&yf))?;
                                        write_cell_num(w, "DirX", 0.0, None)?;
                                        write_cell_num(w, "DirY", 0.0, None)?;
                                        write_cell_num(w, "Type", 0.0, None)?;
                                        write_cell_num(w, "AutoGen", 0.0, None)?;
                                        Ok(())
                                    })?;
                            }
                            Ok(())
                        })?;
                }

                if let Some(step_id) = style.step_id {
                    write_property(w, "StepId", step_id)?;
                }

                // Primary geometry section
                write_geometry_section(
                    w,
                    0,
                    matches!(kind, Outline::Top),
                    &outline_vertices(kind, width, height),
                    width,
                    height,
                )?;

                // Subprocess side bars (14% from each edge)
                if matches!(kind, Outline::Subprocess) {
                    for (bar_idx, bar_x) in [SUBPROCESS_BAR, 1.0 - SUBPROCESS_BAR]
                        .into_iter()
                        .enumerate()
                    {
                        let bar = [
                            Vertex {
                                kind: RowKind::Move,
                                x: bar_x,
                                y: 0.0,
                                a: None,
                            },
                            Vertex {
                                kind: RowKind::Line,
                                x: bar_x,
                                y: 1.0,
                                a: None,
                            },
                        ];
                        write_geometry_section(w, bar_idx + 1, true, &bar, width, height)?;
                    }
                }

                write_text_elem(w, style.text)?;
                Ok(())
            })?;

        Ok(id)
    }

    fn logo(&mut self, rect: Rect, logo: &Logo) -> Result<usize, VsdxError> {
        let id = self.next_id;
        self.next_id += 1;
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let sx = width / logo.width;
        let sy = height / logo.height;
        let pin_x = Self::x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        let id_s = id.to_string();

        let mut all_polygons: Vec<Vec<Point>> = Vec::new();
        for path in logo.paths {
            all_polygons.extend(path_polygons(path)?);
        }

        self.shapes_writer
            .create_element("Shape")
            .with_attributes([
                ("ID", id_s.as_str()),
                ("NameU", "Logo"),
                ("Name", "Logo"),
                ("Type", "Shape"),
                ("LineStyle", "3"),
                ("FillStyle", "3"),
                ("TextStyle", "3"),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", pin_x, None)?;
                write_cell_num(w, "PinY", pin_y, None)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, None)?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Width*0.5"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Height*0.5"))?;
                write_cell_str(w, "LayerMember", "0", None)?;
                write_cell_str(w, "FillForegnd", logo.color, None)?;
                write_cell_num(w, "FillPattern", 1.0, None)?;
                write_cell_num(w, "LinePattern", 0.0, None)?;

                for (section_idx, polygon) in all_polygons.iter().enumerate() {
                    let Some(&first) = polygon.first() else {
                        continue;
                    };
                    let ix_s = section_idx.to_string();
                    w.create_element("Section")
                        .with_attributes([("N", "Geometry"), ("IX", ix_s.as_str())])
                        .write_inner_content(|w| {
                            write_cell_num(w, "NoFill", 0.0, None)?;
                            write_cell_num(w, "NoLine", 1.0, None)?;
                            write_cell_num(w, "NoShow", 0.0, None)?;
                            write_cell_num(w, "NoSnap", 0.0, None)?;
                            for (index, pt) in
                                polygon.iter().chain(std::iter::once(&first)).enumerate()
                            {
                                let row_t = if index == 0 { "MoveTo" } else { "LineTo" };
                                let row_ix = (index + 1).to_string();
                                w.create_element("Row")
                                    .with_attributes([("T", row_t), ("IX", row_ix.as_str())])
                                    .write_inner_content(|w| {
                                        write_cell_num(w, "X", pt.x * sx, None)?;
                                        write_cell_num(w, "Y", height - pt.y * sy, None)?;
                                        Ok(())
                                    })?;
                            }
                            Ok(())
                        })?;
                }
                Ok(())
            })?;

        Ok(id)
    }

    fn line(
        &mut self,
        path: &[Point],
        hops: &[Hop],
        from: Glue,
        to: Glue,
        master: &MasterInfo,
        label: Option<&str>,
    ) -> Result<usize, VsdxError> {
        let id = self.next_id;
        self.next_id += 1;

        let page_pt = |pt: Point| Point::new(Self::x(pt.x), self.y(pt.y));
        let raw_points: Vec<Point> = path.iter().copied().map(page_pt).collect();
        let points = if hops.is_empty() {
            padded_path(&raw_points, master.geometry_rows)
        } else {
            raw_points
        };
        let (Some(&begin), Some(&end)) = (points.first(), points.last()) else {
            return Ok(id);
        };

        let width = end.x - begin.x;
        let height = end.y - begin.y;
        let glue_formula = |g: Glue| {
            format!(
                "PAR(PNT(Sheet.{}!Connections.X{},Sheet.{}!Connections.Y{}))",
                g.sheet,
                g.row + 1,
                g.sheet,
                g.row + 1,
            )
        };

        let mut vertices: Vec<(RowKind, Point, Option<f64>)> = Vec::new();
        for (index, &pt) in points.iter().enumerate() {
            if index == 0 {
                vertices.push((RowKind::Move, pt, None));
                continue;
            }
            let a = points[index - 1];
            let dx = signum_zero(pt.x - a.x);
            let dy = signum_zero(pt.y - a.y);
            let r = HOP_RADIUS / PX_PER_INCH;
            for hop in hops.iter().filter(|h| h.segment == index - 1) {
                let c = page_pt(hop.at);
                vertices.push((RowKind::Line, Point::new(c.x - dx * r, c.y - dy * r), None));
                let bulge = if dx > 0.0 || dy > 0.0 { -r } else { r };
                vertices.push((
                    RowKind::Arc,
                    Point::new(c.x + dx * r, c.y + dy * r),
                    Some(bulge),
                ));
            }
            vertices.push((RowKind::Line, pt, None));
        }

        let id_s = id.to_string();
        let from_f = glue_formula(from);
        let to_f = glue_formula(to);
        let beg_trig = format!("_XFTRIGGER(Sheet.{}!EventXFMod)", from.sheet);
        let end_trig = format!("_XFTRIGGER(Sheet.{}!EventXFMod)", to.sheet);
        let label_at = label.map(|_| label_point_inches(&points));

        self.shapes_writer
            .create_element("Shape")
            .with_attributes([
                ("ID", id_s.as_str()),
                ("Type", "Shape"),
                ("Master", master.id.as_str()),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", f64::midpoint(begin.x, end.x), Some("Inh"))?;
                write_cell_num(w, "PinY", f64::midpoint(begin.y, end.y), Some("Inh"))?;
                write_cell_num(w, "Width", width, Some("Inh"))?;
                write_cell_num(w, "Height", height, Some("Inh"))?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Inh"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Inh"))?;
                write_cell_num(w, "BeginX", begin.x, Some(&from_f))?;
                write_cell_num(w, "BeginY", begin.y, Some(&from_f))?;
                write_cell_num(w, "EndX", end.x, Some(&to_f))?;
                write_cell_num(w, "EndY", end.y, Some(&to_f))?;
                write_cell_num(w, "BegTrigger", 2.0, Some(&beg_trig))?;
                write_cell_num(w, "EndTrigger", 2.0, Some(&end_trig))?;
                write_cell_str(w, "LayerMember", "1", None)?;
                write_cell_num(w, "ShapeRouteStyle", 1.0, None)?;
                write_cell_str(w, "LineColor", INK, None)?;
                write_cell_num(w, "LineWeight", STROKE / PX_PER_INCH, None)?;
                write_cell_num(w, "EndArrow", 1.0, None)?;
                write_cell_num(w, "EndArrowSize", 2.0, None)?;

                if let Some(pos) = label_at {
                    write_cell_num(w, "TxtPinX", pos.x - begin.x, None)?;
                    write_cell_num(w, "TxtPinY", pos.y - begin.y, None)?;
                    w.create_element("Section")
                        .with_attribute(("N", "Control"))
                        .write_inner_content(|w| {
                            w.create_element("Row")
                                .with_attribute(("N", "TextPosition"))
                                .write_inner_content(|w| {
                                    write_cell_num(w, "X", pos.x - begin.x, None)?;
                                    write_cell_num(w, "Y", pos.y - begin.y, None)?;
                                    Ok(())
                                })?;
                            Ok(())
                        })?;
                }

                write_text_style(w, FONT, LINE_FONT_SIZE, false, INK)?;
                w.create_element("Section")
                    .with_attributes([("N", "Geometry"), ("IX", "0")])
                    .write_inner_content(|w| {
                        write_cell_num(w, "NoFill", 1.0, None)?;
                        write_cell_num(w, "NoLine", 0.0, None)?;
                        write_cell_num(w, "NoShow", 0.0, None)?;
                        write_cell_num(w, "NoSnap", 0.0, None)?;
                        write_cell_num(w, "NoQuickDrag", 0.0, None)?;
                        for (index, (kind, at, bulge)) in vertices.iter().enumerate() {
                            let row_ix = (index + 1).to_string();
                            w.create_element("Row")
                                .with_attributes([("T", kind.as_str()), ("IX", row_ix.as_str())])
                                .write_inner_content(|w| {
                                    write_cell_num(w, "X", at.x - begin.x, None)?;
                                    write_cell_num(w, "Y", at.y - begin.y, None)?;
                                    if let Some(b) = bulge {
                                        write_cell_num(w, "A", *b, None)?;
                                    }
                                    Ok(())
                                })?;
                        }
                        Ok(())
                    })?;
                write_text_elem(w, label)?;
                Ok(())
            })?;

        self.connects.push(ConnectRecord {
            from_sheet: id,
            from_cell: "BeginX",
            from_part: 9,
            to_sheet: from.sheet,
            to_row: from.row,
        });
        self.connects.push(ConnectRecord {
            from_sheet: id,
            from_cell: "EndX",
            from_part: 12,
            to_sheet: to.sheet,
            to_row: to.row,
        });
        Ok(id)
    }

    fn into_xml_bytes(self) -> Result<Vec<u8>, VsdxError> {
        let shapes_bytes = self.shapes_writer.into_inner().into_inner();
        let mut writer = Writer::new(Cursor::new(Vec::new()));
        writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("utf-8"), None)))?;
        writer
            .create_element("PageContents")
            .with_attributes([
                (
                    "xmlns",
                    "http://schemas.microsoft.com/office/visio/2012/main",
                ),
                (
                    "xmlns:r",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                ),
                ("xml:space", "preserve"),
            ])
            .write_inner_content(|w| {
                w.create_element("Shapes").write_inner_content(|w| {
                    w.get_mut().write_all(&shapes_bytes)?;
                    Ok(())
                })?;
                if !self.connects.is_empty() {
                    w.create_element("Connects").write_inner_content(|w| {
                        for rec in &self.connects {
                            let from_s = rec.from_sheet.to_string();
                            let from_p = rec.from_part.to_string();
                            let to_s = rec.to_sheet.to_string();
                            let to_cell = format!("Connections.X{}", rec.to_row + 1);
                            let to_p = (100 + rec.to_row).to_string();
                            w.create_element("Connect")
                                .with_attributes([
                                    ("FromSheet", from_s.as_str()),
                                    ("FromCell", rec.from_cell),
                                    ("FromPart", from_p.as_str()),
                                    ("ToSheet", to_s.as_str()),
                                    ("ToCell", to_cell.as_str()),
                                    ("ToPart", to_p.as_str()),
                                ])
                                .write_empty()?;
                        }
                        Ok(())
                    })?;
                }
                Ok(())
            })?;
        Ok(writer.into_inner().into_inner())
    }
}

fn write_geometry_section(
    w: &mut XmlWriter,
    section_ix: usize,
    no_fill: bool,
    vertices: &[Vertex],
    width: f64,
    height: f64,
) -> std::io::Result<()> {
    let ix_s = section_ix.to_string();
    w.create_element("Section")
        .with_attributes([("N", "Geometry"), ("IX", ix_s.as_str())])
        .write_inner_content(|w| {
            write_cell_num(w, "NoFill", if no_fill { 1.0 } else { 0.0 }, None)?;
            write_cell_num(w, "NoLine", 0.0, None)?;
            write_cell_num(w, "NoShow", 0.0, None)?;
            write_cell_num(w, "NoSnap", 0.0, None)?;
            for (index, v) in vertices.iter().enumerate() {
                let row_ix = (index + 1).to_string();
                let xf = format!("Width*{}", num(v.x));
                let yf = format!("Height*{}", num(v.y));
                let af = v.a.map(|a| format!("Height*{}", num(a)));
                w.create_element("Row")
                    .with_attributes([("T", v.kind.as_str()), ("IX", row_ix.as_str())])
                    .write_inner_content(|w| {
                        write_cell_num(w, "X", v.x * width, Some(&xf))?;
                        write_cell_num(w, "Y", v.y * height, Some(&yf))?;
                        if let (Some(a), Some(a_formula)) = (v.a, af.as_deref()) {
                            write_cell_num(w, "A", a * height, Some(a_formula))?;
                        }
                        Ok(())
                    })?;
            }
            Ok(())
        })?;
    Ok(())
}

/// Pad a polyline with midpoints in its first segment until it has at least `rows` points.
pub fn padded_path(points: &[Point], rows: usize) -> Vec<Point> {
    let mut padded = points.to_vec();
    while padded.len() >= 2 && padded.len() < rows {
        let a = padded[0];
        let b = padded[1];
        padded.insert(
            1,
            Point::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y)),
        );
    }
    padded
}

fn label_point_inches(points: &[Point]) -> Point {
    let [a, b, ..] = points else {
        return points.first().copied().unwrap_or(Point::ZERO);
    };
    let length = (b.x - a.x).hypot(b.y - a.y);
    let denom = if length > 1e-6 { length } else { 1.0 };
    let along = 0.25_f64.min(denom / 2.0);
    Point::new(
        a.x + ((b.x - a.x) / denom) * along,
        a.y + ((b.y - a.y) / denom) * along,
    )
}

fn write_text_style(
    w: &mut XmlWriter,
    font: &str,
    size: f64,
    bold: bool,
    color: &str,
) -> std::io::Result<()> {
    w.create_element("Section")
        .with_attribute(("N", "Character"))
        .write_inner_content(|w| {
            w.create_element("Row")
                .with_attribute(("IX", "0"))
                .write_inner_content(|w| {
                    write_cell_str(w, "Font", font, None)?;
                    write_cell_str(w, "Color", color, None)?;
                    write_cell_num(w, "Size", size / PX_PER_INCH, None)?;
                    write_cell_num(w, "Style", if bold { 1.0 } else { 0.0 }, None)?;
                    Ok(())
                })?;
            Ok(())
        })?;
    Ok(())
}

fn write_paragraph(w: &mut XmlWriter, align: Align) -> std::io::Result<()> {
    let v = match align {
        Align::Center => 1.0,
        Align::Right => 2.0,
    };
    w.create_element("Section")
        .with_attribute(("N", "Paragraph"))
        .write_inner_content(|w| {
            w.create_element("Row")
                .with_attribute(("IX", "0"))
                .write_inner_content(|w| {
                    write_cell_num(w, "HorzAlign", v, None)?;
                    Ok(())
                })?;
            Ok(())
        })?;
    Ok(())
}

fn write_text_block(
    w: &mut XmlWriter,
    style: &ShapeStyle<'_>,
    width: f64,
    height: f64,
) -> std::io::Result<()> {
    let margin = |v: Option<f64>| v.unwrap_or(2.0) / PX_PER_INCH;
    write_cell_num(w, "LeftMargin", margin(style.margins.left), None)?;
    write_cell_num(w, "RightMargin", margin(style.margins.right), None)?;
    write_cell_num(w, "TopMargin", margin(style.margins.top), None)?;
    write_cell_num(w, "BottomMargin", margin(style.margins.bottom), None)?;
    if style.vertical {
        write_cell_num(w, "TxtPinX", width / 2.0, Some("Width*0.5"))?;
        write_cell_num(w, "TxtPinY", height / 2.0, Some("Height*0.5"))?;
        write_cell_num(w, "TxtWidth", height, Some("Height*1"))?;
        write_cell_num(w, "TxtHeight", width, Some("Width*1"))?;
        write_cell_num(w, "TxtLocPinX", height / 2.0, Some("TxtWidth*0.5"))?;
        write_cell_num(w, "TxtLocPinY", width / 2.0, Some("TxtHeight*0.5"))?;
        write_cell_num(w, "TxtAngle", FRAC_PI_2, None)?;
    }
    Ok(())
}

fn write_property(w: &mut XmlWriter, name: &str, value: &str) -> std::io::Result<()> {
    w.create_element("Section")
        .with_attribute(("N", "Property"))
        .write_inner_content(|w| {
            w.create_element("Row")
                .with_attribute(("N", name))
                .write_inner_content(|w| {
                    write_cell_str(w, "Value", value, None)?;
                    write_cell_num(w, "Invisible", 1.0, None)?;
                    Ok(())
                })?;
            Ok(())
        })?;
    Ok(())
}

fn write_text_elem(w: &mut XmlWriter, value: Option<&str>) -> std::io::Result<()> {
    if let Some(v) = value
        && !v.is_empty()
    {
        w.create_element("Text")
            .write_text_content(BytesText::new(v))?;
    }
    Ok(())
}

fn write_cell_num(
    w: &mut XmlWriter,
    name: &str,
    value: f64,
    formula: Option<&str>,
) -> std::io::Result<()> {
    let val_s = num(value);
    write_cell_str(w, name, &val_s, formula)
}

fn write_cell_str(
    w: &mut XmlWriter,
    name: &str,
    value: &str,
    formula: Option<&str>,
) -> std::io::Result<()> {
    let mut elem = w
        .create_element("Cell")
        .with_attributes([("N", name), ("V", value)]);
    if let Some(f) = formula {
        elem = elem.with_attribute(("F", f));
    }
    elem.write_empty()?;
    Ok(())
}

fn num(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let rounded = (value * 1e6).round() / 1e6;
    let normalized = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{normalized}")
}

fn signum_zero(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}
