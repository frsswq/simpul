//! Low-level Visio `.vsdx` XML parser for `pages.xml`, `masterN.xml` defaults,
//! `page1.xml` shapes/subshapes/properties/connections/geometry, and `<Connects>`.

use std::collections::{BTreeMap, HashMap};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::model::Point;
use crate::workbook::default_sheet_name;

use super::VsdxError;
use super::package::{Parts, attr_raw_bytes, attr_string, part_str, read_master_list};

#[derive(Debug, Default, Clone)]
pub(super) struct MasterDefaults {
    pub name_u: String,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub loc_pin_x: Option<f64>,
    pub loc_pin_y: Option<f64>,
    pub connections: HashMap<usize, (f64, f64)>,
    pub categories: String,
    pub structure_type: String,
}

#[derive(Debug, Default, Clone)]
pub(super) struct RawSubShape {
    pub master_shape: Option<String>,
    pub text: String,
}

#[derive(Debug, Default, Clone)]
pub(super) struct RawShape {
    pub id: usize,
    pub name_u: String,
    pub master_id: Option<String>,
    pub pin_x: Option<f64>,
    pub pin_y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub loc_pin_x: Option<f64>,
    pub loc_pin_y: Option<f64>,
    pub begin_x: Option<f64>,
    pub begin_y: Option<f64>,
    pub end_x: Option<f64>,
    pub end_y: Option<f64>,
    pub relationships: Option<String>,
    pub user: HashMap<String, String>,
    pub props: BTreeMap<String, String>,
    pub connections: HashMap<usize, (f64, f64)>,
    pub geom_points: Vec<Point>,
    pub text: String,
    pub subshapes: Vec<RawSubShape>,
}

#[derive(Debug, Clone)]
pub(super) struct RawConnect {
    pub from_sheet: usize,
    pub from_cell: String,
    pub to_sheet: usize,
}

pub(super) struct ParsedPage {
    pub page_name: String,
    pub page_path: String,
    pub page_height_in: f64,
    pub shapes: Vec<RawShape>,
    pub connects: Vec<RawConnect>,
}

pub(super) struct ParsedWorkbook {
    pub masters: HashMap<String, MasterDefaults>,
    pub pages: Vec<ParsedPage>,
}

pub(super) fn parse_all_pages(parts: &Parts) -> Result<ParsedWorkbook, VsdxError> {
    let page_entries = read_all_page_meta(parts)?;

    let mut masters = HashMap::new();
    for info in read_master_list(parts, false)? {
        let mut defaults = MasterDefaults {
            name_u: info.name_u.clone(),
            ..MasterDefaults::default()
        };
        if let Ok(mxml) = part_str(parts, &info.target)
            && let Ok((mshapes, _)) = parse_page_contents(mxml)
            && let Some(top) = mshapes.into_iter().next()
        {
            defaults.width = top.width;
            defaults.height = top.height;
            defaults.loc_pin_x = top.loc_pin_x;
            defaults.loc_pin_y = top.loc_pin_y;
            defaults.connections = top.connections;
            if let Some(cat) = top.user.get("msvShapeCategories") {
                defaults.categories.clone_from(cat);
            }
            if let Some(st) = top.user.get("msvStructureType") {
                defaults.structure_type.clone_from(st);
            }
        }
        masters.insert(info.id, defaults);
    }

    let mut parsed_pages = Vec::with_capacity(page_entries.len());
    for (page_name, page_height_in, page_rel_id) in page_entries {
        let page_path = resolve_page_path(parts, page_rel_id.as_deref());
        let page_xml = part_str(parts, &page_path)?;
        let (shapes, connects) = parse_page_contents(page_xml)?;
        parsed_pages.push(ParsedPage {
            page_name,
            page_path,
            page_height_in,
            shapes,
            connects,
        });
    }
    Ok(ParsedWorkbook {
        masters,
        pages: parsed_pages,
    })
}

