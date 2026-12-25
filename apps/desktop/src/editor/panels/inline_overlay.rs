//! Inline text editor overlay geometry: positions the live `TextEdit` box directly over
//! painted canvas text for steps, documents, swimlane headers, connector labels, and header fields.

use flow_core::{
    DOCUMENT_FONT_SIZE, FONT, Point, Rect, SUBPROCESS_BAR, StepKind, TEXT_SPACING,
    document_box_rect, estimate_line_label_box, line_label_center_with_offset,
};
use rune::Align;

use super::super::state::{HorizontalGap, InlineEditTarget, compute_inline_editor_font_size};
use crate::canvas_geom::header_text_rects;

const HEADER_LINE_RATIO: f32 = 1.18;

pub(super) struct InlineOverlaySpec {
    pub rect: Rect,
    pub font_family: String,
    pub font_size: f32,
    pub bold: bool,
    pub align: Align,
    pub boxed: bool,
    pub paper_pill: bool,
    pub line_ratio: f32,
    pub edit_frame: bool,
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
                align: Align::Center,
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
                    Align::Start
                } else {
                    Align::Center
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
                align: Align::Center,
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
                align: Align::Center,
                boxed: true,
                paper_pill: true,
                line_ratio: 1.18,
                edit_frame: false,
            })
        }
        InlineEditTarget::HeaderField(field_key) => {
            let (title_world, code_world) = header_text_rects(&layout.frame);
            if field_key == "title" {
                Some(InlineOverlaySpec {
                    rect: camera.world_rect_to_local(title_world),
                    font_family: live.effective_title_font().to_owned(),
                    font_size: compute_inline_editor_font_size(
                        live.effective_title_font_size(),
                        zoom,
                        72.0,
                    ),
                    bold: live.effective_title_bold(),
                    align: Align::Center,
                    boxed: false,
                    paper_pill: false,
                    line_ratio: HEADER_LINE_RATIO,
                    edit_frame: true,
                })
            } else {
                Some(InlineOverlaySpec {
                    rect: camera.world_rect_to_local(code_world),
                    font_family: live.effective_code_font().to_owned(),
                    font_size: compute_inline_editor_font_size(
                        live.effective_code_font_size(),
                        zoom,
                        72.0,
                    ),
                    bold: live.effective_code_bold(),
                    align: Align::End,
                    boxed: false,
                    paper_pill: false,
                    line_ratio: HEADER_LINE_RATIO,
                    edit_frame: true,
                })
            }
        }
        InlineEditTarget::HorizontalGap(gap) => {
            let first_lane = layout.lanes.first()?;
            let mid_x = match gap {
                HorizontalGap::LeftMargin => {
                    let left = first_lane.header.right();
                    let right = layout.columns.first().map_or(left + 40.0, |c| c.x);
                    f64::midpoint(left, right)
                }
                HorizontalGap::Column(c) => {
                    let i = usize::from(*c);
                    let l = layout.columns.get(i)?;
                    let r = layout.columns.get(i + 1)?;
                    f64::midpoint(l.right(), r.x)
                }
                HorizontalGap::RightMargin => {
                    first_lane.rect.right() - live.spacing.margin_right() * 0.5
                }
            };
            let local = camera.world_to_local(Point::new(mid_x, first_lane.rect.y + 18.0));
            Some(InlineOverlaySpec {
                rect: Rect::new(
                    (local.x - 36.0).max(8.0),
                    (local.y - 14.0).max(8.0),
                    72.0,
                    28.0,
                ),
                font_family: FONT.to_owned(),
                font_size: 12.0,
                bold: true,
                align: Align::Center,
                boxed: true,
                paper_pill: true,
                line_ratio: 1.2,
                edit_frame: false,
            })
        }
        InlineEditTarget::SheetTab(_) => None,
    }
}
