//! Shared header text wrapping, dynamic header height, and scaled logo placement used across
//! the desktop canvas and every exporter (`.svg`, `.png`, `.pdf`, `.drawio`, `.vsdx`).

use crate::model::{Flow, Rect};
use crate::template::SOP_TEMPLATE;

/// Widest the header code box grows to keep a long document code on one line.
const MAX_CODE_WIDTH: f64 = 280.0;
/// Title text room the code box never takes away when it grows.
const MIN_TITLE_TEXT_WIDTH: f64 = 240.0;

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
///
/// Every renderer paints these wrapped lines, and the canvas wraps again only if a line is wider
/// than its box. The estimate must therefore not undercount: bold uses `1.15`, measured against
/// bold Georgia (the default header font, about 7% wider than `1.07` predicted). Regular Georgia
/// and Arial measure 2-7% under the table, so they keep the plain factor.
pub(crate) fn estimate_header_text_width(text: &str, font_size_px: f64, bold: bool) -> f64 {
    let bold_factor = if bold { 1.15 } else { 1.0 };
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

/// Widest a connector label runs before it wraps, in world pixels.
pub(crate) const LINE_LABEL_MAX_WIDTH: f64 = 120.0;

/// Connector label wrapped to `LINE_LABEL_MAX_WIDTH`, so a long label never runs across a lane.
/// The canvas, SVG, and PDF renderers all paint these lines.
pub fn wrap_connector_label(label: &str, font_size_px: f64, bold: bool) -> Vec<String> {
    wrap_text_to_width(label.trim(), LINE_LABEL_MAX_WIDTH, font_size_px, bold)
}

/// Wrap `text` cleanly into lines that fit within `max_width_px`, breaking long unbroken tokens
/// (such as long document codes) so text never collides with adjacent header regions.
pub(crate) fn wrap_text_to_width(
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
    // Prefer breaking long hyphenated tokens (e.g. SOP codes like `SOP-FIN-TREASURY-2026-REV14`)
    // at `-` boundaries before falling back to character-by-character breaks.
    if word.contains('-') {
        for segment in word.split_inclusive('-') {
            if estimate_header_text_width(segment, font_size_px, bold) <= limit {
                if current.is_empty() {
                    current.push_str(segment);
                } else {
                    let candidate = format!("{current}{segment}");
                    if estimate_header_text_width(&candidate, font_size_px, bold) <= limit {
                        current.push_str(segment);
                    } else {
                        lines.push(std::mem::take(current));
                        current.push_str(segment);
                    }
                }
            } else {
                if !current.is_empty() {
                    lines.push(std::mem::take(current));
                }
                push_chars_wrapped(lines, current, segment, limit, font_size_px, bold);
            }
        }
        return;
    }
    push_chars_wrapped(lines, current, word, limit, font_size_px, bold);
}

fn push_chars_wrapped(
    lines: &mut Vec<String>,
    current: &mut String,
    token: &str,
    limit: f64,
    font_size_px: f64,
    bold: bool,
) {
    for ch in token.chars() {
        let mut next = current.clone();
        next.push(ch);
        if !current.is_empty() && estimate_header_text_width(&next, font_size_px, bold) > limit {
            lines.push(std::mem::take(current));
        }
        current.push(ch);
    }
}

/// Wrap and, if needed, shrink a vertical swimlane header label so long multi-word names wrap
/// cleanly across lines and unbreakable compound words fit inside `(avail_len x avail_thickness)`
/// without clipping.
pub fn fit_lane_header_lines(
    name: &str,
    avail_len: f64,
    avail_thickness: f64,
    base_font_size: f64,
    bold: bool,
) -> (Vec<String>, f64) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return (Vec::new(), base_font_size);
    }
    let len_limit = avail_len.max(24.0);
    let thick_limit = avail_thickness.max(12.0);
    let start_size = if base_font_size.is_finite() {
        base_font_size.clamp(7.0, 48.0)
    } else {
        11.0
    };
    let min_size = 7.0_f64.min(start_size);

    let words: Vec<&str> = trimmed.split_whitespace().collect();
    let mut size = start_size;
    loop {
        let line_h = size * 1.15;
        let max_lines = (thick_limit / line_h).floor().max(1.0) as usize;
        if let Some(wrapped) = try_word_wrap(&words, len_limit, max_lines, size, bold) {
            return (wrapped, size);
        }
        if size <= min_size + 0.05 {
            break;
        }
        size = (size - 0.75).max(min_size);
    }

    let line_h = min_size * 1.15;
    let max_lines = (thick_limit / line_h).floor().max(1.0) as usize;
    let mut wrapped = wrap_text_to_width(trimmed, len_limit, min_size, bold);
    if wrapped.len() > max_lines {
        wrapped.truncate(max_lines);
        if let Some(last) = wrapped.last_mut() {
            while !last.is_empty()
                && estimate_header_text_width(&format!("{last}..."), min_size, bold) > len_limit
            {
                last.pop();
            }
            last.push_str("...");
        }
    }
    (wrapped, min_size)
}

