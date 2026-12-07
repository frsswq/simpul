//! Inline text editor overlay geometry: where the editor sits so its text matches the canvas.

use flow_core::{
    DOCUMENT_FONT_SIZE, FONT, Point, Rect, SUBPROCESS_BAR, StepKind, TEXT_SPACING,
    document_box_rect, estimate_line_label_box, line_label_center_with_offset,
};
use gpui::{
    Font, FontFeatures, FontStyle, FontWeight, SharedString, TextAlign, TextRun, Window, px, rgb,
};

use crate::canvas_geom::header_text_rects;

use super::super::state::{
    HorizontalGap, InlineEditTarget, compute_inline_editor_dimensions,
    compute_inline_editor_font_size,
};

/// Line height ratio of the painted header title and code (`paint_wrapped_text`).
const HEADER_LINE_RATIO: f32 = 1.18;

pub(super) struct InlineOverlaySpec {
    pub(super) rect: Rect,
    pub(super) font_family: String,
    pub(super) font_size: f32,
    pub(super) bold: bool,
    pub(super) align: TextAlign,
    pub(super) boxed: bool,
    pub(super) paper_pill: bool,
    /// Line height as a multiple of the font size (matches the canvas painter of that text).
    pub(super) line_ratio: f32,
    /// Draw a visible editing frame around the text box (header fields).
    pub(super) edit_frame: bool,
}

