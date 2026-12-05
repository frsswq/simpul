//! Raster PNG and PDF 1.4 exporters powered by `write_svg` and `resvg`.

mod svg;

use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::{Arc, OnceLock};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use resvg::{tiny_skia, usvg};
use thiserror::Error;

pub use self::svg::write_svg;
use crate::model::Flow;
use crate::style::PX_PER_INCH;

/// Export scale for PNG images (`2.0x` = 192 DPI).
const PNG_SCALE: f32 = 2.0;
/// Export scale for PDF pages (`3.0x` = 288 DPI).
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

fn rasterize(flow: &Flow, scale: f32) -> Result<(tiny_skia::Pixmap, f64, f64), RenderError> {
    let svg_xml = write_svg(flow);
    let opt = usvg::Options {
        fontdb: shared_fontdb(),
        ..usvg::Options::default()
    };
    let tree =
        usvg::Tree::from_str(&svg_xml, &opt).map_err(|e| RenderError::SvgParse(e.to_string()))?;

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
    let (pixmap, _, _) = rasterize(flow, PNG_SCALE)?;
    pixmap
        .encode_png()
        .map_err(|e| RenderError::PngEncode(e.to_string()))
}

/// Export `flow` as a single-page PDF 1.4 document sized to match the Visio page dimensions.
pub fn write_pdf(flow: &Flow) -> Result<Vec<u8>, RenderError> {
    let (pixmap, logical_w, logical_h) = rasterize(flow, PDF_SCALE)?;
    let px_w = pixmap.width();
    let px_h = pixmap.height();

    // Pixmap was filled with opaque white before rendering, so RGBA bytes are already opaque sRGB.
    let mut rgb = Vec::with_capacity((px_w as usize) * (px_h as usize) * 3);
    for chunk in pixmap.data().as_chunks::<4>().0 {
        rgb.push(chunk[0]);
        rgb.push(chunk[1]);
        rgb.push(chunk[2]);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&rgb)
        .map_err(|e| RenderError::PdfCompress(e.to_string()))?;
    let compressed = encoder
        .finish()
        .map_err(|e| RenderError::PdfCompress(e.to_string()))?;

    let page_w_pt = logical_w * PDF_POINTS_PER_INCH / PX_PER_INCH;
    let page_h_pt = logical_h * PDF_POINTS_PER_INCH / PX_PER_INCH;
    let content_stream = format!("q {page_w_pt:.2} 0 0 {page_h_pt:.2} 0 0 cm /Im0 Do Q\n");

    let mut pdf = Vec::with_capacity(compressed.len() + 1024);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<usize> = Vec::with_capacity(5);

    // 1: Catalog
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    // 2: Pages
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");

    // 3: Page
    offsets.push(pdf.len());
    let page_obj = format!(
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w_pt:.2} {page_h_pt:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>\nendobj\n"
    );
    pdf.extend_from_slice(page_obj.as_bytes());

    // 4: Image XObject
    offsets.push(pdf.len());
    let img_header = format!(
        "4 0 obj\n<< /Type /XObject /Subtype /Image /Width {px_w} /Height {px_h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
        compressed.len()
    );
    pdf.extend_from_slice(img_header.as_bytes());
    pdf.extend_from_slice(&compressed);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");

    // 5: Content stream
    offsets.push(pdf.len());
    let content_obj = format!(
        "5 0 obj\n<< /Length {} >>\nstream\n{content_stream}endstream\nendobj\n",
        content_stream.len()
    );
    pdf.extend_from_slice(content_obj.as_bytes());

    // Cross-reference table
    let xref_offset = pdf.len();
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
    pdf.extend_from_slice(trailer.as_bytes());

    Ok(pdf)
}
