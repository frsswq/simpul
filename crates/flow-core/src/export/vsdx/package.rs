//! OPC `.vsdx` zip container, master discovery, `pages.xml` patching, and metadata cleanup.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read as _, Write as _};
use std::sync::OnceLock;

use quick_xml::events::{BytesDecl, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer, XmlVersion};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::VsdxError;

pub type XmlWriter = Writer<Cursor<Vec<u8>>>;

pub type Parts = BTreeMap<String, Vec<u8>>;

/// Pre-unpacked embedded starter `.vsdx` archive and parsed Visio masters, cached once per process.
pub struct CachedStarter {
    pub parts: Parts,
    pub masters: HashMap<String, MasterInfo>,
}

static DEFAULT_STARTER_CACHE: OnceLock<CachedStarter> = OnceLock::new();

pub fn cached_default_starter(starter_bytes: &[u8]) -> Result<&'static CachedStarter, VsdxError> {
    if let Some(cached) = DEFAULT_STARTER_CACHE.get() {
        return Ok(cached);
    }
    let parts = unzip_parts(starter_bytes)?;
    let masters = read_masters(&parts)?;
    let _ = DEFAULT_STARTER_CACHE.set(CachedStarter { parts, masters });
    DEFAULT_STARTER_CACHE
        .get()
        .ok_or_else(|| VsdxError::MissingPart("starter cache".to_owned()))
}

#[derive(Debug, Clone)]
pub struct MasterInfo {
    pub id: String,
    pub name_u: String,
    pub target: String,
    pub geometry_rows: usize,
}

/// Maximum number of entries accepted when opening a `.vsdx` archive.
pub(crate) const MAX_ZIP_ENTRIES: usize = 512;
/// Maximum uncompressed size of any single `.vsdx` archive entry (32 MiB).
pub(crate) const MAX_ZIP_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum total uncompressed size across all `.vsdx` archive entries (64 MiB).
pub(crate) const MAX_ZIP_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// Cap initial per-entry allocation so forged ZIP headers cannot trigger OOM.
const MAX_INITIAL_ENTRY_ALLOC: u64 = 64 * 1024;

pub fn unzip_parts(bytes: &[u8]) -> Result<Parts, VsdxError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(VsdxError::ArchiveLimitExceeded(format!(
            "archive contains {} entries (limit {MAX_ZIP_ENTRIES})",
            archive.len()
        )));
    }
    let mut parts = Parts::new();
    let mut total_bytes: u64 = 0;
    for idx in 0..archive.len() {
        let entry = archive.by_index(idx)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_owned();
        let remaining = MAX_ZIP_TOTAL_BYTES.saturating_sub(total_bytes);
        let limit = MAX_ZIP_ENTRY_BYTES.min(remaining);
        let initial_cap = entry.size().min(limit).min(MAX_INITIAL_ENTRY_ALLOC) as usize;
        let mut buf = Vec::with_capacity(initial_cap);
        entry.take(limit.saturating_add(1)).read_to_end(&mut buf)?;
        if (buf.len() as u64) > limit {
            return Err(VsdxError::ArchiveLimitExceeded(format!(
                "entry \"{name}\" exceeds uncompressed size limit"
            )));
        }
        total_bytes = total_bytes.saturating_add(buf.len() as u64);
        parts.insert(name, buf);
    }
    Ok(parts)
}

pub fn zip_parts(parts: &Parts) -> Result<Vec<u8>, VsdxError> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(1));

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

pub fn part_text(parts: &Parts, name: &str) -> Result<String, VsdxError> {
    let bytes = parts
        .get(name)
        .ok_or_else(|| VsdxError::MissingPart(name.to_owned()))?;
    String::from_utf8(bytes.clone()).map_err(|_| VsdxError::Utf8(name.to_owned()))
}

/// Structurally read Visio masters from `masters.xml`, `masters.xml.rels`, and `masterN.xml`.
pub fn read_masters(parts: &Parts) -> Result<HashMap<String, MasterInfo>, VsdxError> {
    let list = read_master_list(parts)?;
    Ok(list
        .into_iter()
        .map(|info| (info.name_u.clone(), info))
        .collect())
}

