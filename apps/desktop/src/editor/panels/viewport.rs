//! Custom GPUI canvas viewport, swimlane overlay state assembly, and inline text editor.

use std::collections::HashSet;
use std::time::Instant;

use flow_core::{
    DOCUMENT_FONT_SIZE, FONT, Point, Rect, SUBPROCESS_BAR, StepKind, TEXT_SPACING,
    document_box_rect, line_label_point, set_line_via, set_row_gap, set_step_row_span,
    step_at_slot, step_toward,
};
use gpui::{
    Context, Font, FontFeatures, FontStyle, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, TextAlign, TextRun, Window, canvas, div, px, rgb,
};
use gpui_component::Sizable as _;
use gpui_component::input::Textarea;
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::pointer::mode_cursor;
use super::super::state::{
    EditorMode, HeaderSelection, HorizontalGap, HoveredGap, InlineEditTarget, PageViewMode,
    compute_inline_editor_dimensions, compute_inline_editor_font_size,
};
use crate::canvas_geom::GridDropTarget;
use crate::paint::{CanvasPaintState, GapIndicator, LogoImageCache, SlotDropPreview, paint_canvas};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, CARD, RADIUS_SM, RING, SPACE_1, SPACE_2, TYPE_LABEL,
    shadow_popover,
};

/// Per-window bounded GPU texture cache slot stored in `FlowchartEditor::slots`.
static LOGO_CACHE_SLOT: Slot<LogoImageCache> = Slot::new();

