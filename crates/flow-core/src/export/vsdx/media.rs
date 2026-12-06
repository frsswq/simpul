//! Native Microsoft Visio `.vsdx` PNG media packaging and `<ForeignData>` logo shape emitter/reader.

use std::io::Cursor;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use quick_xml::events::{BytesDecl, BytesStart, Event};
use quick_xml::{Reader, Writer};

use super::VsdxError;
use super::package::{Parts, XmlWriter, attr_string, part_text, write_cell_num};
use super::resolve::ResolvedShape;
use crate::logo::{decode_logo_png_base64, png_dimensions};
use crate::model::{FlowLogo, Rect};
use crate::style::PX_PER_INCH;

pub(super) const LOGO_MEDIA_PATH: &str = "visio/media/image1.png";
pub(super) const LOGO_REL_ID: &str = "rIdLogo";
const IMAGE_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

/// Embed `png_base64` as `visio/media/image{page_num}.png`, register the `png` MIME type in
/// `[Content_Types].xml`, and wire `rIdLogo` in `visio/pages/_rels/page{page_num}.xml.rels`.
pub(super) fn embed_logo_png_for_page(
    parts: &mut Parts,
    page_num: usize,
    png_base64: &str,
) -> Result<bool, VsdxError> {
    let Some((png_bytes, _, _)) = decode_logo_png_base64(png_base64) else {
        return Ok(false);
    };
    let media_path = format!("visio/media/image{page_num}.png");
    let rels_path = format!("visio/pages/_rels/page{page_num}.xml.rels");
    let rel_target = format!("../media/image{page_num}.png");
    parts.insert(media_path, png_bytes);

    let ct_xml = part_text(parts, "[Content_Types].xml")?;
    let updated_ct = ensure_png_content_type(&ct_xml)?;
    parts.insert("[Content_Types].xml".to_owned(), updated_ct);

    let rels_xml = build_page_rels_xml(&rel_target)?;
    parts.insert(rels_path, rels_xml);
    Ok(true)
}

/// Emit a native Visio `Type="Foreign"` PNG bitmap shape linked via `<Rel r:id="rIdLogo"/>`.
pub(super) fn write_foreign_logo_shape(
    w: &mut XmlWriter,
    id: usize,
    rect: Rect,
    pin_x: f64,
    pin_y: f64,
) -> Result<(), VsdxError> {
    let width = rect.width / PX_PER_INCH;
    let height = rect.height / PX_PER_INCH;
    let id_s = id.to_string();

    w.create_element("Shape")
        .with_attributes([
            ("ID", id_s.as_str()),
            ("NameU", "Logo"),
            ("Name", "Logo"),
            ("Type", "Foreign"),
            ("LineStyle", "0"),
            ("FillStyle", "0"),
            ("TextStyle", "0"),
        ])
        .write_inner_content(|w| {
            write_cell_num(w, "PinX", pin_x, None)?;
            write_cell_num(w, "PinY", pin_y, None)?;
            write_cell_num(w, "Width", width, None)?;
            write_cell_num(w, "Height", height, None)?;
            write_cell_num(w, "LocPinX", width / 2.0, Some("Width*0.5"))?;
            write_cell_num(w, "LocPinY", height / 2.0, Some("Height*0.5"))?;
            write_cell_num(w, "ImgOffsetX", 0.0, Some("ImgWidth*0"))?;
            write_cell_num(w, "ImgOffsetY", 0.0, Some("ImgHeight*0"))?;
            write_cell_num(w, "ImgWidth", width, Some("Width*1"))?;
            write_cell_num(w, "ImgHeight", height, Some("Height*1"))?;
            write_cell_num(w, "LinePattern", 0.0, None)?;
            write_cell_num(w, "FillPattern", 0.0, None)?;
            w.create_element("Section")
                .with_attribute(("N", "Property"))
                .write_inner_content(|w| {
                    w.create_element("Row")
                        .with_attribute(("N", "SimpulRole"))
                        .write_inner_content(|w| {
                            w.create_element("Cell")
                                .with_attributes([
                                    ("N", "Value"),
                                    ("V", "logo-image"),
                                    ("U", "STR"),
                                ])
                                .write_empty()?;
                            Ok(())
                        })?;
                    Ok(())
                })?;
            w.create_element("ForeignData")
                .with_attributes([("ForeignType", "Bitmap"), ("CompressionType", "PNG")])
                .write_inner_content(|w| {
                    w.create_element("Rel")
                        .with_attribute(("r:id", LOGO_REL_ID))
                        .write_empty()?;
                    Ok(())
                })?;
            Ok(())
        })?;
    Ok(())
}

