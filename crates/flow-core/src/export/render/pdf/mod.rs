//! Pure-Rust vector PDF 1.4 page generator for `FlowPage` diagrams.
//!
//! Emits crisp vector shapes, connectors, semicircular crossing jump arcs, arrowheads,
//! vector logo polygons (or RGB image `XObject` streams for custom PNG logos), and selectable
//! `WinAnsiEncoding` text. Pages containing characters outside `WinAnsiEncoding` return
//! `None` so the caller falls back seamlessly to high-DPI `resvg` raster PDF rendering.

mod encoding;

use std::fmt::Write as _;

use crate::geometry::{
    ComputedLayout, Frame, document_box_rect, document_stack_back_rect, layout_flow,
    line_label_point, number_box_rect, shows_number,
};
use crate::header_layout::{compute_header_metrics, logo_fit_rect_scaled, logo_place_scaled};
use crate::hops::{HOP_RADIUS, Hop, line_hops};
use crate::model::{DocumentStyle, Flow, FlowLogo, Point, Rect, Step, StepKind};
use crate::pagination::{FlowPage, OffPageConnector, compute_opc_layouts, opc_gutters};
use crate::style::{
    ARROW_SIZE, DOCUMENT_FONT_SIZE, FRAME_STROKE, LANE_FONT, LANE_FONT_SIZE, LINE_FONT_SIZE,
    NUMBER_FONT_SIZE, PX_PER_INCH, STROKE, SUBPROCESS_BAR, TEXT_SPACING,
};
use crate::svg_path::path_polygons;
use crate::template::{Template, template_for};

use super::RenderError;
use super::svg::SHEET_MARGIN_PX;
pub(in crate::export::render) use encoding::PdfImageXObject;
use encoding::{
    PdfFont, decode_logo_pdf_image, encode_winansi_literal, estimate_text_width_pt,
    page_is_winansi, parse_hex_rgb, signum_zero,
};

const PDF_POINTS_PER_INCH: f64 = 72.0;
const PX_TO_PT: f64 = PDF_POINTS_PER_INCH / PX_PER_INCH;
const KAPPA: f64 = 0.552_284_75;

/// Rendered vector PDF page stream and page dimensions in PDF points (`72 pt/in`).
pub(in crate::export::render) struct VectorPdfPage {
    pub width_pt: f64,
    pub height_pt: f64,
    pub content_stream: Vec<u8>,
    pub logo_image: Option<PdfImageXObject>,
}

/// Attempt to render `page` as a crisp vector PDF content stream.
///
/// Returns `Ok(None)` when any string on the page cannot be encoded cleanly in PDF
/// `WinAnsiEncoding`, signaling the caller to fall back to high-DPI raster PDF rendering.
pub(in crate::export::render) fn try_render_vector_page(
    page: &FlowPage,
) -> Result<Option<VectorPdfPage>, RenderError> {
    let flow = &page.flow;
    let template = template_for(&flow.template);
    let page_badge = (page.total_pages > 1).then_some((page.page_number, page.total_pages));

    if !page_is_winansi(flow, template, &page.off_page_connectors, page_badge) {
        return Ok(None);
    }

    let layout = layout_flow(flow);
    let mut frame = layout.frame.clone();
    let (left_gutter, right_gutter) = opc_gutters(&page.off_page_connectors);
    if left_gutter > 0.0 || right_gutter > 0.0 {
        frame.width += left_gutter + right_gutter;
        frame.title.width = frame.width;
        frame.code.x = frame.width - frame.code.width;
        for lane in &mut frame.lanes {
            lane.rect.width = frame.width;
        }
    }

    let page_w_px = frame.width + SHEET_MARGIN_PX * 2.0;
    let page_h_px = frame.height + SHEET_MARGIN_PX * 2.0;
    let mut writer = PdfCanvas {
        page_h_px,
        x_offset_px: 0.0,
        stream: String::with_capacity(12 * 1024),
    };

    writer.set_fill_rgb(1.0, 1.0, 1.0);
    let _ = writeln!(
        writer.stream,
        "0 0 {:.2} {:.2} re f",
        page_w_px * PX_TO_PT,
        page_h_px * PX_TO_PT
    );

    let logo_image = render_frame(&mut writer, flow, &frame, template, page_badge)?;

    writer.x_offset_px = left_gutter;
    render_connectors(&mut writer, flow, &layout);
    for step in &flow.steps {
        if let Some(rect) = layout.step_rect(&step.id) {
            render_step(&mut writer, step, rect);
        }
    }
    writer.x_offset_px = 0.0;
    render_off_page_connectors(
        &mut writer,
        flow,
        &frame,
        &layout,
        &page.off_page_connectors,
        left_gutter,
    );

    Ok(Some(VectorPdfPage {
        width_pt: page_w_px * PX_TO_PT,
        height_pt: page_h_px * PX_TO_PT,
        content_stream: writer.stream.into_bytes(),
        logo_image,
    }))
}

