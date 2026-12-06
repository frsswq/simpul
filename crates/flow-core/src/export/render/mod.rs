//! Raster PNG and vector-first PDF 1.4 exporters powered by `pdf`, `write_svg`, and `resvg`.

mod pdf;
mod svg;

use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::{Arc, OnceLock};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use resvg::{tiny_skia, usvg};
use thiserror::Error;

pub(crate) use self::svg::write_svg_page;
pub use self::svg::{write_svg, write_svg_pages};
use crate::model::Flow;
use crate::pagination::{DEFAULT_MAX_COLS_PER_PAGE, FlowPage, split_flow_pages};
use crate::style::PX_PER_INCH;
use crate::workbook::Workbook;

/// Export scale for PNG images (`2.0x` = 192 DPI).
const PNG_SCALE: f32 = 2.0;
/// Fallback raster export scale for PDF pages with non-WinAnsi Unicode (`3.0x` = 288 DPI).
const PDF_SCALE: f32 = 3.0;
/// Standard PDF user-space points per inch.
const PDF_POINTS_PER_INCH: f64 = 72.0;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("failed to parse generated SVG: {0}")]
    SvgParse(String),
    #[error("invalid rendered surface size ({width}x{height})")]
    InvalidSize { width: u32, height: u32 },
    #[error("failed to encode PNG: {0}")]
    PngEncode(String),
    #[error("failed to compress PDF stream: {0}")]
    PdfCompress(String),
}

fn shared_fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    Arc::clone(DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    }))
}

fn rasterize_svg(svg_xml: &str, scale: f32) -> Result<(tiny_skia::Pixmap, f64, f64), RenderError> {
    let opt = usvg::Options {
        fontdb: shared_fontdb(),
        ..usvg::Options::default()
    };
    let tree =
        usvg::Tree::from_str(svg_xml, &opt).map_err(|e| RenderError::SvgParse(e.to_string()))?;

    let logical_w = f64::from(tree.size().width());
    let logical_h = f64::from(tree.size().height());
    let width = (tree.size().width() * scale).ceil().max(1.0) as u32;
    let height = (tree.size().height() * scale).ceil().max(1.0) as u32;

    let mut pixmap =
        tiny_skia::Pixmap::new(width, height).ok_or(RenderError::InvalidSize { width, height })?;
    pixmap.fill(tiny_skia::Color::WHITE);

    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok((pixmap, logical_w, logical_h))
}

/// Export `flow` as a crisp high-DPI PNG image (`2x` scale / 192 DPI).
pub fn write_png(flow: &Flow) -> Result<Vec<u8>, RenderError> {
    let svg_xml = write_svg(flow);
    let (pixmap, _, _) = rasterize_svg(&svg_xml, PNG_SCALE)?;
    pixmap
        .encode_png()
        .map_err(|e| RenderError::PngEncode(e.to_string()))
}

/// Export `flow` as a vector-first PDF 1.4 document, automatically splitting wide flowcharts
/// when page breaks are enabled with paired Off-Page Connectors (`A`, `p. 2` <-> `p. 1`).
pub fn write_pdf(flow: &Flow) -> Result<Vec<u8>, RenderError> {
    write_pdf_paginated(flow, DEFAULT_MAX_COLS_PER_PAGE)
}

enum EncodedPdfPage {
    Vector {
        width_pt: f64,
        height_pt: f64,
        compressed_stream: Vec<u8>,
        logo_image: Option<pdf::PdfImageXObject>,
    },
    Raster {
        px_w: u32,
        px_h: u32,
        width_pt: f64,
        height_pt: f64,
        compressed_rgb: Vec<u8>,
    },
}

fn flate_compress(data: &[u8]) -> Result<Vec<u8>, RenderError> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .map_err(|e| RenderError::PdfCompress(e.to_string()))?;
    encoder
        .finish()
        .map_err(|e| RenderError::PdfCompress(e.to_string()))
}