/// Reconstruct `Flow::logo` when reading a specific `.vsdx` page (`page_path`) back into `Flow`.
pub(super) fn extract_logo_from_vsdx(
    resolved: &[ResolvedShape<'_>],
    parts: &Parts,
    page_path: &str,
) -> Option<FlowLogo> {
    let has_logo_image = resolved
        .iter()
        .any(|s| s.raw.props.get("SimpulRole").map(String::as_str) == Some("logo-image"));

    if has_logo_image {
        let media_path =
            resolve_page_logo_media(parts, page_path).unwrap_or_else(|| LOGO_MEDIA_PATH.to_owned());
        if let Some(png_bytes) = parts.get(&media_path)
            && let Some((width, height)) = png_dimensions(png_bytes)
        {
            return Some(FlowLogo::Png {
                width,
                height,
                data_base64: Arc::from(STANDARD.encode(png_bytes)),
            });
        }
    }
    None
}

fn resolve_page_logo_media(parts: &Parts, page_path: &str) -> Option<String> {
    let file_name = page_path.rsplit('/').next()?;
    let rels_path = format!("visio/pages/_rels/{file_name}.rels");
    let rels_xml = part_text(parts, &rels_path).ok()?;
    let mut reader = Reader::from_str(&rels_xml);
    loop {
        match reader.read_event().ok()? {
            Event::Eof => break,
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"Relationship" => {
                if attr_string(&e, b"Id").as_deref() == Some(LOGO_REL_ID)
                    && let Some(target) = attr_string(&e, b"Target")
                {
                    let trimmed = target.trim_start_matches("../").trim_start_matches('/');
                    return Some(if trimmed.starts_with("visio/") {
                        trimmed.to_owned()
                    } else {
                        format!("visio/{trimmed}")
                    });
                }
            }
            _ => {}
        }
    }
    None
}

fn ensure_png_content_type(xml: &str) -> Result<Vec<u8>, VsdxError> {
    let mut check_reader = Reader::from_str(xml);
    let mut has_png = false;
    loop {
        match check_reader.read_event()? {
            Event::Eof => break,
            Event::Empty(e) | Event::Start(e)
                if e.name().as_ref() == b"Default"
                    && attr_string(&e, b"Extension")
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("png")) =>
            {
                has_png = true;
                break;
            }
            _ => {}
        }
    }
    if has_png {
        return Ok(xml.as_bytes().to_vec());
    }

    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    loop {
        match reader.read_event()? {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"Types" => {
                writer.write_event(Event::Start(e))?;
                let mut png_default = BytesStart::new("Default");
                png_default.push_attribute(("Extension", "png"));
                png_default.push_attribute(("ContentType", "image/png"));
                writer.write_event(Event::Empty(png_default))?;
            }
            other => writer.write_event(other)?,
        }
    }
    Ok(writer.into_inner().into_inner())
}

fn build_page_rels_xml(target: &str) -> Result<Vec<u8>, VsdxError> {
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
            w.create_element("Relationship")
                .with_attributes([
                    ("Id", LOGO_REL_ID),
                    ("Type", IMAGE_REL_TYPE),
                    ("Target", target),
                ])
                .write_empty()?;
            Ok(())
        })?;
    Ok(writer.into_inner().into_inner())
}
