//! Rune canvas viewport assembling vector shapes, text/logo overlays, inline text editor,
//! drag-and-drop file import, and top error banner.

use std::collections::HashSet;
use std::time::Instant;

use flow_core::{
    StepKind, set_line_label_offset, set_line_via, set_row_gap, set_step_row_span, step_at_slot,
    step_toward,
};
use rune::{
    Cursor, Drag, El, MagnifyEvent, PointerButton, PointerEvent, Tx, WheelEvent, canvas, el, row,
    text_input,
};
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::pointer::mode_cursor;
use super::super::state::{
    EditorMode, HeaderSelection, HorizontalGap, HoveredGap, InlineEditTarget, PageViewMode,
};
use super::inline_overlay::build_inline_overlay_spec;
use crate::canvas_geom::GridDropTarget;
use crate::paint::{CanvasPaintState, GapIndicator, LogoImageCache, SlotDropPreview, paint_canvas};
use crate::theme::{
    CARD, DESTRUCTIVE, FOREGROUND, HOVER, PASTEBOARD, RADIUS_SM, RING, SPACE_1, SPACE_2, SPACE_3,
    TYPE_CONTROL, WEIGHT_BOLD, WEIGHT_MEDIUM, WEIGHT_NORMAL, diagram_text_style, rgb,
    shadow_popover, typeset_with,
};

static LOGO_CACHE_SLOT: Slot<LogoImageCache> = Slot::new();

impl FlowchartEditor {
    pub(in crate::editor) fn render_canvas_viewport(&self) -> El {
        let paint_start = Instant::now();
        let logo_cache = self
            .slots
            .get(&LOGO_CACHE_SLOT)
            .cloned()
            .unwrap_or_default();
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
            EditorMode::ResizingRowGap {
                lane_id,
                track,
                current_gap,
                is_lane_bottom,
                ..
            } => Some(GapIndicator::Row {
                lane_id: lane_id.clone(),
                track: *track,
                is_lane_bottom: *is_lane_bottom,
                gap_px: *current_gap,
                active: true,
            }),
            EditorMode::Idle => match self.hovered_gap() {
                Some(HoveredGap::Horizontal(target)) => Some(horizontal_gap_indicator(
                    target,
                    Self::effective_horizontal_gap(&live, target),
                    false,
                )),
                Some(HoveredGap::Row {
                    lane_id,
                    track,
                    is_lane_bottom,
                }) => Some(GapIndicator::Row {
                    gap_px: live.spacing.effective_row_gap_px(&lane_id, track),
                    lane_id,
                    track,
                    is_lane_bottom,
                    active: false,
                }),
                None => None,
            },
            _ => None,
        };

        let mut active_container_lanes = HashSet::new();
        let mut dragging_over_lane = false;
        let mut lane_insert_index = None;
        let mut slot_drop_preview = None;
        match &self.mode {
            EditorMode::MovingSteps {
                anchor_id,
                target,
                moved: true,
                ..
            } => {
                dragging_over_lane = true;
                active_container_lanes.insert(drop_target_lane(target).to_owned());
                let kind = live
                    .steps
                    .iter()
                    .find(|s| s.id == *anchor_id)
                    .map_or(StepKind::Process, |s| s.kind);
                let is_swap = match target {
                    GridDropTarget::Cell(slot) => {
                        step_at_slot(&live, slot).is_some_and(|s| s.id != *anchor_id)
                    }
                    _ => false,
                };
                slot_drop_preview = Some(SlotDropPreview {
                    target: target.clone(),
                    shape_kind: kind,
                    is_swap,
                });
            }
            EditorMode::DraggingPaletteShape {
                kind,
                target: Some(target),
                dragged: true,
                ..
            } => {
                dragging_over_lane = true;
                active_container_lanes.insert(drop_target_lane(target).to_owned());
                slot_drop_preview = Some(SlotDropPreview {
                    target: target.clone(),
                    shape_kind: *kind,
                    is_swap: false,
                });
            }
            EditorMode::ReorderingLane {
                target_index,
                moved: true,
                ..
            } => {
                lane_insert_index = Some(*target_index);
            }
            EditorMode::DraggingPaletteLane {
                insert_index: Some(idx),
                dragged: true,
                ..
            } => {
                lane_insert_index = Some(*idx);
            }
            _ => {}
        }

