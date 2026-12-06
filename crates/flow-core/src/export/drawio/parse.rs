//! Low-level draw.io XML parser supporting uncompressed and deflate-compressed `<diagram>` blocks.

use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::read::DeflateDecoder;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::model::Point;
use crate::parse::FlowError;

#[derive(Debug, Default)]
pub(super) struct RawCell {
    pub id: String,
    pub parent: String,
    pub value: String,
    pub style: HashMap<String, String>,
    pub vertex: bool,
    pub edge: bool,
    pub source: Option<String>,
    pub target: Option<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub points: Vec<Point>,
    pub object_attrs: BTreeMap<String, String>,
}

pub(super) struct ParsedDiagram {
    pub id: String,
    pub name: String,
    pub page_count: usize,
    pub cells: Vec<RawCell>,
}

pub(super) fn parse_first_diagram(xml: &str) -> Result<ParsedDiagram, FlowError> {
    let mut reader = Reader::from_str(xml);
    let mut in_first_diagram = false;
    let mut saw_diagram = false;
    let mut saw_graph_model = false;
    let mut diagram_count = 0usize;
    let mut diagram_id = String::new();
    let mut diagram_name = String::new();
    let mut encoded_payload = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) if e.name().as_ref() == b"diagram" => {
                diagram_count += 1;
                if !saw_diagram {
                    saw_diagram = true;
                    in_first_diagram = true;
                    diagram_id = attr_str(&e, b"id").unwrap_or_default();
                    diagram_name = attr_str(&e, b"name").unwrap_or_default();
                }
            }
            Ok(Event::Empty(e)) if e.name().as_ref() == b"diagram" => {
                diagram_count += 1;
            }
            Ok(Event::Start(e)) if e.name().as_ref() == b"mxGraphModel" => {
                if in_first_diagram || !saw_diagram {
                    saw_graph_model = true;
                }
            }
            Ok(Event::End(e)) if in_first_diagram && e.name().as_ref() == b"diagram" => {
                in_first_diagram = false;
            }
            Ok(Event::Text(t)) if in_first_diagram && !saw_graph_model => {
                if let Ok(text) = t.decode() {
                    encoded_payload.push_str(text.trim());
                }
            }
            Ok(_) => {}
            Err(err) => {
                return Err(FlowError::Validation(format!(
                    "could not parse draw.io XML: {err}"
                )));
            }
        }
    }

    let model_xml = if saw_graph_model {
        xml.to_owned()
    } else if saw_diagram && !encoded_payload.is_empty() {
        decompress_diagram_payload(&encoded_payload)?
    } else {
        return Err(FlowError::Validation(
            "draw.io file does not contain a diagram or mxGraphModel".to_owned(),
        ));
    };

    let cells = parse_cells(&model_xml)?;
    Ok(ParsedDiagram {
        id: diagram_id,
        name: diagram_name,
        page_count: diagram_count.max(1),
        cells,
    })
}

fn decompress_diagram_payload(encoded: &str) -> Result<String, FlowError> {
    let compressed = STANDARD.decode(encoded.as_bytes()).map_err(|err| {
        FlowError::Validation(format!("invalid base64 in draw.io diagram: {err}"))
    })?;
    let mut decoder = DeflateDecoder::new(compressed.as_slice());
    let mut inflated = String::new();
    decoder.read_to_string(&mut inflated).map_err(|err| {
        FlowError::Validation(format!("failed to inflate draw.io diagram payload: {err}"))
    })?;
    percent_decode(&inflated)
}