/// Read all masters present in a `.vsdx` archive (returns empty vec if archive has no masters).
pub fn read_master_list(parts: &Parts) -> Result<Vec<MasterInfo>, VsdxError> {
    let Ok(index) = part_text(parts, "visio/masters/masters.xml") else {
        return Ok(Vec::new());
    };
    let Ok(rels) = part_text(parts, "visio/masters/_rels/masters.xml.rels") else {
        return Ok(Vec::new());
    };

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

    let mut masters = Vec::new();
    let mut reader = Reader::from_str(&index);
    let mut current_master: Option<(String, String)> = None;
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"Master" => {
                let id = attr_string(&e, b"ID").unwrap_or_default();
                let name_u = attr_string(&e, b"NameU")
                    .or_else(|| attr_string(&e, b"Name"))
                    .unwrap_or_default();
                current_master = Some((id, name_u));
            }
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"Rel" => {
                if let (Some((id, name_u)), Some(rel_id)) =
                    (current_master.as_ref(), attr_string(&e, b"r:id"))
                    && let Some(target) = targets.get(&rel_id)
                {
                    let master_path = format!("visio/masters/{target}");
                    let geometry_rows = part_text(parts, &master_path)
                        .and_then(|content| count_first_geometry_rows(&content))
                        .unwrap_or(0);
                    masters.push(MasterInfo {
                        id: id.clone(),
                        name_u: name_u.clone(),
                        target: master_path,
                        geometry_rows,
                    });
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
            Event::End(e) if in_geom0 && e.name().as_ref() == b"Section" => break,
            _ => {}
        }
    }
    Ok(count)
}

/// Descriptor for one exported Visio page entry in `visio/pages/pages.xml`.
pub struct PageMeta<'a> {
    pub name: &'a str,
    pub width_in: f64,
    pub height_in: f64,
}