        let autoconnect_target = self
            .hover
            .arrow()
            .and_then(|(sid, side)| step_toward(&live, sid, side).map(|s| s.id.clone()));
        let connect_source_step = match &self.mode {
            EditorMode::ConnectingFromStep { from_step } => Some(from_step.as_str()),
            _ => None,
        };
        let connection_preview = self.build_connection_preview(&live, layout);
        let marquee_world = match self.mode {
            EditorMode::MarqueeSelect {
                start_world,
                current_world,
                ..
            } => Some(flow_core::Rect::new(
                start_world.x.min(current_world.x),
                start_world.y.min(current_world.y),
                (start_world.x - current_world.x).abs(),
                (start_world.y - current_world.y).abs(),
            )),
            _ => None,
        };
        let hovered_port = self.hovered_port();
        let hovered_port_ref = hovered_port
            .as_ref()
            .map(|p| (p.step_id.as_str(), p.side, p.anchor));

        let paint_state = CanvasPaintState {
            flow: &live,
            layout,
            hops: &cached.hops,
            logo_cache: &logo_cache,
            camera,
            selection: &self.selection,
            selected_lane: self.selected_lane.as_deref(),
            active_container_lanes: &active_container_lanes,
            dragging_over_lane,
            lane_insert_index,
            editing_step: self.mode.editing_step_id(),
            editing_document: self.mode.editing_document_step_id(),
            editing_lane: self.mode.editing_lane_id(),
            editing_field: self.mode.editing_field(),
            selected_header_field,
            selected_document_step: selected_document_step.as_deref(),
            hovered_logo: self.hovered_logo(),
            doc_drop_target: doc_drop_target.as_deref(),
            dragging_line_label: dragging_line_label.as_deref(),
            gap_indicator,
            hovered_step: if is_page_preview {
                None
            } else {
                self.hover.step_id()
            },
            show_span_handles: !is_page_preview && self.mode.is_idle(),
            hovered_port: if is_page_preview {
                None
            } else {
                hovered_port_ref
            },
            hovered_arrow: if is_page_preview {
                None
            } else {
                self.hover.arrow()
            },
            autoconnect_target: autoconnect_target.as_deref(),
            connect_source_step,
            connection_preview,
            marquee_world,
            slot_drop_preview,
            page_break_cols: if is_page_preview {
                &[]
            } else {
                &page_break_cols
            },
            off_page_connectors: &off_page_connectors,
            show_minimap: self.show_minimap(),
            show_grid: self.show_grid(),
        };

        let vp_w = self.canvas_rect[2].max(640.0);
        let vp_h = self.canvas_rect[3].max(400.0);
        let painted = paint_canvas(vp_w, vp_h, &paint_state);
        if let Some(perf) = self.perf_handle() {
            perf.record_paint(paint_start.elapsed().as_secs_f64() * 1000.0);
        }

        let active_cursor = mode_cursor(&self.mode).unwrap_or_else(|| self.hover_cursor());

        let mut viewport = el()
            .key("canvas-viewport")
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .h_full()
            .fill(rgb(PASTEBOARD))
            .clip_soft(0.0)
            .cursor(active_cursor)
            .pointer_buttons([PointerButton::Middle])
            .on_pointer_move_local(|s: &mut FlowchartEditor, ev: PointerEvent, tx: &mut Tx| {
                s.on_canvas_pointer_move(ev, tx);
            })
            .on_drag(|s: &mut FlowchartEditor, drag: &mut Drag, tx: &mut Tx| {
                s.on_canvas_drag(drag, tx);
            })
            .on_secondary_press_local(|s: &mut FlowchartEditor, ev: PointerEvent, tx: &mut Tx| {
                s.open_canvas_context_menu(ev, tx);
            })
            .on_wheel(|s: &mut FlowchartEditor, ev: WheelEvent, _tx: &mut Tx| s.on_canvas_wheel(ev))
            .on_magnify(|s: &mut FlowchartEditor, ev: MagnifyEvent, _tx: &mut Tx| {
                s.on_canvas_magnify(ev)
            })
            .child(
                canvas(painted.shape)
                    .key("diagram-vector-layer")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full(),
            );