fn read_all_page_meta(parts: &Parts) -> Result<Vec<(String, f64, Option<String>)>, VsdxError> {
    let pages_xml = part_str(parts, "visio/pages/pages.xml")?;
    let mut reader = Reader::from_str(pages_xml);
    let mut entries: Vec<(String, f64, Option<String>)> = Vec::new();
    let mut in_page = false;
    let mut is_background = false;
    let mut page_name = String::new();
    let mut height = 8.5;
    let mut rel_id: Option<String> = None;

    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"Page" => {
                is_background = attr_string(&e, b"Background").as_deref() == Some("1");
                in_page = true;
                page_name = attr_string(&e, b"Name")
                    .or_else(|| attr_string(&e, b"NameU"))
                    .unwrap_or_default();
                height = 8.5;
                rel_id = None;
            }
            Event::End(e) if in_page && e.name().as_ref() == b"Page" => {
                if !is_background {
                    entries.push((std::mem::take(&mut page_name), height, rel_id.take()));
                }
                in_page = false;
            }
            Event::Empty(e) | Event::Start(e)
                if in_page && !is_background && e.name().as_ref() == b"Cell" =>
            {
                if attr_raw_bytes(&e, b"N") == Some(b"PageHeight".as_slice())
                    && let Some(v) = attr_f64(&e, b"V")
                {
                    height = v;
                }
            }
            Event::Empty(e) | Event::Start(e)
                if in_page && !is_background && e.name().as_ref() == b"Rel" && rel_id.is_none() =>
            {
                rel_id = attr_string(&e, b"r:id");
            }
            _ => {}
        }
    }

    if entries.is_empty() {
        entries.push((default_sheet_name(1), 8.5, None));
    }
    Ok(entries)
}

