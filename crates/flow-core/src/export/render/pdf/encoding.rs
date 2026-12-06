//! `WinAnsi` text encoding, PDF font classification, width estimation, and custom PNG logo
//! decoding for the pure-Rust vector PDF exporter.

use std::fmt::Write as _;
use std::io::Write as _;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::logo::decode_logo_png_base64;
use crate::model::Flow;
use crate::pagination::OffPageConnector;
use crate::template::Template;

use super::super::RenderError;

/// Optional embedded RGB image (used for custom PNG logos composited onto white paper).
pub(in crate::export::render) struct PdfImageXObject {
    pub width: u32,
    pub height: u32,
    pub flate_rgb: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum PdfFont {
    Sans,
    SansBold,
    Serif,
    SerifBold,
}

impl PdfFont {
    pub(super) const fn resource_name(self) -> &'static str {
        match self {
            Self::Sans => "F1",
            Self::SansBold => "F2",
            Self::Serif => "F3",
            Self::SerifBold => "F4",
        }
    }

    pub(super) fn from_family(family: &str, bold: bool) -> Self {
        let lower = family.to_ascii_lowercase();
        let is_serif =
            lower.contains("georgia") || lower.contains("times") || lower.contains("serif");
        match (is_serif, bold) {
            (true, true) => Self::SerifBold,
            (true, false) => Self::Serif,
            (false, true) => Self::SansBold,
            (false, false) => Self::Sans,
        }
    }
}

pub(super) fn decode_logo_pdf_image(
    data_base64: &str,
) -> Result<Option<PdfImageXObject>, RenderError> {
    let Some((png_bytes, _, _)) = decode_logo_png_base64(data_base64) else {
        return Ok(None);
    };
    let Ok(decoded) = image::load_from_memory_with_format(&png_bytes, image::ImageFormat::Png)
    else {
        return Ok(None);
    };
    let rgba = decoded.into_rgba8();
    let (width, height) = rgba.dimensions();
    let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in rgba.pixels() {
        let a = u16::from(px[3]);
        let inv = 255 - a;
        rgb.push(((u16::from(px[0]) * a + 255 * inv) / 255) as u8);
        rgb.push(((u16::from(px[1]) * a + 255 * inv) / 255) as u8);
        rgb.push(((u16::from(px[2]) * a + 255 * inv) / 255) as u8);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&rgb)
        .map_err(|e| RenderError::PdfCompress(e.to_string()))?;
    let flate_rgb = encoder
        .finish()
        .map_err(|e| RenderError::PdfCompress(e.to_string()))?;
    Ok(Some(PdfImageXObject {
        width,
        height,
        flate_rgb,
    }))
}

pub(super) fn format_code_display(code: &str, page_badge: Option<(usize, usize)>) -> String {
    match (code.is_empty(), page_badge) {
        (false, Some((p, total))) => format!("{code}  (p. {p}/{total})"),
        (true, Some((p, total))) => format!("Page {p} of {total}"),
        (false, None) => code.to_owned(),
        (true, None) => String::new(),
    }
}

pub(super) fn page_is_winansi(
    flow: &Flow,
    template: &Template,
    off_page: &[OffPageConnector],
    page_badge: Option<(usize, usize)>,
) -> bool {
    let title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    let code = flow
        .fields
        .get(template.code_field)
        .map_or("", String::as_str);
    let code_display = format_code_display(code, page_badge);
    if !str_is_winansi(title) || !str_is_winansi(&code_display) {
        return false;
    }
    for lane in &flow.lanes {
        if !str_is_winansi(&lane.name) {
            return false;
        }
    }
    for step in &flow.steps {
        if !str_is_winansi(&step.text) || !str_is_winansi(&step.number) {
            return false;
        }
        if let Some(ref doc) = step.document
            && !str_is_winansi(doc)
        {
            return false;
        }
    }
    for line in &flow.lines {
        if let Some(ref label) = line.label
            && !str_is_winansi(label)
        {
            return false;
        }
    }
    for opc in off_page {
        if !str_is_winansi(&opc.tag) {
            return false;
        }
        if let Some(ref lbl) = opc.line_label
            && !str_is_winansi(lbl)
        {
            return false;
        }
    }
    true
}

fn str_is_winansi(text: &str) -> bool {
    text.chars()
        .all(|ch| ch == '\n' || ch == '\r' || ch == '\t' || char_to_winansi(ch).is_some())
}

fn char_to_winansi(ch: char) -> Option<u8> {
    let cp = ch as u32;
    if (0x20..=0x7E).contains(&cp) || (0xA0..=0xFF).contains(&cp) {
        return Some(cp as u8);
    }
    match ch {
        '\u{20AC}' => Some(0x80),
        '\u{201A}' => Some(0x82),
        '\u{0192}' => Some(0x83),
        '\u{201E}' => Some(0x84),
        '\u{2026}' => Some(0x85),
        '\u{2020}' => Some(0x86),
        '\u{2021}' => Some(0x87),
        '\u{02C6}' => Some(0x88),
        '\u{2030}' => Some(0x89),
        '\u{0160}' => Some(0x8A),
        '\u{2039}' => Some(0x8B),
        '\u{0152}' => Some(0x8C),
        '\u{017D}' => Some(0x8E),
        '\u{2018}' => Some(0x91),
        '\u{2019}' => Some(0x92),
        '\u{201C}' => Some(0x93),
        '\u{201D}' => Some(0x94),
        '\u{2022}' => Some(0x95),
        '\u{2013}' => Some(0x96),
        '\u{2014}' => Some(0x97),
        '\u{02DC}' => Some(0x98),
        '\u{2122}' => Some(0x99),
        '\u{0161}' => Some(0x9A),
        '\u{203A}' => Some(0x9B),
        '\u{0153}' => Some(0x9C),
        '\u{017E}' => Some(0x9E),
        '\u{0178}' => Some(0x9F),
        _ => None,
    }
}

pub(super) fn encode_winansi_literal(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        let b = if ch == '\t' {
            b' '
        } else {
            char_to_winansi(ch)?
        };
        match b {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7E => out.push(b as char),
            other => {
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    Some(out)
}

pub(super) fn estimate_text_width_pt(text: &str, font: PdfFont, size_pt: f64) -> f64 {
    let scale = match font {
        PdfFont::Sans => 1.0,
        PdfFont::SansBold => 1.04,
        PdfFont::Serif => 0.94,
        PdfFont::SerifBold => 0.98,
    };
    let units: f64 = text
        .chars()
        .map(|ch| match ch {
            'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' | '`' | '\u{2018}'
            | '\u{2019}' => 0.28,
            'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '/' | '-' | ' ' | '\u{00A0}' => 0.33,
            'm' | 'w' | 'M' | 'W' | 'G' | 'O' | 'Q' | '@' | '%' | '&' | '\u{2014}' => 0.78,
            'A'..='Z' => 0.66,
            _ => 0.53,
        })
        .sum();
    units * size_pt * scale
}

pub(super) fn parse_hex_rgb(hex: &str) -> Option<(f64, f64, f64)> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    Some((
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    ))
}

pub(super) fn signum_zero(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}
