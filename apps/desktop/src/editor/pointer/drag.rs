//! Pointer drag progression, strict-grid mouse-up commits, scroll zoom, and live connection preview.

use std::collections::HashSet;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, End, MAX_VERTICAL_SPACING, MIN_VERTICAL_SPACING, Point, Rect, Side,
    add_line, drag_path_segment, insert_lane_at, move_page_break, move_step_to_new_column,
    move_step_to_new_track, move_step_to_slot, move_steps_by_delta, ordered_flow_rows, place_step,
    place_step_in_new_column, place_step_in_new_track, reconnect_line, reorder_lane, set_document,
    set_line_via, set_row_gap, set_step_row_span, step_at_slot,
};
use gpui::{Context, MouseMoveEvent, MouseUpEvent, Window};

use super::super::FlowchartEditor;
use super::super::panels::SHEET_TAB_SCROLL_SLOT;
use super::super::state::{
    EditorMode, OUTLINE_SIDEBAR_SLOT, SHEET_TAB_DRAG_THRESHOLD_PX, sheet_tab_drop_target_index,
};
use super::hit::nearest_page_break_column;
use crate::canvas_geom::{
    GridDropTarget, autoconnect_geometry, has_adjacent_lane, hit_drop_target, hit_step,
    is_side_occupied, lane_insert_index_at, lane_reorder_target_index, row_at_world_y,
};

impl FlowchartEditor {
    pub(in crate::editor) fn on_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_canvas = self.canvas_bounds.contains(&event.position);
        let world_pt = self.screen_to_world(event.position);
        let cached = self.cached_full_layout();
        let layout = &*cached.layout;