fn resolve_page_path(parts: &Parts, rel_id: Option<&str>) -> String {
    if let (Some(rid), Ok(rels)) = (rel_id, part_str(parts, "visio/pages/_rels/pages.xml.rels")) {
        let mut reader = Reader::from_str(rels);
        while let Ok(ev) = reader.read_event() {
            match ev {
                Event::Eof => break,
                Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"Relationship" => {
                    if attr_string(&e, b"Id").as_deref() == Some(rid)
                        && let Some(target) = attr_string(&e, b"Target")
                    {
                        let cleaned = target.trim_start_matches('/');
                        return if cleaned.starts_with("visio/") {
                            cleaned.to_owned()
                        } else {
                            format!("visio/pages/{cleaned}")
                        };
                    }
                }
                _ => {}
            }
        }
    }
    "visio/pages/page1.xml".to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveSection {
    None,
    User,
    Property,
    Connection,
    Geometry0,
}

fn parse_page_contents(xml: &str) -> Result<(Vec<RawShape>, Vec<RawConnect>), VsdxError> {
    let mut reader = Reader::from_str(xml);
    let mut shapes: Vec<RawShape> = Vec::new();
    let mut connects: Vec<RawConnect> = Vec::new();

    let mut shape_depth = 0usize;
    let mut current: Option<RawShape> = None;
    let mut current_sub: Option<RawSubShape> = None;
    let mut section = ActiveSection::None;
    let mut row_name: Option<String> = None;
    let mut row_ix: Option<usize> = None;
    let mut row_type: Option<String> = None;
    let mut row_x: Option<f64> = None;
    let mut row_y: Option<f64> = None;
    let mut in_text = false;

    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"Shape" => {
                shape_depth += 1;
                if shape_depth == 1 {
                    current = Some(start_raw_shape(&e));
                    section = ActiveSection::None;
                } else if shape_depth == 2 {
                    current_sub = Some(RawSubShape {
                        master_shape: attr_string(&e, b"MasterShape"),
                        text: String::new(),
                    });
                }
            }
            Event::Empty(e) if e.name().as_ref() == b"Shape" => {
                if shape_depth == 0 {
                    shapes.push(start_raw_shape(&e));
                } else if shape_depth == 1
                    && let Some(shape) = current.as_mut()
                {
                    shape.subshapes.push(RawSubShape {
                        master_shape: attr_string(&e, b"MasterShape"),
                        text: String::new(),
                    });
                }
            }
            Event::End(e) if e.name().as_ref() == b"Shape" => {
                if shape_depth == 1 {
                    if let Some(shape) = current.take() {
                        shapes.push(shape);
                    }
                    section = ActiveSection::None;
                } else if shape_depth == 2
                    && let (Some(shape), Some(sub)) = (current.as_mut(), current_sub.take())
                {
                    shape.subshapes.push(sub);
                }
                shape_depth = shape_depth.saturating_sub(1);
            }
            Event::Start(e) if shape_depth == 1 && e.name().as_ref() == b"Section" => {
                section = match attr_raw_bytes(&e, b"N") {
                    Some(b"User") => ActiveSection::User,
                    Some(b"Property") => ActiveSection::Property,
                    Some(b"Connection") => ActiveSection::Connection,
                    Some(b"Geometry") if attr_raw_bytes(&e, b"IX").unwrap_or(b"0") == b"0" => {
                        ActiveSection::Geometry0
                    }
                    _ => ActiveSection::None,
                };
            }
            Event::End(e) if shape_depth == 1 && e.name().as_ref() == b"Section" => {
                section = ActiveSection::None;
            }
            Event::Start(e)
                if shape_depth == 1
                    && section != ActiveSection::None
                    && e.name().as_ref() == b"Row" =>
            {
                row_name = matches!(section, ActiveSection::User | ActiveSection::Property)
                    .then(|| attr_string(&e, b"N"))
                    .flatten();
                row_ix = (section == ActiveSection::Connection)
                    .then(|| attr_usize(&e, b"IX"))
                    .flatten();
                row_type = (section == ActiveSection::Geometry0)
                    .then(|| attr_string(&e, b"T"))
                    .flatten();
                row_x = None;
                row_y = None;
            }
            Event::End(e)
                if shape_depth == 1
                    && section != ActiveSection::None
                    && e.name().as_ref() == b"Row" =>
            {
                if let Some(shape) = current.as_mut() {
                    match section {
                        ActiveSection::Connection => {
                            if let (Some(ix), Some(x), Some(y)) = (row_ix, row_x, row_y) {
                                shape.connections.insert(ix, (x, y));
                            }
                        }
                        ActiveSection::Geometry0 => {
                            if matches!(row_type.as_deref(), Some("MoveTo" | "LineTo"))
                                && let (Some(x), Some(y)) = (row_x, row_y)
                            {
                                shape.geom_points.push(Point::new(x, y));
                            }
                        }
                        _ => {}
                    }
                }
                row_name = None;
                row_ix = None;
                row_type = None;
                row_x = None;
                row_y = None;
            }
            Event::Empty(e) | Event::Start(e)
                if shape_depth == 1 && e.name().as_ref() == b"Cell" =>
            {
                if let Some(shape) = current.as_mut() {
                    let cell_n = attr_raw_bytes(&e, b"N");
                    match section {
                        ActiveSection::None => apply_top_cell(shape, cell_n, &e),
                        ActiveSection::User => {
                            if cell_n == Some(b"Value".as_slice())
                                && let (Some(rn), Some(val)) =
                                    (row_name.as_ref(), attr_string(&e, b"V"))
                            {
                                shape.user.insert(rn.clone(), val);
                            }
                        }
                        ActiveSection::Property => {
                            if cell_n == Some(b"Value".as_slice())
                                && let (Some(rn), Some(val)) =
                                    (row_name.as_ref(), attr_string(&e, b"V"))
                            {
                                shape.props.insert(rn.clone(), val);
                            }
                        }
                        ActiveSection::Connection | ActiveSection::Geometry0 => match cell_n {
                            Some(b"X") => row_x = attr_f64(&e, b"V"),
                            Some(b"Y") => row_y = attr_f64(&e, b"V"),
                            _ => {}
                        },
                    }
                }
            }
            Event::Start(e) if shape_depth > 0 && e.name().as_ref() == b"Text" => {
                in_text = true;
            }
            Event::End(e) if shape_depth > 0 && e.name().as_ref() == b"Text" => {
                in_text = false;
            }
            Event::Text(t) if in_text => {
                if let Ok(decoded) = t.decode() {
                    append_text(
                        shape_depth,
                        current.as_mut(),
                        current_sub.as_mut(),
                        &decoded,
                    );
                }
            }
            Event::GeneralRef(r) if in_text => {
                if let Ok(entity) = r.decode() {
                    let resolved = match entity.as_ref() {
                        "amp" => Some("&"),
                        "lt" => Some("<"),
                        "gt" => Some(">"),
                        "quot" => Some("\""),
                        "apos" => Some("'"),
                        _ => None,
                    };
                    if let Some(ch) = resolved {
                        append_text(shape_depth, current.as_mut(), current_sub.as_mut(), ch);
                    }
                }
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"Connect" => {
                if let (Some(from_sheet), Some(from_cell), Some(to_sheet)) = (
                    attr_usize(&e, b"FromSheet"),
                    attr_string(&e, b"FromCell"),
                    attr_usize(&e, b"ToSheet"),
                ) {
                    connects.push(RawConnect {
                        from_sheet,
                        from_cell,
                        to_sheet,
                    });
                }
            }
            _ => {}
        }
    }

    Ok((shapes, connects))
}

