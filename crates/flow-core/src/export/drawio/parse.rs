//! Low-level draw.io XML parser supporting uncompressed and deflate-compressed `<diagram>` blocks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::read::DeflateDecoder;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::model::{Point, StepKind};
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
    pub cells: Vec<RawCell>,
}

pub(super) fn parse_all_diagrams(xml: &str) -> Result<Vec<ParsedDiagram>, FlowError> {
    let mut reader = Reader::from_str(xml);
    let mut saw_any_diagram = false;
    let mut in_diagram = false;
    let mut current_id = String::new();
    let mut current_name = String::new();
    let mut current_start_pos: usize = 0;
    let mut current_has_model = false;
    let mut current_payload = String::new();
    let mut raw_diagrams: Vec<(String, String, String)> = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) if e.name().as_ref() == b"diagram" => {
                saw_any_diagram = true;
                in_diagram = true;
                current_id = attr_str(&e, b"id").unwrap_or_default();
                current_name = attr_str(&e, b"name").unwrap_or_default();
                current_start_pos = reader.buffer_position() as usize;
                current_has_model = false;
                current_payload.clear();
            }
            Ok(Event::Start(e)) if in_diagram && e.name().as_ref() == b"mxGraphModel" => {
                current_has_model = true;
            }
            Ok(Event::End(e)) if in_diagram && e.name().as_ref() == b"diagram" => {
                let end_pos = (reader.buffer_position() as usize).min(xml.len());
                let model_xml = if current_has_model {
                    let start = current_start_pos.min(end_pos);
                    xml[start..end_pos].to_owned()
                } else if !current_payload.trim().is_empty() {
                    decompress_diagram_payload(current_payload.trim())?
                } else {
                    String::new()
                };
                if !model_xml.is_empty() {
                    raw_diagrams.push((
                        std::mem::take(&mut current_id),
                        std::mem::take(&mut current_name),
                        model_xml,
                    ));
                }
                in_diagram = false;
                current_payload.clear();
            }
            Ok(Event::Text(t)) if in_diagram && !current_has_model => {
                if let Ok(text) = t.decode() {
                    current_payload.push_str(text.trim());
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

    if !saw_any_diagram {
        let cells = parse_cells(xml)?;
        if cells.is_empty() {
            return Err(FlowError::Validation(
                "draw.io file does not contain a diagram or mxGraphModel".to_owned(),
            ));
        }
        return Ok(vec![ParsedDiagram {
            id: String::new(),
            name: String::new(),
            cells,
        }]);
    }

    let mut parsed = Vec::with_capacity(raw_diagrams.len());
    for (id, name, model_xml) in raw_diagrams {
        let cells = parse_cells(&model_xml)?;
        parsed.push(ParsedDiagram { id, name, cells });
    }
    if parsed.is_empty() {
        return Err(FlowError::Validation(
            "draw.io file does not contain a diagram or mxGraphModel".to_owned(),
        ));
    }
    Ok(parsed)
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

pub(super) fn decode_drawio_style_value(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            match &raw[i + 1..i + 3] {
                "3B" | "3b" => {
                    out.push(';');
                    i += 3;
                    continue;
                }
                "3D" | "3d" => {
                    out.push('=');
                    i += 3;
                    continue;
                }
                "25" => {
                    out.push('%');
                    i += 3;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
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

pub(super) fn find_owning_lane(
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

pub(super) fn unique_id(base: String, used: &mut HashSet<String>) -> String {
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

pub(super) fn compute_abs_positions<'a>(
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

pub(super) fn cell_role(cell: &RawCell) -> Option<&str> {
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

pub(super) fn is_swimlane_cell(cell: &RawCell) -> bool {
    cell.style.contains_key("swimlane")
        || cell.style.get("shape").map(String::as_str) == Some("swimlane")
        || cell.style.get("simpulRole").map(String::as_str) == Some("lane")
}

pub(super) fn is_off_page_connector_style(style: &HashMap<String, String>) -> bool {
    style
        .get("shape")
        .is_some_and(|s| s.eq_ignore_ascii_case("offpageconnector"))
        || style
            .keys()
            .any(|k| k.eq_ignore_ascii_case("offpageconnector"))
}

/// True when `value` is a page reference caption such as `"p. 2"`, `"p.1"`, or `"Page 2"`.
pub(super) fn is_off_page_ref_label(value: &str) -> bool {
    let trimmed = value.trim();
    let rest = if let Some(r) = trimmed
        .strip_prefix("p.")
        .or_else(|| trimmed.strip_prefix("P."))
    {
        r.trim()
    } else if let Some(r) = trimmed
        .strip_prefix("page ")
        .or_else(|| trimmed.strip_prefix("Page "))
        .or_else(|| trimmed.strip_prefix("PAGE "))
    {
        r.trim()
    } else {
        return false;
    };
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

pub(super) fn infer_step_kind(cell: &RawCell, in_deg: usize, out_deg: usize) -> StepKind {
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

/// Texts of child `edgeLabel` vertices by parent edge id. draw.io stores an edge label either as
/// the edge value or as such child cells; their (already HTML-stripped) texts are joined.
pub(super) fn edge_child_labels(cells: &[RawCell]) -> HashMap<&str, String> {
    let mut out: HashMap<&str, String> = HashMap::new();
    for cell in cells {
        let text = cell.value.trim();
        if cell.vertex && cell.style.contains_key("edgeLabel") && !text.is_empty() {
            out.entry(cell.parent.as_str())
                .and_modify(|joined| {
                    joined.push(' ');
                    joined.push_str(text);
                })
                .or_insert_with(|| text.to_owned());
        }
    }
    out
}