pub(super) fn measure_inline_editor_size(
    window: &Window,
    text: &str,
    spec: &InlineOverlaySpec,
    line_h: f32,
    weight: FontWeight,
    max_w: f32,
    max_h: f32,
) -> (f32, f32) {
    let sample = if text.is_empty() { " " } else { text };
    let font = Font {
        family: SharedString::from(spec.font_family.clone()),
        features: FontFeatures::default(),
        fallbacks: None,
        weight,
        style: FontStyle::Normal,
    };
    let run = TextRun {
        len: sample.len(),
        font,
        color: rgb(0x111111).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let wrap_limit = (max_w - 16.0).max(16.0);
    if let Ok(lines) = window.text_system().shape_text(
        SharedString::from(sample.to_owned()),
        px(spec.font_size),
        &[run],
        Some(px(wrap_limit)),
        None,
    ) {
        let mut widest = 0.0_f32;
        let mut total_h = 0.0_f32;
        for line in &lines {
            let sz = line.size(px(line_h));
            widest = widest.max(f32::from(sz.width));
            total_h += f32::from(sz.height);
        }
        compute_inline_editor_dimensions(widest, total_h, line_h, max_w, max_h)
    } else {
        let line_count = sample.split('\n').count().max(1) as f32;
        (max_w, (line_count * line_h + 12.0).min(max_h))
    }
}

pub(super) fn build_inline_overlay_spec(
    target: &InlineEditTarget,
    live: &flow_core::Flow,
    layout: &flow_core::ComputedLayout,
    camera: crate::camera::Camera,
) -> Option<InlineOverlaySpec> {
    let zoom = camera.zoom;
    match target {
        InlineEditTarget::Step(step_id) => {
            let step = live.steps.iter().find(|s| s.id == *step_id)?;
            let rect = layout.step_rect(step_id)?;
            let inset_world = match step.kind {
                StepKind::Decision => Rect::new(
                    rect.x + rect.width * 0.16,
                    rect.y + rect.height * 0.18,
                    rect.width * 0.68,
                    rect.height * 0.64,
                ),
                StepKind::Subprocess => Rect::new(
                    rect.x + rect.width * SUBPROCESS_BAR + 2.0,
                    rect.y + 2.0,
                    rect.width * (1.0 - 2.0 * SUBPROCESS_BAR) - 4.0,
                    rect.height - 4.0,
                ),
                _ => Rect::new(
                    rect.x + 2.0,
                    rect.y + 2.0,
                    (rect.width - 4.0).max(24.0),
                    (rect.height - 4.0).max(20.0),
                ),
            };
            Some(InlineOverlaySpec {
                rect: camera.world_rect_to_local(inset_world),
                font_family: step.effective_font().to_owned(),
                font_size: compute_inline_editor_font_size(step.effective_font_size(), zoom, 64.0),
                bold: step.effective_bold(),
                align: TextAlign::Center,
                boxed: false,
                paper_pill: false,
                line_ratio: 1.24,
                edit_frame: false,
            })
        }
        InlineEditTarget::StepDocument(step_id) => {
            let rect = layout.step_rect(step_id)?;
            let doc_text = live
                .steps
                .iter()
                .find(|s| s.id == *step_id)
                .and_then(|s| s.document.as_deref());
            let doc_rect = document_box_rect(rect, doc_text);
            let text_world = Rect::new(
                doc_rect.x + TEXT_SPACING,
                doc_rect.y + 2.0,
                (doc_rect.width - TEXT_SPACING * 2.0).max(24.0),
                (doc_rect.height * 0.84 - 4.0).max(20.0),
            );
            Some(InlineOverlaySpec {
                rect: camera.world_rect_to_local(text_world),
                font_family: FONT.to_owned(),
                font_size: compute_inline_editor_font_size(DOCUMENT_FONT_SIZE, zoom, 48.0),
                bold: false,
                align: if doc_text.is_some_and(|t| t.contains('\n')) {
                    TextAlign::Left
                } else {
                    TextAlign::Center
                },
                boxed: false,
                paper_pill: false,
                line_ratio: 1.24,
                edit_frame: false,
            })
        }
        InlineEditTarget::Lane(lane_id) => {
            let lane_box = layout.frame.lanes.iter().find(|l| l.id == *lane_id)?;
            let lane_model = live.lanes.iter().find(|l| l.id == *lane_id);
            let hdr = camera.world_rect_to_local(lane_box.header);
            let box_w = 180.0;
            let box_h = 38.0;
            let cx = hdr.x + hdr.width / 2.0;
            let cy = hdr.y + hdr.height / 2.0;
            Some(InlineOverlaySpec {
                rect: Rect::new(
                    (cx - box_w / 2.0).max(8.0),
                    (cy - box_h / 2.0).max(8.0),
                    box_w,
                    box_h,
                ),
                font_family: lane_model
                    .map_or_else(|| FONT.to_owned(), |l| l.effective_font().to_owned()),
                font_size: 13.0,
                bold: lane_model.is_none_or(flow_core::Lane::effective_bold),
                align: TextAlign::Center,
                boxed: true,
                paper_pill: false,
                line_ratio: 1.24,
                edit_frame: false,
            })
        }
        InlineEditTarget::Line(line_id) => {
            let idx = live.lines.iter().position(|l| l.id == *line_id)?;
            let line = &live.lines[idx];
            let path = layout.line_paths.get(idx)?;
            let sample = line.label.as_deref().unwrap_or("Yes");
            let (est_w, est_h) =
                estimate_line_label_box(sample, line.effective_font_size(), line.effective_bold());
            let anchor = line_label_center_with_offset(path, est_w, est_h, line.label_offset)?;
            let local = camera.world_to_local(anchor);
            let box_w = (120.0 * zoom).clamp(80.0, 220.0);
            let box_h = (26.0 * zoom).clamp(22.0, 44.0);
            Some(InlineOverlaySpec {
                rect: Rect::new(
                    (local.x - box_w / 2.0).max(8.0),
                    (local.y - box_h / 2.0).max(8.0),
                    box_w,
                    box_h,
                ),
                font_family: line.effective_font().to_owned(),
                font_size: compute_inline_editor_font_size(line.effective_font_size(), zoom, 48.0),
                bold: line.effective_bold(),
                align: TextAlign::Center,
                boxed: false,
                paper_pill: true,
                line_ratio: 1.24,
                edit_frame: false,
            })
        }
        InlineEditTarget::HeaderField(field_key) => {
            // Same rectangle, size, weight, alignment, and line height as the painted header text.
            let (title_world, code_world) = header_text_rects(&layout.frame);
            let is_code = field_key == "code";
            let (world, family, size, bold, align) = if is_code {
                (
                    code_world,
                    live.effective_code_font(),
                    live.effective_code_font_size(),
                    live.effective_code_bold(),
                    TextAlign::Right,
                )
            } else {
                (
                    title_world,
                    live.effective_title_font(),
                    live.effective_title_font_size(),
                    live.effective_title_bold(),
                    TextAlign::Center,
                )
            };
            Some(InlineOverlaySpec {
                rect: camera.world_rect_to_local(world),
                font_family: family.to_owned(),
                font_size: compute_inline_editor_font_size(size, zoom, 64.0),
                bold,
                align,
                boxed: false,
                paper_pill: false,
                line_ratio: HEADER_LINE_RATIO,
                edit_frame: true,
            })
        }
        InlineEditTarget::HorizontalGap(target) => {
            let first_lane = layout.lanes.first()?;
            let mid_x = match *target {
                HorizontalGap::LeftMargin => {
                    let left_x = first_lane.header.right();
                    let right_x = layout
                        .columns
                        .first()
                        .map_or(left_x + live.spacing.pad_left(), |c| c.x);
                    f64::midpoint(left_x, right_x)
                }
                HorizontalGap::Column(col) => {
                    let idx = usize::from(col);
                    let left_col = layout.columns.get(idx)?;
                    let right_col = layout.columns.get(idx + 1)?;
                    f64::midpoint(left_col.right(), right_col.x)
                }
                HorizontalGap::RightMargin => {
                    let right_x = first_lane.rect.right();
                    let left_x =
                        (right_x - live.spacing.margin_right()).max(first_lane.header.right());
                    f64::midpoint(left_x, right_x)
                }
            };
            let local = camera.world_to_local(Point::new(mid_x, first_lane.rect.y + 18.0));
            let box_w = 88.0;
            let box_h = 38.0;
            Some(InlineOverlaySpec {
                rect: Rect::new(
                    (local.x - box_w / 2.0).max(8.0),
                    (local.y - box_h / 2.0).max(8.0),
                    box_w,
                    box_h,
                ),
                font_family: crate::theme::UI_FONT_FAMILY.to_owned(),
                font_size: 13.0,
                bold: false,
                align: TextAlign::Center,
                boxed: true,
                paper_pill: false,
                line_ratio: 1.24,
                edit_frame: false,
            })
        }
        InlineEditTarget::SheetTab(_) => None,
    }
}