fn start_raw_shape(e: &BytesStart<'_>) -> RawShape {
    RawShape {
        id: attr_usize(e, b"ID").unwrap_or(0),
        name_u: attr_string(e, b"NameU").unwrap_or_default(),
        master_id: attr_string(e, b"Master"),
        ..RawShape::default()
    }
}

fn apply_top_cell(shape: &mut RawShape, name: Option<&[u8]>, e: &BytesStart<'_>) {
    match name {
        Some(b"PinX") => shape.pin_x = attr_f64(e, b"V"),
        Some(b"PinY") => shape.pin_y = attr_f64(e, b"V"),
        Some(b"Width") => shape.width = attr_f64(e, b"V"),
        Some(b"Height") => shape.height = attr_f64(e, b"V"),
        Some(b"LocPinX") => shape.loc_pin_x = attr_f64(e, b"V"),
        Some(b"LocPinY") => shape.loc_pin_y = attr_f64(e, b"V"),
        Some(b"BeginX") => shape.begin_x = attr_f64(e, b"V"),
        Some(b"BeginY") => shape.begin_y = attr_f64(e, b"V"),
        Some(b"EndX") => shape.end_x = attr_f64(e, b"V"),
        Some(b"EndY") => shape.end_y = attr_f64(e, b"V"),
        Some(b"Relationships") => shape.relationships = attr_string(e, b"F"),
        _ => {}
    }
}

fn append_text(
    shape_depth: usize,
    current: Option<&mut RawShape>,
    current_sub: Option<&mut RawSubShape>,
    chunk: &str,
) {
    if shape_depth == 1
        && let Some(shape) = current
    {
        shape.text.push_str(chunk);
    } else if shape_depth == 2
        && let Some(sub) = current_sub
    {
        sub.text.push_str(chunk);
    }
}

fn attr_f64(e: &BytesStart<'_>, name: &[u8]) -> Option<f64> {
    if let Some(raw) = attr_raw_bytes(e, name) {
        return std::str::from_utf8(raw)
            .ok()?
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite());
    }
    attr_string(e, name)?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn attr_usize(e: &BytesStart<'_>, name: &[u8]) -> Option<usize> {
    if let Some(raw) = attr_raw_bytes(e, name) {
        return std::str::from_utf8(raw).ok()?.parse::<usize>().ok();
    }
    attr_string(e, name)?.parse::<usize>().ok()
}
