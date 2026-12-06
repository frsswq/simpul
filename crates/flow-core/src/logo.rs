//! Embedded vector logo definition and custom logo image normalization shared across the editor
//! and all exporters (`.json`, `.svg`, `.png`, `.pdf`, `.drawio`, `.vsdx`).

use std::io::Cursor;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::ImageFormat;
use image::imageops::FilterType;
use resvg::{tiny_skia, usvg};
use thiserror::Error;

use crate::model::FlowLogo;

/// Maximum normalized pixel bounds for imported custom logos (crisp at 300 DPI while keeping
/// embedded `.json`/`.drawio`/`.vsdx` payloads compact).
const MAX_LOGO_WIDTH: u32 = 512;
const MAX_LOGO_HEIGHT: u32 = 256;

#[derive(Debug, Error)]
pub enum LogoError {
    #[error("logo file is empty")]
    Empty,
    #[error("unsupported or invalid logo image: {0}")]
    Decode(String),
    #[error("failed to encode normalized PNG logo: {0}")]
    Encode(String),
}

#[derive(Debug, Clone, Copy)]
pub struct Logo {
    pub width: f64,
    pub height: f64,
    pub color: &'static str,
    pub paths: &'static [&'static str],
}

pub const BRAND_LOGO: Logo = Logo {
    width: 1180.41,
    height: 183.84,
    color: "#1D3863",
    paths: &[
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
        "M0,0H1180.41V183.84H0Z",
    ],
};

/// Build a self-contained SVG document for a built-in vector logo.
pub fn logo_svg(logo: &Logo) -> String {
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}">"#,
        logo.width, logo.height
    );
    for path in logo.paths {
        svg.push_str(r#"<path fill=""#);
        svg.push_str(logo.color);
        svg.push_str(r#"" d=""#);
        svg.push_str(path);
        svg.push_str(r#""/>"#);
    }
    svg.push_str("</svg>");
    svg
}

/// Import a user-selected logo file (`.png`, `.jpg`, `.jpeg`, `.webp`, `.gif`, or `.svg`) and
/// normalize it into a compact, full-color transparent PNG [`FlowLogo::Png`].
pub fn import_logo_bytes(bytes: &[u8]) -> Result<FlowLogo, LogoError> {
    if bytes.is_empty() {
        return Err(LogoError::Empty);
    }
    if looks_like_svg(bytes) {
        return import_svg_logo(bytes);
    }
    let decoded = image::load_from_memory(bytes).map_err(|e| LogoError::Decode(e.to_string()))?;
    let resized = if decoded.width() > MAX_LOGO_WIDTH || decoded.height() > MAX_LOGO_HEIGHT {
        decoded.resize(MAX_LOGO_WIDTH, MAX_LOGO_HEIGHT, FilterType::Lanczos3)
    } else {
        decoded
    };
    let width = resized.width().max(1);
    let height = resized.height().max(1);
    let mut png_bytes = Vec::new();
    resized
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .map_err(|e| LogoError::Encode(e.to_string()))?;
    Ok(FlowLogo::Png {
        width,
        height,
        data_base64: STANDARD.encode(&png_bytes),
    })
}

/// Decode a base64-encoded PNG logo back to raw PNG bytes and `(width, height)`.
pub fn decode_logo_png_base64(data_base64: &str) -> Option<(Vec<u8>, u32, u32)> {
    let bytes = STANDARD.decode(data_base64.trim()).ok()?;
    let (w, h) = png_dimensions(&bytes)?;
    Some((bytes, w, h))
}

/// Read `(width, height)` directly from a PNG IHDR chunk without decoding pixels.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[0..8] != SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w > 0 && h > 0).then_some((w, h))
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
}

fn import_svg_logo(bytes: &[u8]) -> Result<FlowLogo, LogoError> {
    let opt = usvg::Options::default();
    let tree = usvg::Tree::from_data(bytes, &opt).map_err(|e| LogoError::Decode(e.to_string()))?;
    let src_w = f64::from(tree.size().width()).max(1.0);
    let src_h = f64::from(tree.size().height()).max(1.0);
    let scale = (f64::from(MAX_LOGO_WIDTH) / src_w).min(f64::from(MAX_LOGO_HEIGHT) / src_h);
    let width = (src_w * scale)
        .round()
        .clamp(1.0, f64::from(MAX_LOGO_WIDTH)) as u32;
    let height = (src_h * scale)
        .round()
        .clamp(1.0, f64::from(MAX_LOGO_HEIGHT)) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| LogoError::Encode(format!("invalid raster size {width}x{height}")))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(width as f32 / src_w as f32, height as f32 / src_h as f32),
        &mut pixmap.as_mut(),
    );
    let png_bytes = pixmap
        .encode_png()
        .map_err(|e| LogoError::Encode(e.to_string()))?;
    Ok(FlowLogo::Png {
        width,
        height,
        data_base64: STANDARD.encode(&png_bytes),
    })
}