/// Export `flow` as a single- or multi-page PDF 1.4 document using `max_cols_per_page`.
///
/// Emits crisp vector geometry and selectable text whenever all page strings fit in PDF
/// `WinAnsiEncoding`, falling back automatically to 288 DPI rasterized pages for scripts
/// outside `WinAnsiEncoding`.
pub fn write_pdf_paginated(flow: &Flow, max_cols_per_page: u16) -> Result<Vec<u8>, RenderError> {
    let pages = split_flow_pages(flow, max_cols_per_page);
    write_pdf_from_pages(&pages)
}

/// Export every sheet of a multi-sheet [`Workbook`] sequentially into one PDF 1.4 document.
pub fn write_workbook_pdf(workbook: &Workbook) -> Result<Vec<u8>, RenderError> {
    let mut all_pages: Vec<FlowPage> = Vec::new();
    for sheet in &workbook.sheets {
        all_pages.extend(split_flow_pages(&sheet.flow, DEFAULT_MAX_COLS_PER_PAGE));
    }
    write_pdf_from_pages(&all_pages)
}

fn write_pdf_from_pages(pages: &[FlowPage]) -> Result<Vec<u8>, RenderError> {
    let mut encoded_pages: Vec<EncodedPdfPage> = Vec::with_capacity(pages.len());

    for page in pages {
        if let Some(vec_page) = pdf::try_render_vector_page(page)? {
            let compressed_stream = flate_compress(&vec_page.content_stream)?;
            encoded_pages.push(EncodedPdfPage::Vector {
                width_pt: vec_page.width_pt,
                height_pt: vec_page.height_pt,
                compressed_stream,
                logo_image: vec_page.logo_image,
            });
            continue;
        }

        let svg_xml = write_svg_page(page);
        let (pixmap, logical_w, logical_h) = rasterize_svg(&svg_xml, PDF_SCALE)?;
        let px_w = pixmap.width();
        let px_h = pixmap.height();

        let mut rgb = Vec::with_capacity((px_w as usize) * (px_h as usize) * 3);
        for chunk in pixmap.data().as_chunks::<4>().0 {
            rgb.push(chunk[0]);
            rgb.push(chunk[1]);
            rgb.push(chunk[2]);
        }

        let compressed_rgb = flate_compress(&rgb)?;
        let width_pt = logical_w * PDF_POINTS_PER_INCH / PX_PER_INCH;
        let height_pt = logical_h * PDF_POINTS_PER_INCH / PX_PER_INCH;
        encoded_pages.push(EncodedPdfPage::Raster {
            px_w,
            px_h,
            width_pt,
            height_pt,
            compressed_rgb,
        });
    }

    let mut pdf_bytes = Vec::with_capacity(encoded_pages.len() * 8192 + 1024);
    pdf_bytes.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    // Pre-assign object IDs:
    // 1: Catalog
    // 2: Pages
    // 3..=6: Standard 14 Type 1 fonts (F1=Helvetica, F2=Helvetica-Bold, F3=Times-Roman, F4=Times-Bold)
    let mut next_id: usize = 7;
    let mut page_ids: Vec<usize> = Vec::with_capacity(encoded_pages.len());
    let mut page_obj_layout: Vec<(usize, usize, Option<usize>)> =
        Vec::with_capacity(encoded_pages.len());

    for encoded in &encoded_pages {
        let page_id = next_id;
        let content_id = next_id + 1;
        let img_id = match encoded {
            EncodedPdfPage::Vector {
                logo_image: None, ..
            } => {
                next_id += 2;
                None
            }
            EncodedPdfPage::Vector {
                logo_image: Some(_),
                ..
            }
            | EncodedPdfPage::Raster { .. } => {
                let id = next_id + 2;
                next_id += 3;
                Some(id)
            }
        };
        page_ids.push(page_id);
        page_obj_layout.push((page_id, content_id, img_id));
    }

    let mut offsets: Vec<usize> = Vec::with_capacity(next_id - 1);

    // 1: Catalog
    offsets.push(pdf_bytes.len());
    pdf_bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    // 2: Pages root
    let kids: String = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    offsets.push(pdf_bytes.len());
    let pages_obj = format!(
        "2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {} >>\nendobj\n",
        page_ids.len()
    );
    pdf_bytes.extend_from_slice(pages_obj.as_bytes());

    // 3..=6: Type 1 fonts with WinAnsiEncoding
    for (obj_id, base_font) in [
        (3, "Helvetica"),
        (4, "Helvetica-Bold"),
        (5, "Times-Roman"),
        (6, "Times-Bold"),
    ] {
        offsets.push(pdf_bytes.len());
        let font_obj = format!(
            "{obj_id} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /{base_font} /Encoding /WinAnsiEncoding >>\nendobj\n"
        );
        pdf_bytes.extend_from_slice(font_obj.as_bytes());
    }

    // Per-page objects
    for (encoded, &(page_id, content_id, img_id)) in encoded_pages.iter().zip(&page_obj_layout) {
        match encoded {
            EncodedPdfPage::Vector {
                width_pt,
                height_pt,
                compressed_stream,
                logo_image,
            } => {
                let xobj_entry = img_id
                    .map_or_else(String::new, |id| format!(" /XObject << /Logo0 {id} 0 R >>"));
                offsets.push(pdf_bytes.len());
                let page_obj = format!(
                    "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width_pt:.2} {height_pt:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R >>{xobj_entry} >> /Contents {content_id} 0 R >>\nendobj\n"
                );
                pdf_bytes.extend_from_slice(page_obj.as_bytes());

                offsets.push(pdf_bytes.len());
                let content_header = format!(
                    "{content_id} 0 obj\n<< /Filter /FlateDecode /Length {} >>\nstream\n",
                    compressed_stream.len()
                );
                pdf_bytes.extend_from_slice(content_header.as_bytes());
                pdf_bytes.extend_from_slice(compressed_stream);
                pdf_bytes.extend_from_slice(b"\nendstream\nendobj\n");

                if let (Some(id), Some(logo)) = (img_id, logo_image) {
                    offsets.push(pdf_bytes.len());
                    let img_header = format!(
                        "{id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                        logo.width,
                        logo.height,
                        logo.flate_rgb.len()
                    );
                    pdf_bytes.extend_from_slice(img_header.as_bytes());
                    pdf_bytes.extend_from_slice(&logo.flate_rgb);
                    pdf_bytes.extend_from_slice(b"\nendstream\nendobj\n");
                }
            }
            EncodedPdfPage::Raster {
                px_w,
                px_h,
                width_pt,
                height_pt,
                compressed_rgb,
            } => {
                let Some(id) = img_id else {
                    continue;
                };
                let content_stream =
                    format!("q {width_pt:.2} 0 0 {height_pt:.2} 0 0 cm /Im0 Do Q\n");
                offsets.push(pdf_bytes.len());
                let page_obj = format!(
                    "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width_pt:.2} {height_pt:.2}] /Resources << /XObject << /Im0 {id} 0 R >> >> /Contents {content_id} 0 R >>\nendobj\n"
                );
                pdf_bytes.extend_from_slice(page_obj.as_bytes());

                offsets.push(pdf_bytes.len());
                let content_obj = format!(
                    "{content_id} 0 obj\n<< /Length {} >>\nstream\n{content_stream}endstream\nendobj\n",
                    content_stream.len()
                );
                pdf_bytes.extend_from_slice(content_obj.as_bytes());

                offsets.push(pdf_bytes.len());
                let img_header = format!(
                    "{id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {px_w} /Height {px_h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                    compressed_rgb.len()
                );
                pdf_bytes.extend_from_slice(img_header.as_bytes());
                pdf_bytes.extend_from_slice(compressed_rgb);
                pdf_bytes.extend_from_slice(b"\nendstream\nendobj\n");
            }
        }
    }

    // Cross-reference table
    let xref_offset = pdf_bytes.len();
    let mut trailer = String::new();
    let _ = writeln!(trailer, "xref\n0 {}", offsets.len() + 1);
    trailer.push_str("0000000000 65535 f \n");
    for offset in &offsets {
        let _ = writeln!(trailer, "{offset:010} 00000 n ");
    }
    let _ = writeln!(
        trailer,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF",
        offsets.len() + 1
    );
    pdf_bytes.extend_from_slice(trailer.as_bytes());

    Ok(pdf_bytes)
}