/// Structurally build `visio/pages/pages.xml` for 1..N sheets by cloning the starter's first
/// `<Page>` template with each sheet's ID, name, dimensions, and `rId{n}` relationship.
pub fn build_multi_pages_xml(
    starter_xml: &str,
    pages: &[PageMeta<'_>],
) -> Result<Vec<u8>, VsdxError> {
    let mut page_template_events: Vec<Event<'static>> = Vec::new();
    let mut prefix_events: Vec<Event<'static>> = Vec::new();
    let mut suffix_events: Vec<Event<'static>> = Vec::new();
    let mut reader = Reader::from_str(starter_xml);
    let mut state = 0u8; // 0 = before first Page, 1 = inside first Page, 2 = after first Page
    let mut depth = 0usize;

    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if state == 0 && e.name().as_ref() == b"Page" => {
                state = 1;
                depth = 1;
                page_template_events.push(Event::Start(e.into_owned()));
            }
            ev if state == 1 => {
                match &ev {
                    Event::Start(_) => depth += 1,
                    Event::End(_) => depth = depth.saturating_sub(1),
                    _ => {}
                }
                page_template_events.push(ev.into_owned());
                if depth == 0 {
                    state = 2;
                }
            }
            ev if state == 0 => prefix_events.push(ev.into_owned()),
            ev => suffix_events.push(ev.into_owned()),
        }
    }

    let has_jump_code = xml_has_cell(starter_xml, "LineJumpCode")?;
    let has_print_fit = xml_has_cell(starter_xml, "PrintFitOnPages")?;
    let jump_cells = [
        ("LineJumpCode", "4"),
        ("LineJumpStyle", "1"),
        ("PageLineJumpDirX", "1"),
        ("PageLineJumpDirY", "2"),
    ];
    let print_fit_cells = [
        ("PrintFitOnPages", "1"),
        ("PrintPagesAcross", "1"),
        ("PrintPagesDown", "1"),
    ];

    let mut writer = Writer::new(Cursor::new(Vec::new()));
    for ev in prefix_events {
        writer.write_event(ev)?;
    }

    for (idx, meta) in pages.iter().enumerate() {
        let id_s = idx.to_string();
        let rel_id = format!("rId{}", idx + 1);
        let pw_s = num(meta.width_in);
        let ph_s = num(meta.height_in);
        let cx_s = num(meta.width_in / 2.0);
        let cy_s = num(meta.height_in / 2.0);

        for ev in &page_template_events {
            match ev {
                Event::Start(e) if e.name().as_ref() == b"Page" => {
                    let mut rebuilt = BytesStart::new("Page");
                    for attr in e.attributes().flatten() {
                        let key = attr.key.as_ref();
                        if key == b"ID" {
                            rebuilt.push_attribute(("ID", id_s.as_str()));
                        } else if key == b"NameU" || key == b"Name" {
                            let k = std::str::from_utf8(key).unwrap_or("Name");
                            rebuilt.push_attribute((k, meta.name));
                        } else if key == b"ViewCenterX" {
                            rebuilt.push_attribute(("ViewCenterX", cx_s.as_str()));
                        } else if key == b"ViewCenterY" {
                            rebuilt.push_attribute(("ViewCenterY", cy_s.as_str()));
                        } else {
                            rebuilt.push_attribute(attr);
                        }
                    }
                    writer.write_event(Event::Start(rebuilt))?;
                }
                Event::Empty(e) if e.name().as_ref() == b"Rel" => {
                    let mut rebuilt = BytesStart::new("Rel");
                    rebuilt.push_attribute(("r:id", rel_id.as_str()));
                    writer.write_event(Event::Empty(rebuilt))?;
                }
                Event::Empty(e) if e.name().as_ref() == b"Cell" => {
                    let cell_name = attr_string(e, b"N");
                    if cell_name.as_deref() == Some("RouteStyle") && !has_jump_code {
                        for (name, val) in jump_cells {
                            write_cell_str(&mut writer, name, val, None)?;
                        }
                    }
                    if cell_name.as_deref() == Some("PrintPageOrientation") && !has_print_fit {
                        for (name, val) in print_fit_cells {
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
                        writer.write_event(Event::Empty(e.clone()))?;
                    }
                }
                other => writer.write_event(other.clone())?,
            }
        }
    }

    for ev in suffix_events {
        writer.write_event(ev)?;
    }
    Ok(writer.into_inner().into_inner())
}

/// Build `visio/pages/_rels/pages.xml.rels` referencing `page1.xml`..`page{count}.xml`.
pub fn build_pages_rels_xml(page_count: usize) -> Result<Vec<u8>, VsdxError> {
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
            for idx in 1..=page_count {
                let id = format!("rId{idx}");
                let target = format!("page{idx}.xml");
                w.create_element("Relationship")
                    .with_attributes([
                        ("Id", id.as_str()),
                        (
                            "Type",
                            "http://schemas.microsoft.com/visio/2010/relationships/page",
                        ),
                        ("Target", target.as_str()),
                    ])
                    .write_empty()?;
            }
            Ok(())
        })?;
    Ok(writer.into_inner().into_inner())
}

/// Ensure `[Content_Types].xml` declares every `/visio/pages/page{n}.xml` part for `1..=page_count`.
pub fn ensure_page_content_types(xml: &str, page_count: usize) -> Result<Vec<u8>, VsdxError> {
    if page_count <= 1 {
        return Ok(xml.as_bytes().to_vec());
    }
    let mut existing = std::collections::HashSet::new();
    let mut check = Reader::from_str(xml);
    loop {
        match check.read_event()? {
            Event::Eof => break,
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"Override" => {
                if let Some(p) = attr_string(&e, b"PartName") {
                    existing.insert(p);
                }
            }
            _ => {}
        }
    }
    let missing: Vec<String> = (1..=page_count)
        .map(|n| format!("/visio/pages/page{n}.xml"))
        .filter(|p| !existing.contains(p))
        .collect();
    if missing.is_empty() {
        return Ok(xml.as_bytes().to_vec());
    }
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::End(e) if e.name().as_ref() == b"Types" => {
                for part_name in &missing {
                    let mut ov = BytesStart::new("Override");
                    ov.push_attribute(("PartName", part_name.as_str()));
                    ov.push_attribute(("ContentType", "application/vnd.ms-visio.page+xml"));
                    writer.write_event(Event::Empty(ov))?;
                }
                writer.write_event(Event::End(e))?;
            }
            other => writer.write_event(other)?,
        }
    }
    Ok(writer.into_inner().into_inner())
}

