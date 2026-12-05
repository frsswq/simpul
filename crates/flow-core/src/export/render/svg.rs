//! Standalone SVG renderer for `Flow` diagrams, matching GPUI canvas and Visio layout 1:1.

use std::fmt::Write as _;

use crate::geometry::{
    ComputedLayout, document_box_rect, document_stack_back_rect, layout_flow, line_label_point,
    logo_place, number_box_rect, shows_number,
};
use crate::hops::{line_hops, svg_path_with_hops};
use crate::model::{DocumentStyle, Flow, Point, Rect, Step, StepKind};
use crate::style::{
    ARROW_SIZE, CODE_FONT_SIZE, DOCUMENT_FONT_SIZE, FONT, FRAME_LINE, FRAME_STROKE, INK,
    LANE_DIVIDER, LANE_FONT, LANE_FONT_SIZE, LINE_FONT_SIZE, NUMBER_FONT_SIZE, PAPER,
    STEP_FONT_SIZE, STROKE, SUBPROCESS_BAR, TEXT_SPACING, TITLE_FONT, TITLE_FONT_SIZE,
};
use crate::template::template_for;

/// White sheet margin around the flowchart frame (matches Visio `.vsdx` 0.25 in sheet margin).
pub(super) const SHEET_MARGIN_PX: f64 = 24.0;

const FONT_FALLBACK_SANS: &str =
    "Arial Narrow, Liberation Sans Narrow, Liberation Sans, DejaVu Sans, sans-serif";
const FONT_FALLBACK_LANE: &str = "Calibri, Carlito, Liberation Sans, DejaVu Sans, sans-serif";
const FONT_FALLBACK_TITLE: &str = "Georgia, Liberation Serif, DejaVu Serif, serif";

/// Render `flow` as a self-contained SVG document including frame, swimlanes, shapes,
/// document callouts, routed connectors with crossing hops, arrowheads, and labels.
pub fn write_svg(flow: &Flow) -> String {
    let layout = layout_flow(flow);
    let frame = &layout.frame;
    let template = template_for(&flow.template);
    let page_w = frame.width + SHEET_MARGIN_PX * 2.0;
    let page_h = frame.height + SHEET_MARGIN_PX * 2.0;

    let mut out = String::with_capacity(16 * 1024);
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{page_w:.2}" height="{page_h:.2}" viewBox="0 0 {page_w:.2} {page_h:.2}">"#
    );
    let _ = writeln!(
        out,
        r#"<rect x="0" y="0" width="{page_w:.2}" height="{page_h:.2}" fill="{PAPER}"/>"#
    );
    let _ = writeln!(
        out,
        r#"<g transform="translate({SHEET_MARGIN_PX:.2},{SHEET_MARGIN_PX:.2})">"#
    );

    render_frame(&mut out, flow, frame, template);
    render_connectors(&mut out, flow, &layout);
    for step in &flow.steps {
        if let Some(rect) = layout.step_rect(&step.id) {
            render_step(&mut out, step, rect);
        }
    }

    out.push_str("</g>\n</svg>\n");
    out
}