impl FlowchartEditor {
    pub(in crate::editor) fn render_canvas_viewport(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let logo_cache = self.slots.update(&LOGO_CACHE_SLOT, |cache| cache.clone());
        let (mut live, off_page_connectors, mut page_break_cols, page_banner) =
            self.active_page_info();
        if let EditorMode::DraggingPageBreak {
            original_col,
            target_col,
        } = self.mode
        {
            page_break_cols.retain(|&c| c != original_col);
            page_break_cols.push(target_col);
            page_break_cols.sort_unstable();
            page_break_cols.dedup();
        }
        let mut is_live_preview = false;
        if let EditorMode::DraggingLineSegment {
            ref line_id,
            ref preview_via,
            moved: true,
            ..
        } = self.mode
        {
            live = set_line_via(&live, line_id, preview_via.clone());
            is_live_preview = true;
        }
        if let EditorMode::ResizingColumnGap {
            target,
            current_gap,
            ..
        } = self.mode
        {
            live = Self::apply_horizontal_gap_to_flow(&live, target, Some(current_gap));
            is_live_preview = true;
        }
        if let EditorMode::ResizingRowGap {
            ref lane_id,
            track,
            current_gap,
            ..
        } = self.mode
        {
            live = set_row_gap(&live, lane_id, track, Some(current_gap));
            is_live_preview = true;
        }
        if let EditorMode::ResizingStepSpan {
            ref step_id,
            ref start_lane,
            start_track,
            ref end_lane,
            end_track,
            moved: true,
            ..
        } = self.mode
        {
            live = set_step_row_span(&live, step_id, start_lane, start_track, end_lane, end_track);
            is_live_preview = true;
        }
        let cached = self.cached_displayed_layout(&live, is_live_preview);
        let layout = &*cached.layout;
        let is_page_preview = self.page_view_mode() != PageViewMode::All;
        let camera = self.camera;
        let selection = self.selection.clone();
        let selected_lane = self.selected_lane.clone();
        let editing_step = self.mode.editing_step_id().map(str::to_owned);
        let editing_document = self.mode.editing_document_step_id().map(str::to_owned);
        let editing_lane = self.mode.editing_lane_id().map(str::to_owned);
        let editing_field = self.mode.editing_field().map(str::to_owned);
        let selected_header_field = self.selected_header().map(|h| match h {
            HeaderSelection::Title => "title",
            HeaderSelection::Code => "code",
        });
        let doc_drop_target = match &self.mode {
            EditorMode::DraggingPaletteDocument {
                target_step: Some(id),
                dragged: true,
                ..
            } => Some(id.clone()),
            _ => None,
        };
        let horizontal_gap_indicator =
            |target: HorizontalGap, gap_px: u16, active: bool| match target {
                HorizontalGap::LeftMargin => GapIndicator::LeftMargin { gap_px, active },
                HorizontalGap::Column(col) => GapIndicator::Column {
                    col,
                    gap_px,
                    active,
                },
                HorizontalGap::RightMargin => GapIndicator::RightMargin { gap_px, active },
            };
        let gap_indicator = match &self.mode {
            EditorMode::ResizingColumnGap {
                target,
                current_gap,
                ..
            } => Some(horizontal_gap_indicator(*target, *current_gap, true)),
            EditorMode::InlineEditing {
                target: InlineEditTarget::HorizontalGap(target),
            } => Some(horizontal_gap_indicator(
                *target,
                Self::effective_horizontal_gap(&live, *target),
                true,
            )),
            EditorMode::ResizingRowGap {
                lane_id,
                track,
                is_lane_bottom,
                current_gap,
                ..
            } => Some(GapIndicator::Row {
                lane_id: lane_id.clone(),
                track: *track,
                is_lane_bottom: *is_lane_bottom,
                gap_px: *current_gap,
                active: true,
            }),
            EditorMode::Idle => self.hovered_gap().map(|hg| match hg {
                HoveredGap::Horizontal(target) => horizontal_gap_indicator(
                    target,
                    Self::effective_horizontal_gap(&live, target),
                    false,
                ),
                HoveredGap::Row {
                    lane_id,
                    track,
                    is_lane_bottom,
                } => GapIndicator::Row {
                    gap_px: live.spacing.effective_row_gap_px(&lane_id, track),
                    lane_id,
                    track,
                    is_lane_bottom,
                    active: false,
                },
            }),
            _ => None,
        };
        let hovered_step = self.hover.step_id().map(str::to_owned);
        let hovered_arrow = self.hover.arrow().map(|(id, side)| (id.to_owned(), side));
        let autoconnect_target = hovered_arrow
            .as_ref()
            .and_then(|(step_id, side)| step_toward(&live, step_id, *side).map(|s| s.id.clone()));
        let connect_source_step = match &self.mode {
            EditorMode::ConnectingFromStep { from_step } => Some(from_step.clone()),
            _ => None,
        };
        let connection_preview = self.build_connection_preview(&live, layout);

        // Swimlane container highlight on the owning/target lane(s) of selected or dragged shapes.
        let mut active_container_lanes = HashSet::new();
        let mut dragging_over_lane = false;
        match &self.mode {
            EditorMode::MovingSteps {
                target,
                moved: true,
                ..
            }
            | EditorMode::DraggingPaletteShape {
                target: Some(target),
                dragged: true,
                ..
            } => {
                dragging_over_lane = true;
                active_container_lanes.insert(target.lane_id().to_owned());
            }
            _ => {
                for step in &live.steps {
                    if selection.contains(&step.id) {
                        active_container_lanes.insert(step.lane.clone());
                    }
                }
            }
        }

        // Orange horizontal insertion seam while reordering or inserting a swimlane.
        let lane_insert_index = match &self.mode {
            EditorMode::ReorderingLane {
                lane_id,
                target_index,
                moved: true,
                ..
            } => {
                let from_idx = live
                    .lanes
                    .iter()
                    .position(|l| l.id == *lane_id)
                    .unwrap_or(0);
                let seam = if *target_index > from_idx {
                    *target_index + 1
                } else {
                    *target_index
                };
                Some(seam.min(live.lanes.len()))
            }
            EditorMode::DraggingPaletteLane {
                insert_index: Some(idx),
                dragged: true,
                ..
            } => Some(*idx),
            _ => None,
        };

        let slot_drop_preview = match &self.mode {
            EditorMode::MovingSteps {
                anchor_id,
                step_ids,
                start_slot,
                target,
                moved: true,
            } if *target != GridDropTarget::Cell(start_slot.clone()) => {
                let shape_kind = live
                    .steps
                    .iter()
                    .find(|s| s.id == *anchor_id)
                    .map_or(StepKind::Process, |s| s.kind);
                let is_swap = step_ids.len() <= 1
                    && matches!(
                        target,
                        GridDropTarget::Cell(slot)
                            if step_at_slot(&live, slot).is_some_and(|other| other.id != *anchor_id)
                    );
                Some(SlotDropPreview {
                    target: target.clone(),
                    shape_kind,
                    is_swap,
                })
            }
            EditorMode::DraggingPaletteShape {
                kind,
                target: Some(target),
                dragged: true,
                ..
            } => {
                let effective = match target {
                    GridDropTarget::Cell(slot) if step_at_slot(&live, slot).is_some() => {
                        GridDropTarget::InsertColumn {
                            lane: slot.lane.clone(),
                            track: slot.track,
                            col: slot.col,
                        }
                    }
                    other => other.clone(),
                };
                Some(SlotDropPreview {
                    target: effective,
                    shape_kind: *kind,
                    is_swap: false,
                })
            }
            _ => None,
        };

        let marquee_world = match &self.mode {
            EditorMode::MarqueeSelect {
                start_world,
                current_world,
                ..
            } => Some(Rect::new(
                start_world.x.min(current_world.x),
                start_world.y.min(current_world.y),
                (start_world.x - current_world.x).abs(),
                (start_world.y - current_world.y).abs(),
            )),
            _ => None,
        };

        let show_minimap = self.show_minimap();
        let show_grid = self.show_grid();
        let hovered_logo = self.hovered_logo();
        let perf_handle = self.perf_handle();
        let view_entity = cx.entity().downgrade();
        let hover_cursor = self.hover_cursor();
        let drag_cursor = mode_cursor(&self.mode);
        let selection = if is_page_preview {
            HashSet::new()
        } else {
            selection
        };
        let hovered_step = if is_page_preview { None } else { hovered_step };
        let hovered_arrow = if is_page_preview { None } else { hovered_arrow };

        let inline_overlay = self
            .mode
            .editing_target()
            .and_then(|target| build_inline_overlay_spec(target, &live, layout, camera));

        div()
            .id("flowchart-canvas-viewport")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .cursor(hover_cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_canvas_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_canvas_mouse_down))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.open_context_menu(event.position, window, cx);
                }),
            )
            .on_scroll(cx.listener(Self::on_canvas_scroll_wheel))
            .child(
                canvas(
                    move |bounds, _window, cx| {
                        let _ = view_entity.update(cx, |this, _cx| {
                            this.canvas_bounds = bounds;
                            if this.needs_initial_fit
                                && f64::from(bounds.size.width) > 40.0
                                && f64::from(bounds.size.height) > 40.0
                            {
                                this.needs_initial_fit = false;
                                this.fit_view();
                            }
                        });
                        bounds
                    },
                    move |bounds, _, window, cx| {
                        if let Some(style) = drag_cursor {
                            window.set_window_cursor_style(style);
                        }
                        let paint_state = CanvasPaintState {
                            flow: &live,
                            layout: &cached.layout,
                            hops: &cached.hops,
                            logo_cache: &logo_cache,
                            camera,
                            selection: &selection,
                            selected_lane: selected_lane.as_deref(),
                            active_container_lanes: &active_container_lanes,
                            dragging_over_lane,
                            lane_insert_index,
                            editing_step: editing_step.as_deref(),
                            editing_document: editing_document.as_deref(),
                            editing_lane: editing_lane.as_deref(),
                            editing_field: editing_field.as_deref(),
                            selected_header_field,
                            hovered_logo,
                            doc_drop_target: doc_drop_target.as_deref(),
                            gap_indicator: gap_indicator.clone(),
                            hovered_step: hovered_step.as_deref(),
                            hovered_arrow: hovered_arrow
                                .as_ref()
                                .map(|(id, side)| (id.as_str(), *side)),
                            autoconnect_target: autoconnect_target.as_deref(),
                            connect_source_step: connect_source_step.as_deref(),
                            connection_preview: connection_preview.clone(),
                            marquee_world,
                            slot_drop_preview: slot_drop_preview.clone(),
                            page_break_cols: &page_break_cols,
                            off_page_connectors: &off_page_connectors,
                            show_minimap,
                            show_grid,
                        };
                        let paint_start = Instant::now();
                        paint_canvas(bounds, &paint_state, window, cx);
                        if let Some(perf) = perf_handle.as_ref() {
                            perf.record_paint(paint_start.elapsed().as_secs_f64() * 1000.0);
                        }
                    },
                )
                .size_full(),
            )
            .children(page_banner.map(|label| {
                div()
                    .id("page-preview-banner")
                    .absolute()
                    .top(px(10.0))
                    .right(px(14.0))
                    .px(px(SPACE_2))
                    .py(px(SPACE_1))
                    .rounded(px(RADIUS_SM))
                    .bg(rgb(ACCENT))
                    .border_1()
                    .border_color(rgb(ACCENT_BORDER))
                    .shadow(shadow_popover())
                    .cursor_pointer()
                    .text_size(px(TYPE_LABEL.size))
                    .line_height(px(TYPE_LABEL.line_height))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(ACCENT_FOREGROUND))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_page_view(PageViewMode::All, cx);
                    }))
                    .child(label)
            }))
            .children(inline_overlay.map(|spec| {
                let editor_val = self.inline_editor.read(cx).value();
                let line_h = (spec.font_size * 1.24).max(11.0);
                let weight = if spec.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                };
                let mut editor = Textarea::new(&self.inline_editor)
                    .xsmall()
                    .appearance(false)
                    .font_family(spec.font_family.clone())
                    .text_size(px(spec.font_size))
                    .line_height(px(line_h))
                    .font_weight(weight)
                    .text_color(rgb(0x111111));
                editor = match spec.align {
                    TextAlign::Center => editor.text_center(),
                    TextAlign::Right => editor.text_right(),
                    TextAlign::Left => editor.text_left(),
                };
                if spec.boxed {
                    let pad = f64::from(SPACE_1);
                    div()
                        .absolute()
                        .left(px((spec.rect.x + pad) as f32))
                        .top(px((spec.rect.y + pad) as f32))
                        .w(px((spec.rect.width - pad * 2.0).max(80.0) as f32))
                        .h(px((spec.rect.height - pad * 2.0).max(34.0) as f32))
                        .bg(rgb(CARD))
                        .rounded(px(RADIUS_SM))
                        .border_2()
                        .border_color(rgb(RING))
                        .shadow(shadow_popover())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(editor.w_full().h_full())
                } else {
                    // `Textarea` paints its text buffer left-aligned inside its own width, so
                    // size it snugly to the shaped text width and let the flex shell position it
                    // centered/right-aligned to match the painted canvas text 1:1.
                    let max_w = spec.rect.width.max(32.0) as f32;
                    let max_h = spec.rect.height.max(f64::from(line_h) + 8.0) as f32;
                    let (content_w, content_h) = measure_inline_editor_size(
                        window,
                        &editor_val,
                        &spec,
                        line_h,
                        weight,
                        max_w,
                        max_h,
                    );
                    let mut shell = div()
                        .absolute()
                        .left(px(spec.rect.x as f32))
                        .top(px(spec.rect.y as f32))
                        .w(px(max_w))
                        .h(px(max_h))
                        .flex()
                        .items_center()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        });
                    shell = match spec.align {
                        TextAlign::Center => shell.justify_center(),
                        TextAlign::Right => shell.justify_end(),
                        TextAlign::Left => shell.justify_start(),
                    };
                    if spec.paper_pill {
                        shell = shell.bg(rgb(CARD)).rounded(px(2.0));
                    }
                    shell.child(editor.p_0().w(px(content_w)).h(px(content_h)))
                }
            }))
    }
}