/// Structurally update `visio/windows.xml`: hide print page breaks, enable subtle page grid,
/// and center the drawing view on `(page_width / 2, page_height / 2)`.
pub fn update_windows_xml(
    xml: &str,
    page_width: f64,
    page_height: f64,
) -> Result<Vec<u8>, VsdxError> {
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    let cx_s = num(page_width / 2.0);
    let cy_s = num(page_height / 2.0);
    let mut replace_text: Option<&'static str> = None;

    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"Window" => {
                let mut rebuilt = BytesStart::new("Window");
                for attr in e.attributes().flatten() {
                    match attr.key.as_ref() {
                        b"ViewCenterX" => rebuilt.push_attribute(("ViewCenterX", cx_s.as_str())),
                        b"ViewCenterY" => rebuilt.push_attribute(("ViewCenterY", cy_s.as_str())),
                        _ => rebuilt.push_attribute(attr),
                    }
                }
                writer.write_event(Event::Start(rebuilt))?;
            }
            Event::Start(e) if e.name().as_ref() == b"ShowPageBreaks" => {
                replace_text = Some("0");
                writer.write_event(Event::Start(e))?;
            }
            Event::Text(t) => {
                if let Some(val) = replace_text.take() {
                    writer.write_event(Event::Text(BytesText::new(val)))?;
                } else {
                    writer.write_event(Event::Text(t))?;
                }
            }
            Event::End(e) => {
                replace_text = None;
                writer.write_event(Event::End(e))?;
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

/// Remove starter author/thumbnail/custom metadata and emit clean OPC package XML.
pub fn clean_package(mut parts: Parts, title: &str) -> Result<Parts, VsdxError> {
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

/// Extract legacy Simpul base64 payload from `<SolutionXML Name="simpul"><SimpulFlow>...</SimpulFlow></SolutionXML>`.
pub fn extract_solution_xml(document_xml: &str) -> Result<Option<String>, VsdxError> {
    let mut reader = Reader::from_str(document_xml);
    let mut in_solution = false;
    let mut in_flow = false;
    let mut payload = String::new();
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e)
                if e.name().as_ref() == b"SolutionXML"
                    && attr_string(&e, b"Name").as_deref() == Some("simpul") =>
            {
                in_solution = true;
            }
            Event::End(e) if in_solution && e.name().as_ref() == b"SolutionXML" => {
                return Ok((!payload.is_empty()).then_some(payload));
            }
            Event::Start(e) if in_solution && e.name().as_ref() == b"SimpulFlow" => {
                in_flow = true;
            }
            Event::End(e) if in_flow && e.name().as_ref() == b"SimpulFlow" => {
                in_flow = false;
            }
            Event::Text(t) if in_flow => {
                if let Ok(text) = t.decode() {
                    payload.push_str(&text);
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

fn strip_custom_content_type(xml: &str) -> Result<Vec<u8>, VsdxError> {
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Empty(e) if e.name().as_ref() == b"Override" => {
                let part = attr_string(&e, b"PartName");
                if matches!(
                    part.as_deref(),
                    Some("/docProps/custom.xml" | "/docProps/thumbnail.emf")
                ) {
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

pub fn attr_string(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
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

pub fn write_cell_num(
    w: &mut XmlWriter,
    name: &str,
    value: f64,
    formula: Option<&str>,
) -> std::io::Result<()> {
    let val_s = num(value);
    write_cell_str(w, name, &val_s, formula)
}

pub fn write_cell_str(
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

pub fn num(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let rounded = (value * 1e6).round() / 1e6;
    let normalized = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{normalized}")
}
