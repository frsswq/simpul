//! Standalone SVG renderer for `Flow` diagrams, matching desktop canvas and Visio layout 1:1.

use std::fmt::Write as _;

use crate::geometry::{
    ComputedLayout, document_box_rect, document_stack_back_rect, layout_flow, number_box_rect,
    shows_number,
};
use crate::header_layout::{
    compute_header_metrics, fit_lane_header_lines, logo_fit_rect_scaled, wrap_connector_label,
    wrap_text_to_width,
};
use crate::hops::{line_hops, svg_path_with_hops};
use crate::line_label::{
    estimate_line_label_box, label_overlaps_path, line_label_center_with_offset,
};
use crate::model::{DocumentStyle, Flow, FlowLogo, Point, Rect, Step, StepKind};
use crate::pagination::{
    FlowPage, OffPageConnector, compute_opc_layouts, opc_gutters, split_flow_pages,
};
use crate::style::{
    ARROW_SIZE, DOCUMENT_FONT_SIZE, FONT, FRAME_LINE, FRAME_STROKE, INK, LANE_DIVIDER, LANE_FONT,
    LANE_FONT_SIZE, LINE_FONT_SIZE, NUMBER_FONT_SIZE, PAPER, STROKE, SUBPROCESS_BAR, TEXT_SPACING,
};

/// White sheet margin around the flowchart frame (matches Visio `.vsdx` 0.25 in sheet margin).
pub(super) const SHEET_MARGIN_PX: f64 = 24.0;

const FONT_FALLBACK_SANS: &str =
    "Arial Narrow, Liberation Sans Narrow, Liberation Sans, DejaVu Sans, sans-serif";
const FONT_FALLBACK_LANE: &str = "Calibri, Carlito, Liberation Sans, DejaVu Sans, sans-serif";
const FONT_FALLBACK_TITLE: &str = "Georgia, Liberation Serif, DejaVu Serif, serif";

/// Render `flow` as a self-contained SVG document including frame, swimlanes, shapes,
/// document callouts, routed connectors with crossing hops, arrowheads, and labels.
pub fn write_svg(flow: &Flow) -> String {
    render_svg_internal(flow, &[], None)
}

/// Render one split `FlowPage` as a self-contained SVG document including paired
/// Off-Page Connector badges (`A`, `p. 2` / `p. 1`) and page indicator when multi-page.
pub(crate) fn write_svg_page(page: &FlowPage) -> String {
    let page_badge = (page.total_pages > 1).then_some((page.page_number, page.total_pages));
    render_svg_internal(&page.flow, &page.off_page_connectors, page_badge)
}

/// Split `flow` at column boundaries (`max_cols_per_page`) and render each page as SVG.
pub fn write_svg_pages(flow: &Flow, max_cols_per_page: u16) -> Vec<String> {
    split_flow_pages(flow, max_cols_per_page)
        .iter()
        .map(write_svg_page)
        .collect()
}