fn render_frame(
    out: &mut String,
    flow: &Flow,
    frame: &crate::geometry::Frame,
    template: &crate::template::Template,
) {
    // Title bar and logo box
    write_rect(out, frame.title, PAPER, FRAME_LINE, FRAME_STROKE);
    write_rect(out, frame.logo, "none", FRAME_LINE, FRAME_STROKE);

    // Embedded vector logo
    let mark = logo_place(frame.logo, &template.logo);
    let scale_x = mark.width / template.logo.width;
    let scale_y = mark.height / template.logo.height;
    let _ = writeln!(
        out,
        r#"<g transform="translate({:.2},{:.2}) scale({:.6},{:.6})">"#,
        mark.x, mark.y, scale_x, scale_y
    );
    for path in template.logo.paths {
        let _ = writeln!(
            out,
            r#"<path fill="{}" d="{}"/>"#,
            template.logo.color, path
        );
    }
    out.push_str("</g>\n");

    // Title text (centered Georgia bold)
    let title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    if !title.is_empty() {
        let cx = frame.title.x + frame.title.width / 2.0;
        let cy = frame.title.y + frame.title.height / 2.0;
        let _ = writeln!(
            out,
            r#"<text x="{cx:.2}" y="{cy:.2}" fill="{INK}" font-family="{TITLE_FONT}, {FONT_FALLBACK_TITLE}" font-size="{TITLE_FONT_SIZE:.2}" font-weight="700" text-anchor="middle" dominant-baseline="central">{}</text>"#,
            xml_escape(title)
        );
    }

    // Code text (right-aligned Georgia bold)
    let code = flow
        .fields
        .get(template.code_field)
        .map_or("", String::as_str);
    if !code.is_empty() {
        let rx = frame.code.right() - 20.0;
        let cy = frame.code.y + frame.code.height / 2.0;
        let _ = writeln!(
            out,
            r#"<text x="{rx:.2}" y="{cy:.2}" fill="{INK}" font-family="{TITLE_FONT}, {FONT_FALLBACK_TITLE}" font-size="{CODE_FONT_SIZE:.2}" font-weight="700" text-anchor="end" dominant-baseline="central">{}</text>"#,
            xml_escape(code)
        );
    }

    // Swimlanes
    for lane in &frame.lanes {
        write_rect(out, lane.rect, PAPER, FRAME_LINE, FRAME_STROKE);
        write_rect(out, lane.header, PAPER, FRAME_LINE, FRAME_STROKE);

        if !lane.name.is_empty() {
            let hx = lane.header.x + lane.header.width / 2.0;
            let hy = lane.header.y + lane.header.height / 2.0;
            let _ = writeln!(
                out,
                r#"<text x="{hx:.2}" y="{hy:.2}" transform="rotate(-90 {hx:.2} {hy:.2})" fill="{INK}" font-family="{LANE_FONT}, {FONT_FALLBACK_LANE}" font-size="{LANE_FONT_SIZE:.2}" font-weight="700" text-anchor="middle" dominant-baseline="central">{}</text>"#,
                xml_escape(&lane.name)
            );
        }

        // Dashed divider along top of lane body
        let _ = writeln!(
            out,
            r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{LANE_DIVIDER}" stroke-width="1" stroke-dasharray="5 3.5"/>"#,
            lane.header.right(),
            lane.rect.y,
            lane.rect.right(),
            lane.rect.y
        );
    }
}

fn render_connectors(out: &mut String, flow: &Flow, layout: &ComputedLayout) {
    let routed = &layout.line_paths;
    let hops = line_hops(routed);

    for (idx, line) in flow.lines.iter().enumerate() {
        let Some(points) = routed.get(idx) else {
            continue;
        };
        if points.len() < 2 {
            continue;
        }
        let line_hop_list = hops.get(idx).map_or(&[][..], Vec::as_slice);
        let d = svg_path_with_hops(points, line_hop_list);
        let _ = writeln!(
            out,
            r#"<path d="{d}" fill="none" stroke="{INK}" stroke-width="{STROKE:.2}" stroke-linejoin="round" stroke-linecap="round"/>"#
        );

        // Open V-shaped arrowhead matching GPUI canvas
        if let (Some(&prev), Some(&tip)) = (points.get(points.len() - 2), points.last()) {
            render_arrowhead(out, prev, tip);
        }

        if let Some(ref label) = line.label
            && !label.trim().is_empty()
            && let Some(pt) = line_label_point(points)
        {
            let est_w = (label.chars().count() as f64 * LINE_FONT_SIZE * 0.56).max(20.0) + 8.0;
            let est_h = LINE_FONT_SIZE + 4.0;
            let _ = writeln!(
                out,
                r#"<rect x="{:.2}" y="{:.2}" width="{est_w:.2}" height="{est_h:.2}" fill="{PAPER}"/>"#,
                pt.x - est_w / 2.0,
                pt.y - est_h / 2.0
            );
            let _ = writeln!(
                out,
                r#"<text x="{:.2}" y="{:.2}" fill="{INK}" font-family="{FONT}, {FONT_FALLBACK_SANS}" font-size="{LINE_FONT_SIZE:.2}" text-anchor="middle" dominant-baseline="central">{}</text>"#,
                pt.x,
                pt.y,
                xml_escape(label)
            );
        }
    }
}