struct PdfCanvas {
    page_h_px: f64,
    x_offset_px: f64,
    stream: String,
}

impl PdfCanvas {
    fn px_x(&self, x: f64) -> f64 {
        (x + self.x_offset_px + SHEET_MARGIN_PX) * PX_TO_PT
    }

    fn px_y(&self, y: f64) -> f64 {
        (self.page_h_px - (y + SHEET_MARGIN_PX)) * PX_TO_PT
    }

    fn move_to(&mut self, p: Point) {
        let _ = writeln!(self.stream, "{:.2} {:.2} m", self.px_x(p.x), self.px_y(p.y));
    }

    fn line_to(&mut self, p: Point) {
        let _ = writeln!(self.stream, "{:.2} {:.2} l", self.px_x(p.x), self.px_y(p.y));
    }

    fn curve_to(&mut self, c1: Point, c2: Point, end: Point) {
        let _ = writeln!(
            self.stream,
            "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c",
            self.px_x(c1.x),
            self.px_y(c1.y),
            self.px_x(c2.x),
            self.px_y(c2.y),
            self.px_x(end.x),
            self.px_y(end.y),
        );
    }

    fn set_fill_rgb(&mut self, r: f64, g: f64, b: f64) {
        let _ = writeln!(self.stream, "{r:.4} {g:.4} {b:.4} rg");
    }

    fn set_stroke_rgb(&mut self, r: f64, g: f64, b: f64) {
        let _ = writeln!(self.stream, "{r:.4} {g:.4} {b:.4} RG");
    }

    fn set_line_width(&mut self, width_px: f64) {
        let _ = writeln!(self.stream, "{:.3} w", width_px * PX_TO_PT);
    }

    fn rect_fill_stroke(
        &mut self,
        rect: Rect,
        fill_rgb: Option<(f64, f64, f64)>,
        stroke_rgb: Option<(f64, f64, f64)>,
        stroke_w: f64,
    ) {
        let x = self.px_x(rect.x);
        let y = self.px_y(rect.bottom());
        let w = rect.width * PX_TO_PT;
        let h = rect.height * PX_TO_PT;
        if let Some((r, g, b)) = fill_rgb {
            self.set_fill_rgb(r, g, b);
        }
        if let Some((r, g, b)) = stroke_rgb {
            self.set_stroke_rgb(r, g, b);
            self.set_line_width(stroke_w);
        }
        let op = match (fill_rgb.is_some(), stroke_rgb.is_some()) {
            (true, true) => "B",
            (true, false) => "f",
            (false, true) => "S",
            (false, false) => return,
        };
        let _ = writeln!(self.stream, "{x:.2} {y:.2} {w:.2} {h:.2} re {op}");
    }

