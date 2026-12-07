//! Custom GPUI canvas viewport, swimlane overlay state assembly, and inline text editor.

use std::collections::HashSet;
use std::time::Instant;

use flow_core::{
    Rect, StepKind, set_line_label_offset, set_line_via, set_row_gap, set_step_row_span,
    step_at_slot, step_toward,
};
use gpui::{
    Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, TextAlign, Window, canvas,
    div, px, rgb,
};
use gpui_component::Sizable as _;
use gpui_component::input::Textarea;
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::pointer::mode_cursor;
use super::super::state::{
    EditorMode, HeaderSelection, HorizontalGap, HoveredGap, InlineEditTarget, PageViewMode,
};
use super::inline_overlay::{build_inline_overlay_spec, measure_inline_editor_size};
use crate::canvas_geom::GridDropTarget;
use crate::paint::{CanvasPaintState, GapIndicator, LogoImageCache, SlotDropPreview, paint_canvas};
use crate::theme::{
    CARD, DESTRUCTIVE, HOVER, MUTED_FOREGROUND, RADIUS_SM, RING, SPACE_1, SPACE_2, SPACE_3,
    TYPE_CONTROL, shadow_popover,
};

/// Per-window bounded GPU texture cache slot stored in `FlowchartEditor::slots`.
static LOGO_CACHE_SLOT: Slot<LogoImageCache> = Slot::new();

/// Measured inner padding of `Textarea::xsmall()` around its text: a small left inset, a wide
/// right inset (scrollbar gutter), and no top inset. The snug editor size reserves 30 px across
/// and 16 px down, so the text sits left and high unless the editor is shifted to compensate.
const TEXTAREA_PAD_LEFT: f32 = 4.0;
const TEXTAREA_PAD_RIGHT: f32 = 26.0;
const TEXTAREA_PAD_TOP: f32 = 0.0;
/// Vertical space the snug editor size reserves around the text (see `compute_inline_editor_dimensions`).
const TEXTAREA_RESERVED_Y: f32 = 16.0;
/// Distance from the text box to the outside of the visible editing frame (border + padding).
const EDIT_FRAME_OUTSET: f32 = 4.0;