        match &mut self.mode {
            EditorMode::Idle | EditorMode::ConnectingFromStep { .. } => {
                if in_canvas {
                    self.update_autoconnect_hover(world_pt, cx);
                    self.refresh_hover_cursor(event.position, cx);
                }
            }
            EditorMode::InlineEditing { .. } => {
                if in_canvas {
                    self.refresh_hover_cursor(event.position, cx);
                }
            }
            EditorMode::Panning { last_screen } => {
                let curr = Point::new(f64::from(event.position.x), f64::from(event.position.y));
                self.camera
                    .pan(curr.x - last_screen.x, curr.y - last_screen.y);
                *last_screen = curr;
                cx.notify();
            }
            EditorMode::MovingSteps {
                start_slot,
                target,
                moved,
                ..
            } => {
                let flow = self.sheets[self.active_sheet].history.current();
                if let Some(next_target) = hit_drop_target(flow, layout, world_pt) {
                    if next_target != GridDropTarget::Cell(start_slot.clone()) {
                        *moved = true;
                    }
                    *target = next_target;
                    cx.notify();
                }
            }
            EditorMode::ReorderingLane {
                lane_id,
                start_world_y,
                target_index,
                moved,
            } => {
                if (world_pt.y - *start_world_y).abs() > 6.0 {
                    *moved = true;
                }
                *target_index = lane_reorder_target_index(layout, lane_id, world_pt.y);
                cx.notify();
            }
            EditorMode::ConnectingLine { cursor_world, .. }
            | EditorMode::ReconnectingLine { cursor_world, .. } => {
                *cursor_world = world_pt;
                cx.notify();
            }
            EditorMode::DraggingLineSegment {
                seg_idx,
                initial_path,
                from_side,
                to_side,
                preview_via,
                moved,
                ..
            } => {
                let next_via =
                    drag_path_segment(initial_path, *from_side, *to_side, *seg_idx, world_pt);
                if *preview_via != next_via {
                    *preview_via = next_via;
                    *moved = true;
                    cx.notify();
                }
            }
            EditorMode::MarqueeSelect { current_world, .. } => {
                *current_world = world_pt;
                cx.notify();
            }
            EditorMode::DraggingPaletteShape {
                start_screen,
                target,
                cursor_world,
                dragged,
                ..
            } => {
                let curr = Point::new(f64::from(event.position.x), f64::from(event.position.y));
                if curr.distance(*start_screen) > 4.0 {
                    *dragged = true;
                }
                *cursor_world = in_canvas.then_some(world_pt);
                *target = if in_canvas {
                    let flow = self.sheets[self.active_sheet].history.current();
                    hit_drop_target(flow, layout, world_pt)
                } else {
                    None
                };
                if in_canvas {
                    self.update_autoconnect_hover(world_pt, cx);
                }
                cx.notify();
            }
            EditorMode::DraggingPaletteLane {
                start_screen,
                cursor_world,
                insert_index,
                dragged,
            } => {
                let curr = Point::new(f64::from(event.position.x), f64::from(event.position.y));
                if curr.distance(*start_screen) > 4.0 {
                    *dragged = true;
                }
                *cursor_world = in_canvas.then_some(world_pt);
                *insert_index = in_canvas.then(|| lane_insert_index_at(layout, world_pt.y));
                cx.notify();
            }
            EditorMode::DraggingPaletteDocument {
                start_screen,
                target_step,
                cursor_world,
                dragged,
            } => {
                let curr = Point::new(f64::from(event.position.x), f64::from(event.position.y));
                if curr.distance(*start_screen) > 4.0 {
                    *dragged = true;
                }
                *cursor_world = in_canvas.then_some(world_pt);
                *target_step = if in_canvas {
                    let flow = self.sheets[self.active_sheet].history.current();
                    hit_step(flow, layout, world_pt)
                        .filter(|s| s.kind.allows_document())
                        .map(|s| s.id.clone())
                } else {
                    None
                };
                cx.notify();
            }
            EditorMode::ResizingColumnGap {
                target,
                start_world_x,
                initial_gap,
                current_gap,
                moved,
            } => {
                let delta = world_pt.x - *start_world_x;
                if delta.abs() > 2.0 {
                    *moved = true;
                }
                let (min_px, max_px) = Self::horizontal_gap_bounds(*target);
                let next = (f64::from(*initial_gap) + delta)
                    .round()
                    .clamp(f64::from(min_px), f64::from(max_px)) as u16;
                if *current_gap != next {
                    *current_gap = next;
                    cx.notify();
                }
            }
            EditorMode::ResizingRowGap {
                start_world_y,
                initial_gap,
                current_gap,
                is_lane_bottom,
                moved,
                ..
            } => {
                let raw_delta = world_pt.y - *start_world_y;
                if raw_delta.abs() > 2.0 {
                    *moved = true;
                }
                let scaled_delta = if *is_lane_bottom {
                    raw_delta * 56.0 / 36.0
                } else {
                    raw_delta
                };
                let next = (f64::from(*initial_gap) + scaled_delta).round().clamp(
                    f64::from(MIN_VERTICAL_SPACING),
                    f64::from(MAX_VERTICAL_SPACING),
                ) as u16;
                if *current_gap != next {
                    *current_gap = next;
                    cx.notify();
                }
            }
            EditorMode::ResizingStepSpan {
                step_id,
                dragging_bottom,
                start_lane,
                start_track,
                end_lane,
                end_track,
                moved,
            } => {
                let flow = self.sheets[self.active_sheet].history.current();
                if let Some(step) = flow.steps.iter().find(|s| s.id == *step_id)
                    && let Some((hover_lane, hover_track)) = row_at_world_y(layout, world_pt.y)
                {
                    let rows = ordered_flow_rows(flow);
                    let pos_of =
                        |lid: &str, t: u16| rows.iter().position(|(l, tr)| l == lid && *tr == t);
                    if let (Some(orig_s), Some(orig_e), Some(hover_p)) = (
                        pos_of(&step.lane, step.track),
                        pos_of(step.effective_end_lane(), step.effective_end_track()),
                        pos_of(&hover_lane, hover_track),
                    ) {
                        let (next_s, next_e) = if *dragging_bottom {
                            (orig_s, hover_p.max(orig_s))
                        } else {
                            (hover_p.min(orig_e), orig_e)
                        };
                        let (ns_lane, ns_track) = &rows[next_s];
                        let (ne_lane, ne_track) = &rows[next_e];
                        if *start_lane != *ns_lane
                            || *start_track != *ns_track
                            || *end_lane != *ne_lane
                            || *end_track != *ne_track
                        {
                            start_lane.clone_from(ns_lane);
                            *start_track = *ns_track;
                            end_lane.clone_from(ne_lane);
                            *end_track = *ne_track;
                            *moved = true;
                            cx.notify();
                        }
                    }
                }
            }
            EditorMode::DraggingMinimap => {
                self.pan_to_minimap_screen(event.position);
                cx.notify();
            }
            EditorMode::DraggingZoomSlider {
                track_left,
                track_width,
            } => {
                let left = *track_left;
                let width = *track_width;
                self.set_zoom_from_slider_x(f64::from(event.position.x), left, width);
                cx.notify();
            }
            EditorMode::DraggingPageBreak { target_col, .. } => {
                if let Some(next_col) = nearest_page_break_column(layout, world_pt.x)
                    && *target_col != next_col
                {
                    *target_col = next_col;
                    cx.notify();
                }
            }
            EditorMode::DraggingSheetTab {
                start_screen_x,
                insert_index,
                moved,
                ..
            } => {
                if !*moved
                    && (f64::from(event.position.x) - *start_screen_x).abs()
                        >= SHEET_TAB_DRAG_THRESHOLD_PX
                {
                    *moved = true;
                }
                if *moved {
                    let next_gap = self
                        .slots
                        .get(&SHEET_TAB_SCROLL_SLOT)
                        .and_then(|s| s.update_drag_target(self.sheets.len(), event.position));
                    *insert_index = next_gap;
                    cx.notify();
                }
            }
            EditorMode::ResizingOutlineSidebar {
                start_screen_x,
                initial_width,
            } => {
                let target_w =
                    *initial_width + (*start_screen_x - f64::from(event.position.x)) as f32;
                self.slots
                    .update(&OUTLINE_SIDEBAR_SLOT, |s| s.set_width(target_w));
                cx.notify();
            }
            EditorMode::DraggingOutlineRow { .. } => {
                self.update_outline_row_drag(event.position, cx);
            }
        }
    }

    pub(in crate::editor) fn on_global_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_idle()
            || self.mode.is_editing()
            || matches!(self.mode, EditorMode::ConnectingFromStep { .. })
        {
            return;
        }
        self.finish_pointer_interaction(event, window, cx);
        if self.mode.is_idle() && self.canvas_bounds.contains(&event.position) {
            self.refresh_hover_cursor(event.position, cx);
        }
    }

    /// Commit or discard the active pointer interaction and return to `Idle`.
    fn finish_pointer_interaction(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let world_pt = self.screen_to_world(event.position);
        let in_canvas = self.canvas_bounds.contains(&event.position);
        let prev = std::mem::replace(&mut self.mode, EditorMode::Idle);

        match prev {
            EditorMode::Idle
            | EditorMode::InlineEditing { .. }
            | EditorMode::ConnectingFromStep { .. }
            | EditorMode::Panning { .. }
            | EditorMode::DraggingMinimap
            | EditorMode::DraggingZoomSlider { .. }
            | EditorMode::ResizingOutlineSidebar { .. } => {}
            EditorMode::DraggingPageBreak {
                original_col,
                target_col,
            } => {
                if target_col != original_col {
                    self.apply_edit_and_sync(
                        |flow| {
                            move_page_break(
                                flow,
                                original_col,
                                target_col,
                                DEFAULT_MAX_COLS_PER_PAGE,
                            )
                        },
                        window,
                        cx,
                    );
                    self.set_status(
                        format!(
                            "Moved page break before column {}.",
                            usize::from(target_col) + 1
                        ),
                        false,
                        cx,
                    );
                }
            }
            EditorMode::DraggingSheetTab {
                from_index,
                insert_index,
                moved,
                ..
            } => {
                if moved
                    && let Some(gap) = insert_index
                    && let Some(target) =
                        sheet_tab_drop_target_index(self.sheets.len(), from_index, gap)
                {
                    self.move_sheet_to(from_index, target, cx);
                }
            }
            EditorMode::DraggingOutlineRow {
                step_id,
                target_step,
                moved,
                ..
            } => {
                if moved && let Some(target_id) = target_step {
                    self.outline_swap_steps(&step_id, &target_id, window, cx);
                }
            }
            EditorMode::MovingSteps {
                anchor_id,
                step_ids,
                start_slot,
                target,
                moved,
            } => {
                if moved && target != GridDropTarget::Cell(start_slot.clone()) {
                    if step_ids.len() <= 1 {
                        match target {
                            GridDropTarget::Cell(slot) => {
                                self.apply_edit_and_sync(
                                    |flow| move_step_to_slot(flow, &anchor_id, slot.clone()),
                                    window,
                                    cx,
                                );
                            }
                            GridDropTarget::InsertColumn { lane, track, col } => {
                                self.apply_edit_and_sync(
                                    |flow| {
                                        move_step_to_new_column(flow, &anchor_id, &lane, track, col)
                                    },
                                    window,
                                    cx,
                                );
                            }
                            GridDropTarget::InsertTrack {
                                lane,
                                insert_track,
                                col,
                            } => {
                                self.apply_edit_and_sync(
                                    |flow| {
                                        move_step_to_new_track(
                                            flow,
                                            &anchor_id,
                                            &lane,
                                            insert_track,
                                            col,
                                        )
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }
                    } else {
                        let (target_lane, target_col) = match &target {
                            GridDropTarget::Cell(slot) => (slot.lane.as_str(), slot.col),
                            GridDropTarget::InsertColumn { lane, col, .. }
                            | GridDropTarget::InsertTrack { lane, col, .. } => {
                                (lane.as_str(), *col)
                            }
                        };
                        let flow = self.flow();
                        let start_lane_idx = flow
                            .lanes
                            .iter()
                            .position(|l| l.id == start_slot.lane)
                            .unwrap_or(0) as isize;
                        let target_lane_idx = flow
                            .lanes
                            .iter()
                            .position(|l| l.id == target_lane)
                            .unwrap_or(0) as isize;
                        let d_lane = target_lane_idx - start_lane_idx;
                        let d_col =
                            isize::try_from(i64::from(target_col) - i64::from(start_slot.col))
                                .unwrap_or(0);
                        self.apply_edit_and_sync(
                            |flow| move_steps_by_delta(flow, &step_ids, d_lane, d_col),
                            window,
                            cx,
                        );
                    }
                }
            }
            EditorMode::ReorderingLane {
                lane_id,
                target_index,
                moved,
                ..
            } => {
                if moved {
                    self.apply_edit_and_sync(
                        |flow| reorder_lane(flow, &lane_id, target_index),
                        window,
                        cx,
                    );
                }
            }
            EditorMode::ConnectingLine {
                from_step,
                from_side,
                from_anchor,
                ..
            } => {
                let cached = self.cached_full_layout();
                if let Some(target) = self.resolve_drop_target(&cached.layout, world_pt, &from_step)
                {
                    let from_end = match from_side {
                        Some(side) => End::with_side_and_anchor(&from_step, side, from_anchor),
                        None => End::auto(&from_step),
                    };
                    let to_end = target.into_end();
                    let (next, added_id) = add_line(self.flow(), from_end, to_end);
                    if let Some(line_id) = added_id
                        && self.history_mut().push(next)
                    {
                        self.selected_lane = None;
                        self.selection = HashSet::from([line_id]);
                        self.reconcile_after_flow_change(Some(window), cx);
                        self.sync_inspector_inputs(window, cx);
                    }
                }
            }
            EditorMode::ReconnectingLine {
                line_id,
                moving_from,
                fixed_end,
                ..
            } => {
                let cached = self.cached_full_layout();
                if let Some(target) =
                    self.resolve_drop_target(&cached.layout, world_pt, &fixed_end.step)
                {
                    let moved_end = target.into_end();
                    let (new_from, new_to) = if moving_from {
                        (moved_end, fixed_end)
                    } else {
                        (fixed_end, moved_end)
                    };
                    self.apply_edit_and_sync(
                        |flow| reconnect_line(flow, &line_id, new_from.clone(), new_to.clone()),
                        window,
                        cx,
                    );
                }
            }
            EditorMode::DraggingLineSegment {
                line_id,
                preview_via,
                moved,
                ..
            } => {
                if moved {
                    self.apply_edit_and_sync(
                        |flow| set_line_via(flow, &line_id, preview_via.clone()),
                        window,
                        cx,
                    );
                }
            }
            EditorMode::MarqueeSelect {
                start_world,
                current_world,
                additive,
            } => {
                let min_x = start_world.x.min(current_world.x);
                let min_y = start_world.y.min(current_world.y);
                let rect = Rect::new(
                    min_x,
                    min_y,
                    (start_world.x - current_world.x).abs(),
                    (start_world.y - current_world.y).abs(),
                );
                if rect.width > 4.0 || rect.height > 4.0 {
                    if !additive {
                        self.selection.clear();
                    }
                    self.selected_lane = None;
                    self.update_chrome(super::super::state::ChromeState::clear_aux_selections);
                    let cached = self.cached_full_layout();
                    let layout = &*cached.layout;
                    for step in &self.sheets[self.active_sheet].history.current().steps {
                        if layout
                            .step_rect(&step.id)
                            .is_some_and(|r| r.intersects(rect))
                        {
                            self.selection.insert(step.id.clone());
                        }
                    }
                    self.sync_inspector_inputs(window, cx);
                }
            }
            EditorMode::DraggingPaletteShape {
                kind,
                target,
                dragged,
                ..
            } => {
                if !dragged {
                    self.quick_kind = kind;
                } else if in_canvas {
                    let flow = self.flow().clone();
                    let cached = self.cached_full_layout();
                    let layout = &*cached.layout;
                    // If dropped on an available AutoConnect arrow, chain directly onto that step.
                    if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
                        && let Some(step_rect) = layout.step_rect(&hovered_id)
                    {
                        for side in Side::ALL {
                            if is_side_occupied(&flow, layout, &hovered_id, side) {
                                continue;
                            }
                            let has_same_lane = has_adjacent_lane(&flow, &hovered_id, side);
                            let geom = autoconnect_geometry(
                                step_rect,
                                side,
                                has_same_lane,
                                self.camera.zoom,
                            );
                            if geom.bridge_rect.contains(world_pt) {
                                self.trigger_autoconnect(
                                    &hovered_id,
                                    side,
                                    Some(kind),
                                    false,
                                    window,
                                    cx,
                                );
                                cx.notify();
                                return;
                            }
                        }
                    }
                    // Otherwise drop directly into the spatial grid target (cell, new column, or new row).
                    if let Some(drop_target) =
                        target.or_else(|| hit_drop_target(&flow, layout, world_pt))
                    {
                        let (next, added) = match drop_target {
                            GridDropTarget::Cell(slot) => {
                                if step_at_slot(&flow, &slot).is_some() {
                                    place_step_in_new_column(
                                        &flow, kind, &slot.lane, slot.track, slot.col,
                                    )
                                } else {
                                    place_step(&flow, kind, slot)
                                }
                            }
                            GridDropTarget::InsertColumn { lane, track, col } => {
                                place_step_in_new_column(&flow, kind, &lane, track, col)
                            }
                            GridDropTarget::InsertTrack {
                                lane,
                                insert_track,
                                col,
                            } => place_step_in_new_track(&flow, kind, &lane, insert_track, col),
                        };
                        if let Some(new_id) = added
                            && self.history_mut().push(next)
                        {
                            self.selected_lane = None;
                            self.selection = HashSet::from([new_id.clone()]);
                            self.reconcile_after_flow_change(Some(window), cx);
                            self.sync_inspector_inputs(window, cx);
                            self.begin_inline_edit(&new_id, window, cx);
                        }
                    }
                }
            }
            EditorMode::DraggingPaletteLane {
                insert_index,
                dragged,
                ..
            } => {
                let target_idx = if dragged {
                    if !in_canvas {
                        cx.notify();
                        return;
                    }
                    insert_index.unwrap_or_else(|| self.flow().lanes.len())
                } else {
                    self.flow().lanes.len()
                };
                let label = format!("Function {}", self.flow().lanes.len() + 1);
                let (next, new_lane_id) = insert_lane_at(self.flow(), target_idx, &label);
                if self.history_mut().push(next) {
                    self.selection.clear();
                    self.selected_lane = Some(new_lane_id.clone());
                    self.reconcile_after_flow_change(Some(window), cx);
                    self.sync_inspector_inputs(window, cx);
                    self.begin_inline_lane_edit(&new_lane_id, window, cx);
                }
            }
            EditorMode::DraggingPaletteDocument {
                target_step,
                dragged,
                ..
            } => {
                let resolved_step = if dragged {
                    target_step
                } else {
                    self.single_selected_step_id().filter(|id| {
                        self.flow()
                            .steps
                            .iter()
                            .any(|s| s.id == *id && s.kind.allows_document())
                    })
                };
                if let Some(step_id) = resolved_step {
                    let needs_default = self
                        .flow()
                        .steps
                        .iter()
                        .find(|s| s.id == step_id)
                        .is_some_and(|s| s.document.is_none());
                    if needs_default {
                        let sid = step_id.clone();
                        self.apply_edit_and_sync(
                            |f| set_document(f, &sid, Some("Document".to_owned())),
                            window,
                            cx,
                        );
                    }
                    self.selected_lane = None;
                    self.selection.clear();
                    self.update_chrome(|chrome| {
                        chrome.selected_header = None;
                        chrome.selected_document = Some(step_id.clone());
                    });
                    self.sync_inspector_inputs(window, cx);
                    self.begin_inline_document_edit(&step_id, window, cx);
                } else if !dragged {
                    self.set_status(
                        "Drag Document onto a Process, Decision, or Subprocess shape (or select one first).",
                        false,
                        cx,
                    );
                }
            }
            EditorMode::ResizingColumnGap {
                target,
                initial_gap,
                current_gap,
                moved,
                ..
            } => {
                if moved {
                    if current_gap != initial_gap {
                        self.commit_horizontal_gap(target, Some(current_gap), window, cx);
                    }
                } else {
                    self.begin_inline_gap_edit(target, window, cx);
                }
            }
            EditorMode::ResizingRowGap {
                lane_id,
                track,
                initial_gap,
                current_gap,
                moved,
                ..
            } => {
                if moved && current_gap != initial_gap {
                    let lid = lane_id.clone();
                    self.apply_edit_and_sync(
                        |f| set_row_gap(f, &lid, track, Some(current_gap)),
                        window,
                        cx,
                    );
                    self.set_status(format!("Row spacing set to {current_gap} px."), false, cx);
                }
            }
            EditorMode::ResizingStepSpan {
                step_id,
                start_lane,
                start_track,
                end_lane,
                end_track,
                moved,
                ..
            } => {
                if moved {
                    let sid = step_id.clone();
                    let sl = start_lane.clone();
                    let el = end_lane.clone();
                    let before = self.flow().clone();
                    self.apply_edit_and_sync(
                        |f| set_step_row_span(f, &sid, &sl, start_track, &el, end_track),
                        window,
                        cx,
                    );
                    if self.flow() == &before {
                        self.set_status(
                            "Cannot span rows: another shape occupies that column.",
                            false,
                            cx,
                        );
                    }
                }
            }
        }
        cx.notify();
    }
}