        for overlay in painted.overlays {
            viewport = viewport.child(overlay);
        }

        // Inline canvas text editor overlay (steps, documents, lane headers, connector labels, title/code)
        if let Some(target) = self.mode.editing_target()
            && !matches!(target, InlineEditTarget::SheetTab(_))
            && let Some(spec) = build_inline_overlay_spec(target, &live, layout, camera)
        {
            let weight = if spec.bold {
                WEIGHT_BOLD
            } else {
                WEIGHT_NORMAL
            };
            let ts = diagram_text_style(
                &spec.font_family,
                spec.font_size,
                weight,
                spec.font_size * spec.line_ratio,
            );
            let mut input_el = text_input(&self.inline_editor, ts)
                .key("inline-editor")
                .label("Inline text editor")
                .w_full()
                .h_full()
                .color(rgb(FOREGROUND))
                .align(spec.align)
                .align_y(rune::Align::Center)
                .on_edit(|s: &mut FlowchartEditor| &mut s.inline_editor)
                .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| {
                    let val = s.inline_editor.text.clone();
                    s.commit_inline_edit(Some(val), Some(tx));
                })
                .on_focus_change(|s: &mut FlowchartEditor, focused: bool, tx: &mut Tx| {
                    if !focused && s.mode.is_editing() {
                        let val = s.inline_editor.text.clone();
                        s.commit_inline_edit(Some(val), Some(tx));
                    }
                });
            if matches!(target, InlineEditTarget::HorizontalGap(_)) {
                input_el = input_el.single_line();
            }

            let mut box_el = el()
                .key("inline-editor-shell")
                .absolute(spec.rect.x as f32, spec.rect.y as f32)
                .size(
                    (spec.rect.width as f32).max(28.0),
                    (spec.rect.height as f32).max(24.0),
                )
                .px(3.0)
                .py(2.0)
                .center()
                .child(input_el);
            if spec.boxed || spec.paper_pill {
                box_el = box_el
                    .radius(RADIUS_SM)
                    .fill(rgb(CARD))
                    .border(1.5, rgb(RING))
                    .box_shadow(shadow_popover());
            } else if spec.edit_frame {
                box_el = box_el.radius(3.0).fill(rgb(CARD)).border(1.5, rgb(RING));
            }
            viewport = viewport.child(box_el);
        }

        // Top error banner (dismissible)
        if let Some(status) = self.status_message()
            && status.is_error
        {
            viewport = viewport.child(
                row()
                    .key("canvas-error-banner")
                    .absolute(16.0, 12.0)
                    .max_w((vp_w - 32.0).max(240.0))
                    .px(SPACE_3)
                    .py(SPACE_2)
                    .gap(SPACE_2)
                    .items_center()
                    .radius(RADIUS_SM)
                    .fill(rgb(CARD))
                    .border(1.5, rgb(DESTRUCTIVE))
                    .box_shadow(shadow_popover())
                    .child(
                        typeset_with(
                            TYPE_CONTROL,
                            WEIGHT_MEDIUM,
                            DESTRUCTIVE,
                            status.text.as_str(),
                        )
                        .wrap(),
                    )
                    .child(
                        el().key("canvas-error-dismiss")
                            .px(SPACE_1)
                            .radius(3.0)
                            .hover(rgb(HOVER))
                            .cursor(Cursor::Pointer)
                            .on_press(|s: &mut FlowchartEditor| {
                                s.update_chrome(|c| c.status = None);
                            })
                            .child(typeset_with(TYPE_CONTROL, WEIGHT_BOLD, FOREGROUND, "x")),
                    ),
            );
        }

        viewport
    }
}

fn drop_target_lane(target: &GridDropTarget) -> &str {
    match target {
        GridDropTarget::Cell(slot) => &slot.lane,
        GridDropTarget::InsertColumn { lane, .. } | GridDropTarget::InsertTrack { lane, .. } => {
            lane
        }
    }
}