    fn draw_text_centered(&mut self, cx: f64, cy: f64, text: &str, font: PdfFont, size_px: f64) {
        let Some(encoded) = encode_winansi_literal(text) else {
            return;
        };
        let size_pt = size_px * PX_TO_PT;
        let width_pt = estimate_text_width_pt(text, font, size_pt);
        let tx = self.px_x(cx) - width_pt / 2.0;
        let ty = self.px_y(cy) - size_pt * 0.34;
        self.set_fill_rgb(0.0, 0.0, 0.0);
        let _ = writeln!(
            self.stream,
            "BT /{} {size_pt:.2} Tf 1 0 0 1 {tx:.2} {ty:.2} Tm ({encoded}) Tj ET",
            font.resource_name()
        );
    }

    fn draw_text_right(&mut self, rx: f64, cy: f64, text: &str, font: PdfFont, size_px: f64) {
        let Some(encoded) = encode_winansi_literal(text) else {
            return;
        };
        let size_pt = size_px * PX_TO_PT;
        let width_pt = estimate_text_width_pt(text, font, size_pt);
        let tx = self.px_x(rx) - width_pt;
        let ty = self.px_y(cy) - size_pt * 0.34;
        self.set_fill_rgb(0.0, 0.0, 0.0);
        let _ = writeln!(
            self.stream,
            "BT /{} {size_pt:.2} Tf 1 0 0 1 {tx:.2} {ty:.2} Tm ({encoded}) Tj ET",
            font.resource_name()
        );
    }

    fn draw_text_vertical_ccw(
        &mut self,
        cx: f64,
        cy: f64,
        text: &str,
        font: PdfFont,
        size_px: f64,
    ) {
        let Some(encoded) = encode_winansi_literal(text) else {
            return;
        };
        let size_pt = size_px * PX_TO_PT;
        let width_pt = estimate_text_width_pt(text, font, size_pt);
        let tx = self.px_x(cx) + size_pt * 0.34;
        let ty = self.px_y(cy) - width_pt / 2.0;
        self.set_fill_rgb(0.0, 0.0, 0.0);
        let _ = writeln!(
            self.stream,
            "BT /{} {size_pt:.2} Tf 0 1 -1 0 {tx:.2} {ty:.2} Tm ({encoded}) Tj ET",
            font.resource_name()
        );
    }
}