struct InlineOverlaySpec {
    rect: Rect,
    font_family: String,
    font_size: f32,
    bold: bool,
    align: TextAlign,
    boxed: bool,
    paper_pill: bool,
}

fn measure_inline_editor_size(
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

fn build_inline_overlay_spec(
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
            })
        }
        InlineEditTarget::Line(line_id) => {
            let idx = live.lines.iter().position(|l| l.id == *line_id)?;
            let line = &live.lines[idx];
            let anchor = line_label_point(layout.line_paths.get(idx)?)?;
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
            })
        }
        InlineEditTarget::HeaderField(field_key) => {
            if field_key == "code" {
                let code_world = Rect::new(
                    layout.frame.code.x - 18.0,
                    layout.frame.code.y + 2.0,
                    (layout.frame.code.width + 6.0).max(80.0),
                    (layout.frame.code.height - 4.0).max(24.0),
                );
                Some(InlineOverlaySpec {
                    rect: camera.world_rect_to_local(code_world),
                    font_family: live.effective_code_font().to_owned(),
                    font_size: compute_inline_editor_font_size(
                        live.effective_code_font_size(),
                        zoom,
                        64.0,
                    ),
                    bold: live.effective_code_bold(),
                    align: TextAlign::Right,
                    boxed: false,
                    paper_pill: false,
                })
            } else {
                let title_world = Rect::new(
                    layout.frame.logo.right() + 24.0,
                    layout.frame.title.y + 4.0,
                    (layout.frame.code.x - layout.frame.logo.right() - 48.0).max(140.0),
                    (layout.frame.title.height - 8.0).max(28.0),
                );
                Some(InlineOverlaySpec {
                    rect: camera.world_rect_to_local(title_world),
                    font_family: live.effective_title_font().to_owned(),
                    font_size: compute_inline_editor_font_size(
                        live.effective_title_font_size(),
                        zoom,
                        64.0,
                    ),
                    bold: live.effective_title_bold(),
                    align: TextAlign::Center,
                    boxed: false,
                    paper_pill: false,
                })
            }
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
            })
        }
        InlineEditTarget::SheetTab(_) => None,
    }
}