fn try_word_wrap(
    words: &[&str],
    limit: f64,
    max_lines: usize,
    font_size_px: f64,
    bold: bool,
) -> Option<Vec<String>> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for &word in words {
        if estimate_header_text_width(word, font_size_px, bold) > limit {
            return None;
        }
        if current.is_empty() {
            current.push_str(word);
        } else {
            let candidate = format!("{current} {word}");
            if estimate_header_text_width(&candidate, font_size_px, bold) <= limit {
                current = candidate;
            } else {
                lines.push(std::mem::take(&mut current));
                if lines.len() >= max_lines {
                    return None;
                }
                current.push_str(word);
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    (lines.len() <= max_lines).then_some(lines)
}

/// Format the display text for the header code box, including an optional multi-page badge.
pub(crate) fn format_header_code_display(code: &str, page_badge: Option<(usize, usize)>) -> String {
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
    let template = &SOP_TEMPLATE;
    let spec = template.frame;
    let logo_scale = flow.effective_logo_scale();
    // Keep the logo box width locked to the swimlane header column so the vertical divider line
    // between Logo/Title and Swimlane Header/Body always stays flush at every logo scale.
    let logo_width = spec.logo_width;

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

    // Widen the code box so a long document code fits on one line, up to `MAX_CODE_WIDTH` and
    // never below `MIN_TITLE_TEXT_WIDTH` of room for the title.
    let code_one_line = code_display
        .split('\n')
        .map(|line| estimate_header_text_width(line.trim(), code_font_size, code_bold))
        .fold(0.0, f64::max)
        + 28.0;
    let code_cap = (frame_width - logo_width - 56.0 - MIN_TITLE_TEXT_WIDTH).max(spec.code_width);
    let code_width = code_one_line
        .ceil()
        .clamp(spec.code_width, MAX_CODE_WIDTH.min(code_cap));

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

/// Fit any aspect-ratio logo centered inside `box_rect` scaled by `scale` (`0.4..=1.6`).
///
/// The logo box width stays flush with `lane_header_width` while `title_height` grows for
/// `scale > 1.0`. The logo scales linearly from its `100%` baseline size and is always clamped
/// cleanly inside `box_rect` with at least `4 px` padding so it never crosses the vertical border.
pub fn logo_fit_rect_scaled(box_rect: Rect, width: f64, height: f64, scale: f64) -> Rect {
    let base_margin = 12.0;
    let min_margin = 4.0;
    let safe_w = width.max(1.0);
    let safe_h = height.max(1.0);
    let clamped_scale = scale.clamp(0.4, 1.6);
    let base_h = (box_rect.height / clamped_scale.max(1.0)).max(24.0);
    let base_fit = ((box_rect.width - 2.0 * base_margin).max(1.0) / safe_w)
        .min((base_h - 2.0 * base_margin).max(1.0) / safe_h)
        .max(0.0);
    let max_fit = ((box_rect.width - 2.0 * min_margin).max(1.0) / safe_w)
        .min((box_rect.height - 2.0 * min_margin).max(1.0) / safe_h)
        .max(0.0);
    let final_scale = (base_fit * clamped_scale).min(max_fit);
    let w = safe_w * final_scale;
    let h = safe_h * final_scale;
    Rect::new(
        box_rect.x + (box_rect.width - w) / 2.0,
        box_rect.y + (box_rect.height - h) / 2.0,
        w,
        h,
    )
}