fn render_arrowhead(out: &mut String, prev: Point, tip: Point) {
    let dx = tip.x - prev.x;
    let dy = tip.y - prev.y;
    let len = dx.hypot(dy);
    if len <= 1e-6 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let px = -uy;
    let py = ux;
    let half_w = ARROW_SIZE * 0.45;
    let left_x = tip.x - ux * ARROW_SIZE + px * half_w;
    let left_y = tip.y - uy * ARROW_SIZE + py * half_w;
    let right_x = tip.x - ux * ARROW_SIZE - px * half_w;
    let right_y = tip.y - uy * ARROW_SIZE - py * half_w;
    let _ = writeln!(
        out,
        r#"<path d="M{left_x:.2} {left_y:.2} L{:.2} {:.2} L{right_x:.2} {right_y:.2}" fill="none" stroke="{INK}" stroke-width="{STROKE:.2}" stroke-linecap="round" stroke-linejoin="round"/>"#,
        tip.x, tip.y
    );
}

fn render_step(out: &mut String, step: &Step, rect: Rect) {
    match step.kind {
        StepKind::Process => {
            write_rect(out, rect, PAPER, INK, STROKE);
        }
        StepKind::Subprocess => {
            write_rect(out, rect, PAPER, INK, STROKE);
            let inset = rect.width * SUBPROCESS_BAR;
            let _ = writeln!(
                out,
                r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{INK}" stroke-width="{STROKE:.2}"/>"#,
                rect.x + inset,
                rect.y,
                rect.x + inset,
                rect.bottom()
            );
            let _ = writeln!(
                out,
                r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{INK}" stroke-width="{STROKE:.2}"/>"#,
                rect.right() - inset,
                rect.y,
                rect.right() - inset,
                rect.bottom()
            );
        }
        StepKind::Decision => {
            let cx = rect.x + rect.width / 2.0;
            let cy = rect.y + rect.height / 2.0;
            let _ = writeln!(
                out,
                r#"<polygon points="{cx:.2},{:.2} {:.2},{cy:.2} {cx:.2},{:.2} {:.2},{cy:.2}" fill="{PAPER}" stroke="{INK}" stroke-width="{STROKE:.2}" stroke-linejoin="miter"/>"#,
                rect.y,
                rect.right(),
                rect.bottom(),
                rect.x
            );
        }
        StepKind::Start | StepKind::End => {
            let radius = rect.height / 2.0;
            let _ = writeln!(
                out,
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{radius:.2}" ry="{radius:.2}" fill="{PAPER}" stroke="{INK}" stroke-width="{STROKE:.2}"/>"#,
                rect.x, rect.y, rect.width, rect.height
            );
        }
    }

    // Centered wrapped step label
    if !step.text.trim().is_empty() {
        let inset_x = match step.kind {
            StepKind::Subprocess => rect.width * SUBPROCESS_BAR + TEXT_SPACING,
            StepKind::Decision => rect.width * 0.2,
            _ => TEXT_SPACING + 2.0,
        };
        let text_rect = Rect::new(
            rect.x + inset_x,
            rect.y + TEXT_SPACING,
            (rect.width - inset_x * 2.0).max(20.0),
            (rect.height - TEXT_SPACING * 2.0).max(14.0),
        );
        write_wrapped_text(out, text_rect, &step.text, STEP_FONT_SIZE, false);
    }

    // Top-left number badge
    if shows_number(step) {
        let nb = number_box_rect(rect);
        write_rect(out, nb, PAPER, INK, STROKE);
        let cx = nb.x + nb.width / 2.0;
        let cy = nb.y + nb.height / 2.0;
        let _ = writeln!(
            out,
            r#"<text x="{cx:.2}" y="{cy:.2}" fill="{INK}" font-family="{FONT}, {FONT_FALLBACK_SANS}" font-size="{NUMBER_FONT_SIZE:.2}" font-weight="700" text-anchor="middle" dominant-baseline="central">{}</text>"#,
            xml_escape(&step.number)
        );
    }

    // Bottom-right wavy document overlay (single or stacked multi-document)
    if step.kind.allows_document()
        && let Some(ref doc_text) = step.document
    {
        if step.document_style == DocumentStyle::Multiple {
            render_document_shape(out, document_stack_back_rect(rect));
        }
        let doc = document_box_rect(rect);
        render_document_shape(out, doc);
        let text_rect = Rect::new(
            doc.x + TEXT_SPACING,
            doc.y + 2.0,
            (doc.width - TEXT_SPACING * 2.0).max(16.0),
            (doc.height - 11.0).max(12.0),
        );
        write_wrapped_text(out, text_rect, doc_text, DOCUMENT_FONT_SIZE, false);
    }
}