fn render_frame(
    canvas: &mut PdfCanvas,
    flow: &Flow,
    frame: &Frame,
    template: &Template,
    page_badge: Option<(usize, usize)>,
) -> Result<Option<PdfImageXObject>, RenderError> {
    let frame_grey = (217.0 / 255.0, 217.0 / 255.0, 217.0 / 255.0);
    let divider_grey = (128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0);

    canvas.rect_fill_stroke(
        frame.title,
        Some((1.0, 1.0, 1.0)),
        Some(frame_grey),
        FRAME_STROKE,
    );
    canvas.rect_fill_stroke(frame.logo, None, Some(frame_grey), FRAME_STROKE);

    let mut logo_image = None;
    let logo_scale = flow.effective_logo_scale();
    match &flow.logo {
        None => {
            if let Some(logo) = template.logo {
                let mark = logo_place_scaled(frame.logo, &logo, logo_scale);
                let scale_x = mark.width / logo.width;
                let scale_y = mark.height / logo.height;
                let (r, g, b) = parse_hex_rgb(logo.color).unwrap_or((0.0, 0.23, 0.45));
                canvas.set_fill_rgb(r, g, b);
                for path_data in logo.paths {
                    if let Ok(polys) = path_polygons(path_data) {
                        for poly in polys {
                            if poly.len() < 3 {
                                continue;
                            }
                            for (idx, pt) in poly.iter().enumerate() {
                                let world =
                                    Point::new(mark.x + pt.x * scale_x, mark.y + pt.y * scale_y);
                                if idx == 0 {
                                    canvas.move_to(world);
                                } else {
                                    canvas.line_to(world);
                                }
                            }
                            canvas.stream.push_str("h f\n");
                        }
                    }
                }
            }
        }
        Some(FlowLogo::Hidden) => {}
        Some(FlowLogo::Png {
            width,
            height,
            data_base64,
        }) => {
            if let Some(img_obj) = decode_logo_pdf_image(data_base64)? {
                let mark = logo_fit_rect_scaled(
                    frame.logo,
                    f64::from(*width),
                    f64::from(*height),
                    logo_scale,
                );
                let lx = canvas.px_x(mark.x);
                let ly = canvas.px_y(mark.bottom());
                let lw = mark.width * PX_TO_PT;
                let lh = mark.height * PX_TO_PT;
                let _ = writeln!(
                    canvas.stream,
                    "q {lw:.2} 0 0 {lh:.2} {lx:.2} {ly:.2} cm /Logo0 Do Q"
                );
                logo_image = Some(img_obj);
            }
        }
    }

    let header_metrics = compute_header_metrics(flow, frame.width, page_badge);
    if !header_metrics.title_lines.is_empty() {
        let title_font =
            PdfFont::from_family(flow.effective_title_font(), flow.effective_title_bold());
        let title_size = flow.effective_title_font_size();
        let title_left = frame.logo.right() + 28.0;
        let title_right = (frame.code.x - 28.0).max(title_left + 120.0);
        let cx = f64::midpoint(title_left, title_right);
        let line_h = title_size * 1.25;
        let total_h = (header_metrics.title_lines.len() as f64) * line_h;
        let start_y = frame.title.y + (frame.title.height - total_h) / 2.0 + line_h / 2.0;
        for (idx, line) in header_metrics.title_lines.iter().enumerate() {
            canvas.draw_text_centered(
                cx,
                start_y + (idx as f64) * line_h,
                line,
                title_font,
                title_size,
            );
        }
    }

    if !header_metrics.code_lines.is_empty() {
        let code_font =
            PdfFont::from_family(flow.effective_code_font(), flow.effective_code_bold());
        let code_size = flow.effective_code_font_size();
        let rx = frame.code.right() - 16.0;
        let line_h = code_size * 1.25;
        let total_h = (header_metrics.code_lines.len() as f64) * line_h;
        let start_y = frame.code.y + (frame.code.height - total_h) / 2.0 + line_h / 2.0;
        for (idx, line) in header_metrics.code_lines.iter().enumerate() {
            canvas.draw_text_right(
                rx,
                start_y + (idx as f64) * line_h,
                line,
                code_font,
                code_size,
            );
        }
    }

    for (idx, lane) in frame.lanes.iter().enumerate() {
        canvas.rect_fill_stroke(
            lane.rect,
            Some((1.0, 1.0, 1.0)),
            Some(frame_grey),
            FRAME_STROKE,
        );
        canvas.rect_fill_stroke(
            lane.header,
            Some((1.0, 1.0, 1.0)),
            Some(frame_grey),
            FRAME_STROKE,
        );

        if !lane.name.is_empty() {
            let (family, size, bold) =
                flow.lanes
                    .get(idx)
                    .map_or((LANE_FONT, LANE_FONT_SIZE, true), |l| {
                        (
                            l.effective_font(),
                            l.effective_font_size(),
                            l.effective_bold(),
                        )
                    });
            canvas.draw_text_vertical_ccw(
                lane.header.x + lane.header.width / 2.0,
                lane.header.y + lane.header.height / 2.0,
                &lane.name,
                PdfFont::from_family(family, bold),
                size,
            );
        }

        canvas.stream.push_str("q\n");
        canvas.set_stroke_rgb(divider_grey.0, divider_grey.1, divider_grey.2);
        canvas.set_line_width(1.0);
        let _ = writeln!(
            canvas.stream,
            "[{:.2} {:.2}] 0 d",
            5.0 * PX_TO_PT,
            3.5 * PX_TO_PT
        );
        canvas.move_to(Point::new(lane.header.right(), lane.rect.y));
        canvas.line_to(Point::new(lane.rect.right(), lane.rect.y));
        canvas.stream.push_str("S Q\n");
    }

    Ok(logo_image)
}