fn render_svg_internal(
    flow: &Flow,
    off_page: &[OffPageConnector],
    page_badge: Option<(usize, usize)>,
) -> String {
    let layout = layout_flow(flow);
    let mut frame = layout.frame.clone();
    let (left_gutter, right_gutter) = opc_gutters(off_page);
    if left_gutter > 0.0 || right_gutter > 0.0 {
        frame.width += left_gutter + right_gutter;
        frame.title.width = frame.width;
        frame.code.x = frame.width - frame.code.width;
        for lane in &mut frame.lanes {
            lane.rect.width = frame.width;
        }
    }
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

    render_frame(&mut out, flow, &frame, page_badge);
    if left_gutter > 0.0 {
        let _ = writeln!(out, r#"<g transform="translate({left_gutter:.2},0)">"#);
    }
    render_connectors(&mut out, flow, &layout);
    for step in &flow.steps {
        if let Some(rect) = layout.step_rect(&step.id) {
            render_step(&mut out, step, rect);
        }
    }
    if left_gutter > 0.0 {
        out.push_str("</g>\n");
    }
    render_off_page_connectors(&mut out, flow, &frame, &layout, off_page, left_gutter);

    out.push_str("</g>\n</svg>\n");
    out
}

fn render_frame(
    out: &mut String,
    flow: &Flow,
    frame: &crate::geometry::Frame,
    page_badge: Option<(usize, usize)>,
) {
    // Title bar and logo box
    write_rect(out, frame.title, PAPER, FRAME_LINE, FRAME_STROKE);
    write_rect(out, frame.logo, "none", FRAME_LINE, FRAME_STROKE);

    // Optional custom embedded PNG logo
    let logo_scale = flow.effective_logo_scale();
    if let Some(FlowLogo::Png {
        width,
        height,
        data_base64,
    }) = &flow.logo
    {
        let mark = logo_fit_rect_scaled(
            frame.logo,
            f64::from(*width),
            f64::from(*height),
            logo_scale,
        );
        let _ = writeln!(
            out,
            r#"<image x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" preserveAspectRatio="xMidYMid meet" href="data:image/png;base64,{data_base64}"/>"#,
            mark.x, mark.y, mark.width, mark.height
        );
    }

    // Wrapped Title & Code text honoring editable fonts/sizes/weights
    let header_metrics = compute_header_metrics(flow, frame.width, page_badge);
    if !header_metrics.title_lines.is_empty() {
        let title_font = flow.effective_title_font();
        let title_size = flow.effective_title_font_size();
        let title_weight = if flow.effective_title_bold() {
            "700"
        } else {
            "400"
        };
        let title_left = frame.logo.right() + 28.0;
        let title_right = (frame.code.x - 28.0).max(title_left + 120.0);
        let cx = f64::midpoint(title_left, title_right);
        let line_h = title_size * 1.25;
        let total_h = (header_metrics.title_lines.len() as f64) * line_h;
        let start_y = frame.title.y + (frame.title.height - total_h) / 2.0 + line_h / 2.0;
        for (idx, line) in header_metrics.title_lines.iter().enumerate() {
            let y = start_y + (idx as f64) * line_h;
            let _ = writeln!(
                out,
                r#"<text x="{cx:.2}" y="{y:.2}" fill="{INK}" font-family="{}, {FONT_FALLBACK_TITLE}" font-size="{title_size:.2}" font-weight="{title_weight}" text-anchor="middle" dominant-baseline="central">{}</text>"#,
                xml_escape(title_font),
                xml_escape(line)
            );
        }
    }

    if !header_metrics.code_lines.is_empty() {
        let code_font = flow.effective_code_font();
        let code_size = flow.effective_code_font_size();
        let code_weight = if flow.effective_code_bold() {
            "700"
        } else {
            "400"
        };
        let rx = frame.code.right() - 16.0;
        let line_h = code_size * 1.25;
        let total_h = (header_metrics.code_lines.len() as f64) * line_h;
        let start_y = frame.code.y + (frame.code.height - total_h) / 2.0 + line_h / 2.0;
        for (idx, line) in header_metrics.code_lines.iter().enumerate() {
            let y = start_y + (idx as f64) * line_h;
            let _ = writeln!(
                out,
                r#"<text x="{rx:.2}" y="{y:.2}" fill="{INK}" font-family="{}, {FONT_FALLBACK_TITLE}" font-size="{code_size:.2}" font-weight="{code_weight}" text-anchor="end" dominant-baseline="central">{}</text>"#,
                xml_escape(code_font),
                xml_escape(line)
            );
        }
    }

    // Swimlanes
    for (idx, lane) in frame.lanes.iter().enumerate() {
        write_rect(out, lane.rect, PAPER, FRAME_LINE, FRAME_STROKE);
        write_rect(out, lane.header, PAPER, FRAME_LINE, FRAME_STROKE);

        if !lane.name.is_empty() {
            let hx = lane.header.x + lane.header.width / 2.0;
            let hy = lane.header.y + lane.header.height / 2.0;
            let (font, size, bold) =
                flow.lanes
                    .get(idx)
                    .map_or((LANE_FONT, LANE_FONT_SIZE, true), |l| {
                        (
                            l.effective_font(),
                            l.effective_font_size(),
                            l.effective_bold(),
                        )
                    });
            let weight = if bold { "700" } else { "400" };
            let (lines, fitted_size) = fit_lane_header_lines(
                &lane.name,
                (lane.header.height - 14.0).max(24.0),
                (lane.header.width - 8.0).max(14.0),
                size,
                bold,
            );
            let line_h = fitted_size * 1.15;
            let total_h = (lines.len().max(1) as f64) * line_h;
            let start_y = hy - total_h / 2.0 + line_h / 2.0;
            let _ = write!(
                out,
                r#"<text x="{hx:.2}" y="{hy:.2}" transform="rotate(-90 {hx:.2} {hy:.2})" fill="{INK}" font-family="{}, {FONT_FALLBACK_LANE}" font-size="{fitted_size:.2}" font-weight="{weight}" text-anchor="middle" dominant-baseline="central">"#,
                xml_escape(font),
            );
            for (li, line_text) in lines.iter().enumerate() {
                let ly = start_y + (li as f64) * line_h;
                let _ = write!(
                    out,
                    r#"<tspan x="{hx:.2}" y="{ly:.2}">{}</tspan>"#,
                    xml_escape(line_text)
                );
            }
            let _ = writeln!(out, "</text>");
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

        // Open V-shaped arrowhead matching desktop canvas
        if let (Some(&prev), Some(&tip)) = (points.get(points.len() - 2), points.last()) {
            render_arrowhead(out, prev, tip);
        }

        if let Some(ref label) = line.label
            && !label.trim().is_empty()
        {
            let font = line.effective_font();
            let font_size = line.effective_font_size();
            let bold = line.effective_bold();
            let weight = if bold { "700" } else { "400" };
            let lines = wrap_connector_label(label, font_size, bold);
            let line_h = font_size * 1.15;
            let (est_w, est_h) = estimate_line_label_box(label, font_size, bold);
            let Some(pt) = line_label_center_with_offset(points, est_w, est_h, line.label_offset)
            else {
                continue;
            };
            if label_overlaps_path(points, pt, est_w, est_h) {
                let _ = writeln!(
                    out,
                    r#"<rect x="{:.2}" y="{:.2}" width="{est_w:.2}" height="{est_h:.2}" fill="{PAPER}"/>"#,
                    pt.x - est_w / 2.0,
                    pt.y - est_h / 2.0
                );
            }
            let first_y = pt.y - (lines.len().saturating_sub(1) as f64) * line_h / 2.0;
            for (k, text) in lines.iter().enumerate() {
                let _ = writeln!(
                    out,
                    r#"<text x="{:.2}" y="{:.2}" fill="{INK}" font-family="{}, {FONT_FALLBACK_SANS}" font-size="{font_size:.2}" font-weight="{weight}" text-anchor="middle" dominant-baseline="central">{}</text>"#,
                    pt.x,
                    first_y + k as f64 * line_h,
                    xml_escape(font),
                    xml_escape(text)
                );
            }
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
        write_wrapped_text(
            out,
            text_rect,
            &step.text,
            step.effective_font(),
            step.effective_font_size(),
            step.effective_bold(),
        );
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
            render_document_shape(out, document_stack_back_rect(rect, Some(doc_text)));
        }
        let doc = document_box_rect(rect, Some(doc_text));
        render_document_shape(out, doc);
        let text_rect = Rect::new(
            doc.x + TEXT_SPACING,
            doc.y + 2.0,
            (doc.width - TEXT_SPACING * 2.0).max(16.0),
            (doc.height * 0.84 - 4.0).max(12.0),
        );
        write_wrapped_text_aligned(
            out,
            text_rect,
            doc_text,
            FONT,
            DOCUMENT_FONT_SIZE,
            false,
            doc_text.contains('\n'),
        );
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

fn write_wrapped_text(
    out: &mut String,
    rect: Rect,
    text: &str,
    font: &str,
    font_size: f64,
    bold: bool,
) {
    write_wrapped_text_aligned(out, rect, text, font, font_size, bold, false);
}

fn write_wrapped_text_aligned(
    out: &mut String,
    rect: Rect,
    text: &str,
    font: &str,
    font_size: f64,
    bold: bool,
    left_align: bool,
) {
    let lines = wrap_text_to_width(text, rect.width, font_size, bold);
    if lines.is_empty() {
        return;
    }

    let line_height = font_size * 1.25;
    let total_h = (lines.len() as f64 - 1.0) * line_height;
    let start_y = rect.y + rect.height / 2.0 - total_h / 2.0;
    let (tx, anchor) = if left_align {
        (rect.x, "start")
    } else {
        (rect.x + rect.width / 2.0, "middle")
    };
    let weight = if bold { "700" } else { "400" };

    for (idx, line) in lines.iter().enumerate() {
        let y = start_y + (idx as f64) * line_height;
        let _ = writeln!(
            out,
            r#"<text x="{tx:.2}" y="{y:.2}" fill="{INK}" font-family="{}, {FONT_FALLBACK_SANS}" font-size="{font_size:.2}" font-weight="{weight}" text-anchor="{anchor}" dominant-baseline="central">{}</text>"#,
            xml_escape(font),
            xml_escape(line)
        );
    }
}

fn render_off_page_connectors(
    out: &mut String,
    flow: &Flow,
    frame: &crate::geometry::Frame,
    layout: &ComputedLayout,
    off_page: &[OffPageConnector],
    left_gutter: f64,
) {
    let badges = compute_opc_layouts(flow, layout, off_page, frame.width, left_gutter);
    for badge in &badges {
        if badge.connector_path.len() >= 2 {
            let d = svg_path_with_hops(&badge.connector_path, &[]);
            let _ = writeln!(
                out,
                r#"<path d="{d}" fill="none" stroke="{INK}" stroke-width="{STROKE:.2}" stroke-linejoin="round" stroke-linecap="round"/>"#
            );
            if let (Some(&prev), Some(&end)) = (
                badge.connector_path.get(badge.connector_path.len() - 2),
                badge.connector_path.last(),
            ) {
                render_arrowhead(out, prev, end);
            }
            if let Some(ref lbl) = badge.line_label
                && !lbl.trim().is_empty()
            {
                let _ = writeln!(
                    out,
                    r#"<text x="{:.2}" y="{:.2}" fill="{INK}" font-family="{FONT}, {FONT_FALLBACK_SANS}" font-size="{LINE_FONT_SIZE:.2}" text-anchor="middle" dominant-baseline="central">{}</text>"#,
                    badge.label_center.x,
                    badge.label_center.y,
                    xml_escape(lbl)
                );
            }
        }

        // Horizontal flow-direction Off-Page Reference pentagon (`[A>` forward, `<B]` return).
        let p = &badge.pentagon;
        let poly = format!(
            "{:.2},{:.2} {:.2},{:.2} {:.2},{:.2} {:.2},{:.2} {:.2},{:.2}",
            p[0].x, p[0].y, p[1].x, p[1].y, p[2].x, p[2].y, p[3].x, p[3].y, p[4].x, p[4].y
        );
        let _ = writeln!(
            out,
            r#"<polygon points="{poly}" fill="{PAPER}" stroke="{INK}" stroke-width="{STROKE:.2}" stroke-linejoin="miter"/>"#
        );
        let _ = writeln!(
            out,
            r#"<text x="{:.2}" y="{:.2}" fill="{INK}" font-family="{FONT}, {FONT_FALLBACK_SANS}" font-size="{NUMBER_FONT_SIZE:.2}" font-weight="700" text-anchor="middle" dominant-baseline="central">{}</text>"#,
            badge.tag_center.x,
            badge.tag_center.y,
            xml_escape(&badge.tag)
        );
        let _ = writeln!(
            out,
            r#"<text x="{:.2}" y="{:.2}" fill="{INK}" font-family="{FONT}, {FONT_FALLBACK_SANS}" font-size="8.00" text-anchor="middle" dominant-baseline="central">{}</text>"#,
            badge.page_ref_center.x,
            badge.page_ref_center.y,
            xml_escape(&badge.page_ref)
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