impl FlowchartEditor {
    pub(in crate::editor) fn render_canvas_viewport(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let logo_cache = self.slots.update(&LOGO_CACHE_SLOT, |cache| cache.clone());
        let (mut live, off_page_connectors, mut page_break_cols) = self.active_page_info();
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
        let mut dragging_line_label: Option<String> = None;
        if let EditorMode::DraggingLineLabel {
            ref line_id,
            current_offset,
            moved,
            ..
        } = self.mode
        {
            if moved {
                let next_offset =
                    (current_offset.x != 0 || current_offset.y != 0).then_some(current_offset);
                live = set_line_label_offset(&live, line_id, next_offset);
            }
            dragging_line_label = Some(line_id.clone());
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
        let selected_document_step = self.selected_document();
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

        // Swimlane drop-target highlight, shown only while a shape is being dragged.
        let mut active_container_lanes = HashSet::new();
        let mut dragging_over_lane = false;
        if let EditorMode::MovingSteps {
            target,
            moved: true,
            ..
        }
        | EditorMode::DraggingPaletteShape {
            target: Some(target),
            dragged: true,
            ..
        } = &self.mode
        {
            dragging_over_lane = true;
            active_container_lanes.insert(target.lane_id().to_owned());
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
        let hovered_port = matches!(self.mode, EditorMode::Idle)
            .then(|| self.hovered_port())
            .flatten();
        let perf_handle = self.perf_handle();
        let view_entity = cx.entity().downgrade();
        let hover_cursor = self.hover_cursor();
        let drag_cursor = mode_cursor(&self.mode);
        let selection = if is_page_preview {
            HashSet::new()
        } else {
            selection
        };
        // Hover affordances and resize handles belong to the idle pointer, not to an active drag.
        let pointer_idle = matches!(self.mode, EditorMode::Idle);
        let hovered_step = if is_page_preview || !pointer_idle {
            None
        } else {
            hovered_step
        };
        let hovered_arrow = if is_page_preview || !pointer_idle {
            None
        } else {
            hovered_arrow
        };

        let error_banner = self
            .status()
            .filter(|status| status.is_error)
            .map(|status| status.text.clone());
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
                            selected_document_step: selected_document_step.as_deref(),
                            hovered_logo,
                            doc_drop_target: doc_drop_target.as_deref(),
                            dragging_line_label: dragging_line_label.as_deref(),
                            gap_indicator: gap_indicator.clone(),
                            hovered_step: hovered_step.as_deref(),
                            show_span_handles: pointer_idle,
                            hovered_port: hovered_port
                                .as_ref()
                                .map(|p| (p.step_id.as_str(), p.side, p.anchor)),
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
            .children(error_banner.map(|text| {
                // Errors (for example a file that can't be opened) appear here, at the top of the
                // canvas, until dismissed or replaced, so they are hard to miss.
                div()
                    .absolute()
                    .top(px(SPACE_3))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("canvas-error-banner")
                            .max_w(px(640.0))
                            .mx(px(SPACE_3))
                            .px(px(SPACE_3))
                            .py(px(SPACE_2))
                            .flex()
                            .items_start()
                            .gap(px(SPACE_3))
                            .bg(rgb(CARD))
                            .border_1()
                            .border_color(rgb(DESTRUCTIVE))
                            .rounded(px(RADIUS_SM))
                            .shadow(shadow_popover())
                            .occlude()
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(TYPE_CONTROL.size))
                                    .line_height(px(TYPE_CONTROL.size * 1.4))
                                    .text_color(rgb(DESTRUCTIVE))
                                    .child(text),
                            )
                            .child(
                                div()
                                    .id("canvas-error-dismiss")
                                    .flex_shrink_0()
                                    .px(px(SPACE_2))
                                    .rounded(px(RADIUS_SM))
                                    .text_size(px(TYPE_CONTROL.size))
                                    .text_color(rgb(MUTED_FOREGROUND))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(HOVER)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.update_chrome(|chrome| chrome.status = None);
                                        cx.notify();
                                    }))
                                    .child("Dismiss"),
                            ),
                    )
            }))
            .children(inline_overlay.map(|spec| {
                let editor_val = self.inline_editor.read(cx).value();
                let line_h = (spec.font_size * spec.line_ratio).max(11.0);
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
                        .occlude()
                        .on_scroll(|_, _, cx| cx.stop_propagation())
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
                    // Compensate the uneven `Textarea` padding so its text lands on the painted
                    // text: a right- or left-aligned editor grows outward by its inset on that
                    // side, a centered editor shifts by half the difference, and every editor
                    // moves down by the unused top reserve.
                    let (grow_left, grow_right, shift_x) = match spec.align {
                        TextAlign::Center => {
                            (0.0, 0.0, (TEXTAREA_PAD_RIGHT - TEXTAREA_PAD_LEFT) * 0.5)
                        }
                        TextAlign::Right => (0.0, TEXTAREA_PAD_RIGHT, 0.0),
                        TextAlign::Left => (TEXTAREA_PAD_LEFT, 0.0, 0.0),
                    };
                    let shift_y = TEXTAREA_RESERVED_Y * 0.5 - TEXTAREA_PAD_TOP;
                    // A visible editing frame sits outside the text box (border + padding), so
                    // the content box stays exactly on the painted text.
                    let frame_out = if spec.edit_frame {
                        EDIT_FRAME_OUTSET
                    } else {
                        0.0
                    };
                    let mut shell = div()
                        .absolute()
                        .left(px(spec.rect.x as f32 - grow_left - frame_out))
                        .top(px(spec.rect.y as f32 - frame_out))
                        .w(px(max_w + grow_left + grow_right + frame_out * 2.0))
                        .h(px(max_h + frame_out * 2.0))
                        .flex()
                        .items_center()
                        .occlude()
                        .on_scroll(|_, _, cx| cx.stop_propagation())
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
                    if spec.edit_frame {
                        shell = shell
                            .bg(rgb(CARD))
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .border_color(rgb(RING))
                            .p(px(frame_out - 1.0));
                    }
                    shell.child(
                        div()
                            .relative()
                            .left(px(shift_x))
                            .top(px(shift_y))
                            .child(editor.p_0().w(px(content_w)).h(px(content_h))),
                    )
                }
            }))
    }
}