fn percent_decode(input: &str) -> Result<String, FlowError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] == b'%'
            && idx + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[idx + 1]), hex_val(bytes[idx + 2]))
        {
            out.push((hi << 4) | lo);
            idx += 3;
            continue;
        }
        out.push(bytes[idx]);
        idx += 1;
    }
    String::from_utf8(out)
        .map_err(|_| FlowError::Validation("invalid UTF-8 in draw.io diagram payload".to_owned()))
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_cells(xml: &str) -> Result<Vec<RawCell>, FlowError> {
    let mut reader = Reader::from_str(xml);
    let mut cells: Vec<RawCell> = Vec::new();
    let mut in_root = false;
    let mut active_wrapper: Option<(String, String, BTreeMap<String, String>)> = None;
    let mut current: Option<RawCell> = None;
    let mut in_points_array = false;

    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) if e.name().as_ref() == b"root" => {
                in_root = true;
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"root" => {
                if let Some(cell) = current.take() {
                    cells.push(cell);
                }
                break;
            }
            Ok(Event::Start(e))
                if in_root && matches!(e.name().as_ref(), b"object" | b"UserObject") =>
            {
                let mut id = String::new();
                let mut label = String::new();
                let mut attrs = BTreeMap::new();
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
                    let val = attr
                        .normalized_value(XmlVersion::Implicit1_0)
                        .map_or_default(std::borrow::Cow::into_owned);
                    if key == "id" {
                        id = val;
                    } else if key == "label" {
                        label = val;
                    } else {
                        attrs.insert(key, val);
                    }
                }
                active_wrapper = Some((id, label, attrs));
            }
            Ok(Event::End(e))
                if in_root && matches!(e.name().as_ref(), b"object" | b"UserObject") =>
            {
                active_wrapper = None;
            }
            Ok(Event::Start(e)) if in_root && e.name().as_ref() == b"mxCell" => {
                current = Some(build_raw_cell(&e, active_wrapper.take()));
            }
            Ok(Event::Empty(e)) if in_root && e.name().as_ref() == b"mxCell" => {
                cells.push(build_raw_cell(&e, active_wrapper.take()));
            }
            Ok(Event::End(e)) if in_root && e.name().as_ref() == b"mxCell" => {
                if let Some(cell) = current.take() {
                    cells.push(cell);
                }
                in_points_array = false;
            }
            Ok(Event::Start(e) | Event::Empty(e))
                if current.is_some() && e.name().as_ref() == b"mxGeometry" =>
            {
                if let Some(cell) = current.as_mut() {
                    cell.x = attr_f64(&e, b"x").unwrap_or(0.0);
                    cell.y = attr_f64(&e, b"y").unwrap_or(0.0);
                    cell.width = attr_f64(&e, b"width").unwrap_or(0.0);
                    cell.height = attr_f64(&e, b"height").unwrap_or(0.0);
                }
            }
            Ok(Event::Start(e))
                if current.is_some()
                    && e.name().as_ref() == b"Array"
                    && attr_str(&e, b"as").as_deref() == Some("points") =>
            {
                in_points_array = true;
            }
            Ok(Event::End(e)) if in_points_array && e.name().as_ref() == b"Array" => {
                in_points_array = false;
            }
            Ok(Event::Empty(e) | Event::Start(e))
                if in_points_array && e.name().as_ref() == b"mxPoint" =>
            {
                if let Some(cell) = current.as_mut()
                    && let (Some(px), Some(py)) = (attr_f64(&e, b"x"), attr_f64(&e, b"y"))
                {
                    cell.points.push(Point::new(px, py));
                }
            }
            Ok(_) => {}
            Err(err) => {
                return Err(FlowError::Validation(format!(
                    "could not parse draw.io mxGraphModel: {err}"
                )));
            }
        }
    }

    Ok(cells)
}

fn build_raw_cell(
    e: &BytesStart<'_>,
    wrapper: Option<(String, String, BTreeMap<String, String>)>,
) -> RawCell {
    let mut cell = RawCell::default();
    if let Some((id, label, attrs)) = wrapper {
        cell.id = id;
        cell.value = label;
        cell.object_attrs = attrs;
    }
    if let Some(id) = attr_str(e, b"id") {
        cell.id = id;
    }
    if let Some(val) = attr_str(e, b"value") {
        cell.value = val;
    }
    cell.parent = attr_str(e, b"parent").unwrap_or_default();
    cell.style = parse_style(attr_str(e, b"style").as_deref().unwrap_or(""));
    cell.vertex = attr_str(e, b"vertex").as_deref() == Some("1");
    cell.edge = attr_str(e, b"edge").as_deref() == Some("1");
    cell.source = attr_str(e, b"source");
    cell.target = attr_str(e, b"target");
    if cell.style.get("html").map(String::as_str) == Some("1") {
        cell.value = strip_html(&cell.value);
    }
    cell
}

fn parse_style(style: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for token in style.split(';') {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_owned(), v.trim().to_owned());
        } else {
            map.insert(trimmed.to_owned(), String::new());
        }
    }
    map
}

fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in input.chars() {
        if ch == '<' {
            in_tag = true;
            tag.clear();
        } else if ch == '>' && in_tag {
            in_tag = false;
            let lower = tag.trim().to_ascii_lowercase();
            if (lower.starts_with("br") || lower == "/div" || lower == "/p") && !out.ends_with('\n')
            {
                out.push('\n');
            }
        } else if in_tag {
            tag.push(ch);
        } else {
            out.push(ch);
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .trim()
        .to_owned()
}

fn attr_str(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == name {
            return attr
                .normalized_value(XmlVersion::Implicit1_0)
                .ok()
                .map(std::borrow::Cow::into_owned);
        }
    }
    None
}

fn attr_f64(e: &BytesStart<'_>, name: &[u8]) -> Option<f64> {
    attr_str(e, name)?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}
