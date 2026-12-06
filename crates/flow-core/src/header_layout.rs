//! Shared header text wrapping, dynamic header height, and scaled logo placement used across
//! the desktop canvas and every exporter (`.svg`, `.png`, `.pdf`, `.drawio`, `.vsdx`).

use crate::logo::Logo;
use crate::model::{Flow, Rect};
use crate::template::template_for;

/// Deterministic header layout measurements for a flowchart's title bar, logo box, and code box.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderLayoutMetrics {
    pub title_height: f64,
    pub logo_width: f64,
    pub code_width: f64,
    pub title_lines: Vec<String>,
    pub code_lines: Vec<String>,
}

/// Approximate advance width of `text` in CSS pixels for wrapping decisions across all renderers.
pub fn estimate_header_text_width(text: &str, font_size_px: f64, bold: bool) -> f64 {
    let bold_factor = if bold { 1.07 } else { 1.0 };
    let mut units = 0.0;
    for ch in text.chars() {
        units += match ch {
            'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' | ' ' => 0.30,
            'f' | 'j' | 'r' | 't' | '-' | '/' | '(' | ')' => 0.38,
            'm' | 'w' | 'M' | 'W' => 0.86,
            c if c.is_ascii_uppercase() => 0.68,
            c if c.is_ascii_digit() => 0.56,
            _ => 0.54,
        };
    }
    units * font_size_px * bold_factor
}

/// Wrap `text` cleanly into lines that fit within `max_width_px`, breaking long unbroken tokens
/// (such as long document codes) so text never collides with adjacent header regions.
pub fn wrap_text_to_width(
    text: &str,
    max_width_px: f64,
    font_size_px: f64,
    bold: bool,
) -> Vec<String> {
    let limit = max_width_px.max(font_size_px * 2.0);
    let mut lines: Vec<String> = Vec::new();
    for raw_para in text.split('\n') {
        let trimmed = raw_para.trim();
        if trimmed.is_empty() {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            if current.is_empty() {
                push_token_wrapped(&mut lines, &mut current, word, limit, font_size_px, bold);
            } else {
                let candidate = format!("{current} {word}");
                if estimate_header_text_width(&candidate, font_size_px, bold) <= limit {
                    current = candidate;
                } else {
                    lines.push(std::mem::take(&mut current));
                    push_token_wrapped(&mut lines, &mut current, word, limit, font_size_px, bold);
                }
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() && !text.is_empty() {
        lines.push(text.trim().to_owned());
    }
    lines
}

fn push_token_wrapped(
    lines: &mut Vec<String>,
    current: &mut String,
    word: &str,
    limit: f64,
    font_size_px: f64,
    bold: bool,
) {
    if estimate_header_text_width(word, font_size_px, bold) <= limit {
        current.push_str(word);
        return;
    }
    for ch in word.chars() {
        let mut next = current.clone();
        next.push(ch);
        if !current.is_empty() && estimate_header_text_width(&next, font_size_px, bold) > limit {
            lines.push(std::mem::take(current));
        }
        current.push(ch);
    }
}

/// Format the display text for the header code box, including an optional multi-page badge.
pub fn format_header_code_display(code: &str, page_badge: Option<(usize, usize)>) -> String {
    match (code.is_empty(), page_badge) {
        (false, Some((p, total))) => format!("{code} (p. {p}/{total})"),
        (true, Some((p, total))) => format!("Page {p} of {total}"),
        (false, None) => code.to_owned(),
        (true, None) => String::new(),
    }
}

/// Compute header dimensions (auto-growing height for long wrapped title/code or enlarged logo)
/// and wrapped lines for `flow` at `frame_width`.
pub fn compute_header_metrics(
    flow: &Flow,
    frame_width: f64,
    page_badge: Option<(usize, usize)>,
) -> HeaderLayoutMetrics {
    let spec = template_for(&flow.template).frame;
    let template = template_for(&flow.template);
    let logo_scale = flow.effective_logo_scale();
    let logo_width = (spec.logo_width * logo_scale.max(1.0)).round();
    let code_width = spec.code_width;

    let title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    let code = flow
        .fields
        .get(template.code_field)
        .map_or("", String::as_str);
    let code_display = format_header_code_display(code, page_badge);

    let title_font_size = flow.effective_title_font_size();
    let title_bold = flow.effective_title_bold();
    let code_font_size = flow.effective_code_font_size();
    let code_bold = flow.effective_code_bold();

    // Reserve symmetric inner margins so centered title never touches logo or code boxes.
    let title_max_w = (frame_width - logo_width - code_width - 56.0).max(160.0);
    let code_max_w = (code_width - 28.0).max(80.0);

    let title_lines = if title.is_empty() {
        Vec::new()
    } else {
        wrap_text_to_width(title, title_max_w, title_font_size, title_bold)
    };
    let code_lines = if code_display.is_empty() {
        Vec::new()
    } else {
        wrap_text_to_width(&code_display, code_max_w, code_font_size, code_bold)
    };

    let title_lh = (title_font_size * 1.25).ceil();
    let code_lh = (code_font_size * 1.25).ceil();
    let title_req_h = (title_lines.len().max(1) as f64) * title_lh + 24.0;
    let code_req_h = (code_lines.len().max(1) as f64) * code_lh + 24.0;
    let logo_req_h = (spec.title_height * logo_scale.max(1.0)).round();

    let title_height = spec
        .title_height
        .max(logo_req_h)
        .max(title_req_h)
        .max(code_req_h)
        .ceil();

    HeaderLayoutMetrics {
        title_height,
        logo_width,
        code_width,
        title_lines,
        code_lines,
    }
}

/// Fit any aspect-ratio logo centered inside `box_rect` scaled by `scale` (`1.0` = default 12 px margin).
///
/// For `scale <= 1.0`, scales down inside `box_rect` around its center.
/// For `scale > 1.0`, `box_rect` has already been enlarged proportionally by `compute_header_metrics`,
/// so fitting to `box_rect` enlarges the mark cleanly without clipping.
pub fn logo_fit_rect_scaled(box_rect: Rect, width: f64, height: f64, scale: f64) -> Rect {
    let margin = 12.0;
    let safe_w = width.max(1.0);
    let safe_h = height.max(1.0);
    let fit_scale = ((box_rect.width - 2.0 * margin) / safe_w)
        .min((box_rect.height - 2.0 * margin) / safe_h)
        .max(0.0);
    let shrink = scale.clamp(0.4, 1.0);
    let final_scale = fit_scale * shrink;
    let w = safe_w * final_scale;
    let h = safe_h * final_scale;
    Rect::new(
        box_rect.x + (box_rect.width - w) / 2.0,
        box_rect.y + (box_rect.height - h) / 2.0,
        w,
        h,
    )
}

/// Logo bounding box centered inside `box_rect`, scaled by `scale`.
pub fn logo_place_scaled(box_rect: Rect, logo: &Logo, scale: f64) -> Rect {
    logo_fit_rect_scaled(box_rect, logo.width, logo.height, scale)
}