fn render_document_shape(out: &mut String, doc: Rect) {
    let x = doc.x;
    let y = doc.y;
    let w = doc.width;
    let h = doc.height;
    let base = y + h * 0.85;
    let bulge = h * 0.12;
    let _ = writeln!(
        out,
        r#"<path d="M{x:.2} {y:.2} L{:.2} {y:.2} L{:.2} {base:.2} Q{:.2} {:.2} {:.2} {base:.2} Q{:.2} {:.2} {x:.2} {base:.2} Z" fill="{PAPER}" stroke="{INK}" stroke-width="{STROKE:.2}" stroke-linejoin="round"/>"#,
        x + w,
        x + w,
        x + w * 0.75,
        base - bulge * 2.0,
        x + w * 0.5,
        x + w * 0.25,
        base + bulge * 2.0
    );
}

fn write_rect(out: &mut String, rect: Rect, fill: &str, stroke: &str, stroke_width: f64) {
    let _ = writeln!(
        out,
        r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="{fill}" stroke="{stroke}" stroke-width="{stroke_width:.2}"/>"#,
        rect.x, rect.y, rect.width, rect.height
    );
}

fn write_wrapped_text(out: &mut String, rect: Rect, text: &str, font_size: f64, bold: bool) {
    let max_chars = ((rect.width / (font_size * 0.52)).floor() as usize).max(4);
    let mut lines: Vec<String> = Vec::new();
    for raw_line in text.split('\n') {
        let mut current = String::new();
        for word in raw_line.split_whitespace() {
            if current.is_empty() {
                current.push_str(word);
            } else if current.chars().count() + 1 + word.chars().count() <= max_chars {
                current.push(' ');
                current.push_str(word);
            } else {
                lines.push(current);
                current = String::new();
                word.clone_into(&mut current);
            }
        }
        if !current.is_empty() || raw_line.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        return;
    }

    let line_height = font_size * 1.25;
    let total_h = (lines.len() as f64 - 1.0) * line_height;
    let start_y = rect.y + rect.height / 2.0 - total_h / 2.0;
    let cx = rect.x + rect.width / 2.0;
    let weight = if bold { "700" } else { "400" };

    for (idx, line) in lines.iter().enumerate() {
        let y = start_y + (idx as f64) * line_height;
        let _ = writeln!(
            out,
            r#"<text x="{cx:.2}" y="{y:.2}" fill="{INK}" font-family="{FONT}, {FONT_FALLBACK_SANS}" font-size="{font_size:.2}" font-weight="{weight}" text-anchor="middle" dominant-baseline="central">{}</text>"#,
            xml_escape(line)
        );
    }
}

fn xml_escape(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}