fn render_connectors(canvas: &mut PdfCanvas, flow: &Flow, layout: &ComputedLayout) {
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
        stroke_polyline_with_hops(canvas, points, line_hop_list);

        if let (Some(&prev), Some(&tip)) = (points.get(points.len() - 2), points.last()) {
            stroke_arrowhead(canvas, prev, tip);
        }

        if let Some(ref label) = line.label
            && !label.trim().is_empty()
            && let Some(pt) = line_label_point(points)
        {
            let font = PdfFont::from_family(line.effective_font(), line.effective_bold());
            let font_size = line.effective_font_size();
            let est_w = (label.chars().count() as f64 * font_size * 0.56).max(20.0) + 8.0;
            let est_h = font_size + 4.0;
            canvas.rect_fill_stroke(
                Rect::new(pt.x - est_w / 2.0, pt.y - est_h / 2.0, est_w, est_h),
                Some((1.0, 1.0, 1.0)),
                None,
                0.0,
            );
            canvas.draw_text_centered(pt.x, pt.y, label, font, font_size);
        }
    }
}

fn stroke_polyline_with_hops(canvas: &mut PdfCanvas, points: &[Point], hops: &[Hop]) {
    canvas.stream.push_str("q 1 J 1 j\n");
    canvas.set_stroke_rgb(0.0, 0.0, 0.0);
    canvas.set_line_width(STROKE);
    for (idx, &pt) in points.iter().enumerate() {
        if idx == 0 {
            canvas.move_to(pt);
            continue;
        }
        let a = points[idx - 1];
        let dx = signum_zero(pt.x - a.x);
        let dy = signum_zero(pt.y - a.y);
        let (nx, ny) = if dy == 0.0 { (0.0, -1.0) } else { (1.0, 0.0) };

        for hop in hops.iter().filter(|item| item.segment == idx - 1) {
            let r = HOP_RADIUS;
            let k = r * KAPPA;
            let before = Point::new(hop.at.x - dx * r, hop.at.y - dy * r);
            let apex = Point::new(hop.at.x + nx * r, hop.at.y + ny * r);
            let after = Point::new(hop.at.x + dx * r, hop.at.y + dy * r);
            canvas.line_to(before);
            canvas.curve_to(
                Point::new(before.x + nx * k, before.y + ny * k),
                Point::new(apex.x - dx * k, apex.y - dy * k),
                apex,
            );
            canvas.curve_to(
                Point::new(apex.x + dx * k, apex.y + dy * k),
                Point::new(after.x + nx * k, after.y + ny * k),
                after,
            );
        }
        canvas.line_to(pt);
    }
    canvas.stream.push_str("S Q\n");
}

fn stroke_arrowhead(canvas: &mut PdfCanvas, prev: Point, tip: Point) {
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
    let left = Point::new(
        tip.x - ux * ARROW_SIZE + px * half_w,
        tip.y - uy * ARROW_SIZE + py * half_w,
    );
    let right = Point::new(
        tip.x - ux * ARROW_SIZE - px * half_w,
        tip.y - uy * ARROW_SIZE - py * half_w,
    );
    canvas.stream.push_str("q 1 J 1 j\n");
    canvas.set_stroke_rgb(0.0, 0.0, 0.0);
    canvas.set_line_width(STROKE);
    canvas.move_to(left);
    canvas.line_to(tip);
    canvas.line_to(right);
    canvas.stream.push_str("S Q\n");
}

fn render_step(canvas: &mut PdfCanvas, step: &Step, rect: Rect) {
    match step.kind {
        StepKind::Process => {
            canvas.rect_fill_stroke(rect, Some((1.0, 1.0, 1.0)), Some((0.0, 0.0, 0.0)), STROKE);
        }
        StepKind::Subprocess => {
            canvas.rect_fill_stroke(rect, Some((1.0, 1.0, 1.0)), Some((0.0, 0.0, 0.0)), STROKE);
            let inset = rect.width * SUBPROCESS_BAR;
            canvas.set_stroke_rgb(0.0, 0.0, 0.0);
            canvas.set_line_width(STROKE);
            canvas.move_to(Point::new(rect.x + inset, rect.y));
            canvas.line_to(Point::new(rect.x + inset, rect.bottom()));
            canvas.move_to(Point::new(rect.right() - inset, rect.y));
            canvas.line_to(Point::new(rect.right() - inset, rect.bottom()));
            canvas.stream.push_str("S\n");
        }
        StepKind::Decision => {
            let cx = rect.x + rect.width / 2.0;
            let cy = rect.y + rect.height / 2.0;
            canvas.set_fill_rgb(1.0, 1.0, 1.0);
            canvas.set_stroke_rgb(0.0, 0.0, 0.0);
            canvas.set_line_width(STROKE);
            canvas.move_to(Point::new(cx, rect.y));
            canvas.line_to(Point::new(rect.right(), cy));
            canvas.line_to(Point::new(cx, rect.bottom()));
            canvas.line_to(Point::new(rect.x, cy));
            canvas.stream.push_str("h B\n");
        }
        StepKind::Start | StepKind::End => {
            draw_rounded_pill(canvas, rect);
        }
    }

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
        draw_wrapped_text(
            canvas,
            text_rect,
            &step.text,
            PdfFont::from_family(step.effective_font(), step.effective_bold()),
            step.effective_font_size(),
        );
    }

    if shows_number(step) {
        let nb = number_box_rect(rect);
        canvas.rect_fill_stroke(nb, Some((1.0, 1.0, 1.0)), Some((0.0, 0.0, 0.0)), STROKE);
        canvas.draw_text_centered(
            nb.x + nb.width / 2.0,
            nb.y + nb.height / 2.0,
            &step.number,
            PdfFont::SansBold,
            NUMBER_FONT_SIZE,
        );
    }

    if step.kind.allows_document()
        && let Some(ref doc_text) = step.document
    {
        if step.document_style == DocumentStyle::Multiple {
            draw_document_shape(canvas, document_stack_back_rect(rect));
        }
        let doc = document_box_rect(rect);
        draw_document_shape(canvas, doc);
        let text_rect = Rect::new(
            doc.x + TEXT_SPACING,
            doc.y + 2.0,
            (doc.width - TEXT_SPACING * 2.0).max(16.0),
            (doc.height - 11.0).max(12.0),
        );
        draw_wrapped_text(
            canvas,
            text_rect,
            doc_text,
            PdfFont::Sans,
            DOCUMENT_FONT_SIZE,
        );
    }
}

fn draw_rounded_pill(canvas: &mut PdfCanvas, rect: Rect) {
    let r = (rect.height / 2.0).min(rect.width / 2.0);
    let k = r * KAPPA;
    let (x0, x1, x2, x3) = (rect.x, rect.x + r, rect.right() - r, rect.right());
    let (y0, y1, y2, y3) = (rect.y, rect.y + r, rect.bottom() - r, rect.bottom());

    canvas.set_fill_rgb(1.0, 1.0, 1.0);
    canvas.set_stroke_rgb(0.0, 0.0, 0.0);
    canvas.set_line_width(STROKE);
    canvas.move_to(Point::new(x1, y0));
    canvas.line_to(Point::new(x2, y0));
    canvas.curve_to(
        Point::new(x2 + k, y0),
        Point::new(x3, y1 - k),
        Point::new(x3, y1),
    );
    canvas.line_to(Point::new(x3, y2));
    canvas.curve_to(
        Point::new(x3, y2 + k),
        Point::new(x2 + k, y3),
        Point::new(x2, y3),
    );
    canvas.line_to(Point::new(x1, y3));
    canvas.curve_to(
        Point::new(x1 - k, y3),
        Point::new(x0, y2 + k),
        Point::new(x0, y2),
    );
    canvas.line_to(Point::new(x0, y1));
    canvas.curve_to(
        Point::new(x0, y1 - k),
        Point::new(x1 - k, y0),
        Point::new(x1, y0),
    );
    canvas.stream.push_str("h B\n");
}

fn draw_document_shape(canvas: &mut PdfCanvas, doc: Rect) {
    let base = doc.y + doc.height * 0.85;
    let bulge = doc.height * 0.12;

    let p0 = Point::new(doc.right(), base);
    let q1 = Point::new(doc.x + doc.width * 0.75, base - bulge * 2.0);
    let p1 = Point::new(doc.x + doc.width * 0.5, base);
    let q2 = Point::new(doc.x + doc.width * 0.25, base + bulge * 2.0);
    let p2 = Point::new(doc.x, base);
    let (c1a, c1b) = quad_to_cubic(p0, q1, p1);
    let (c2a, c2b) = quad_to_cubic(p1, q2, p2);

    canvas.stream.push_str("q 1 j\n");
    canvas.set_fill_rgb(1.0, 1.0, 1.0);
    canvas.set_stroke_rgb(0.0, 0.0, 0.0);
    canvas.set_line_width(STROKE);
    canvas.move_to(Point::new(doc.x, doc.y));
    canvas.line_to(Point::new(doc.right(), doc.y));
    canvas.line_to(p0);
    canvas.curve_to(c1a, c1b, p1);
    canvas.curve_to(c2a, c2b, p2);
    canvas.stream.push_str("h B Q\n");
}

fn quad_to_cubic(p0: Point, q: Point, p2: Point) -> (Point, Point) {
    let c1 = Point::new(
        p0.x + (2.0 / 3.0) * (q.x - p0.x),
        p0.y + (2.0 / 3.0) * (q.y - p0.y),
    );
    let c2 = Point::new(
        p2.x + (2.0 / 3.0) * (q.x - p2.x),
        p2.y + (2.0 / 3.0) * (q.y - p2.y),
    );
    (c1, c2)
}

fn draw_wrapped_text(canvas: &mut PdfCanvas, rect: Rect, text: &str, font: PdfFont, size_px: f64) {
    let max_chars = ((rect.width / (size_px * 0.52)).floor() as usize).max(4);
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

    let line_height = size_px * 1.25;
    let total_h = (lines.len() as f64 - 1.0) * line_height;
    let start_y = rect.y + rect.height / 2.0 - total_h / 2.0;
    let cx = rect.x + rect.width / 2.0;

    for (idx, line) in lines.iter().enumerate() {
        if !line.is_empty() {
            canvas.draw_text_centered(
                cx,
                start_y + (idx as f64) * line_height,
                line,
                font,
                size_px,
            );
        }
    }
}

fn render_off_page_connectors(
    canvas: &mut PdfCanvas,
    flow: &Flow,
    frame: &Frame,
    layout: &ComputedLayout,
    off_page: &[OffPageConnector],
    left_gutter: f64,
) {
    let badges = compute_opc_layouts(flow, layout, off_page, frame.width, left_gutter);
    for badge in &badges {
        if badge.connector_path.len() >= 2 {
            stroke_polyline_with_hops(canvas, &badge.connector_path, &[]);
            if let (Some(&prev), Some(&end)) = (
                badge.connector_path.get(badge.connector_path.len() - 2),
                badge.connector_path.last(),
            ) {
                stroke_arrowhead(canvas, prev, end);
            }
            if let Some(ref lbl) = badge.line_label
                && !lbl.trim().is_empty()
            {
                canvas.draw_text_centered(
                    badge.label_center.x,
                    badge.label_center.y,
                    lbl,
                    PdfFont::Sans,
                    LINE_FONT_SIZE,
                );
            }
        }

        let p = &badge.pentagon;
        canvas.set_fill_rgb(1.0, 1.0, 1.0);
        canvas.set_stroke_rgb(0.0, 0.0, 0.0);
        canvas.set_line_width(STROKE);
        canvas.move_to(p[0]);
        for &pt in &p[1..] {
            canvas.line_to(pt);
        }
        canvas.stream.push_str("h B\n");
        canvas.draw_text_centered(
            badge.tag_center.x,
            badge.tag_center.y,
            &badge.tag,
            PdfFont::SansBold,
            NUMBER_FONT_SIZE,
        );
        canvas.draw_text_centered(
            badge.page_ref_center.x,
            badge.page_ref_center.y,
            &badge.page_ref,
            PdfFont::Sans,
            8.0,
        );
    }
}
