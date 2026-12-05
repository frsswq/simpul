//! Pointer drag progression, mouse-up commits, scroll zoom, and live connection preview.

use std::collections::HashSet;

use flow_core::style::SNAP_GRID;
use flow_core::{
    End, Flow, Point, Rect, Side, add_line, add_step, end_point, insert_lane_at, min_lane_height,
    move_steps, nearest_side, orthogonal_path, reconnect_line, reorder_lane, resize_lane,
    resize_step, set_bends, step_by_id,
};
use gpui::{Context, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, Window};

use super::super::FlowchartEditor;
use super::super::state::EditorMode;
use crate::canvas_geom::{
    apply_segment_drag, autoconnect_geometry, hit_connection_point, hit_step, is_side_occupied,
    lane_insert_index_at, lane_reorder_target_index,
};
use crate::paint::ConnectionPreview;

impl FlowchartEditor {
    pub(in crate::editor) fn on_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_canvas = self.canvas_bounds.contains(&event.position);
        let world_pt = self.screen_to_world(event.position);
        let flow_snapshot = self.flow().clone();

        match &mut self.mode {
            EditorMode::Idle => {
                if in_canvas {
                    self.update_autoconnect_hover(world_pt, cx);
                    self.refresh_hover_cursor(event.position, cx);
                }
            }
            EditorMode::InlineEditing { .. } => {
                // A press outside the text box commits and then acts on this target.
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
            EditorMode::DraggingSteps {
                start_world,
                initial_positions,
                live_positions,
                moved,
            } => {
                let dx = world_pt.x - start_world.x;
                let dy = world_pt.y - start_world.y;
                if dx.hypot(dy) > 2.0 {
                    *moved = true;
                }
                for (id, &orig) in initial_positions.iter() {
                    let nx = ((orig.x + dx) / SNAP_GRID).round() * SNAP_GRID;
                    let ny = ((orig.y + dy) / SNAP_GRID).round() * SNAP_GRID;
                    live_positions.insert(id.clone(), Point::new(nx, ny));
                }
                cx.notify();
            }
            EditorMode::ResizingStep {
                handle,
                start_rect,
                live_rect,
                ..
            } => {
                *live_rect = handle.apply(*start_rect, world_pt);
                cx.notify();
            }
            EditorMode::ResizingLane {
                lane_id,
                start_height,
                start_world_y,
                live_height,
            } => {
                let min_h = min_lane_height(&flow_snapshot, lane_id);
                let delta = world_pt.y - *start_world_y;
                let snapped = ((*start_height + delta) / SNAP_GRID).round() * SNAP_GRID;
                *live_height = snapped.max(min_h);
                cx.notify();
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
                *target_index = lane_reorder_target_index(&flow_snapshot, lane_id, world_pt.y);
                cx.notify();
            }
            EditorMode::ConnectingLine { cursor_world, .. }
            | EditorMode::ReconnectingLine { cursor_world, .. } => {
                *cursor_world = world_pt;
                cx.notify();
            }
            EditorMode::DraggingBend {
                segment,
                vertical,
                base_path,
                live_path,
                ..
            } => {
                *live_path = apply_segment_drag(base_path, *segment, *vertical, world_pt);
                cx.notify();
            }
            EditorMode::MarqueeSelect { current_world, .. } => {
                *current_world = world_pt;
                cx.notify();
            }
            EditorMode::DraggingPaletteShape {
                start_screen,
                cursor_world,
                dragged,
                ..
            } => {
                let curr = Point::new(f64::from(event.position.x), f64::from(event.position.y));
                if curr.distance(*start_screen) > 4.0 {
                    *dragged = true;
                }
                *cursor_world = in_canvas.then_some(world_pt);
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
                *insert_index = in_canvas.then(|| lane_insert_index_at(&flow_snapshot, world_pt.y));
                cx.notify();
            }
            EditorMode::DraggingMinimap => {
                self.pan_to_minimap_screen(event.position);
                cx.notify();
            }
        }
    }

    pub(in crate::editor) fn on_global_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_idle() || self.mode.is_editing() {
            return;
        }
        self.finish_pointer_interaction(event, window, cx);
        // The drag cursor ends with the drag; show the cursor of the target under the pointer.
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
            | EditorMode::Panning { .. }
            | EditorMode::DraggingMinimap => {}
            EditorMode::DraggingSteps {
                live_positions,
                moved,
                ..
            } => {
                if moved && !live_positions.is_empty() {
                    self.apply_edit_and_sync(|flow| move_steps(flow, &live_positions), window, cx);
                }
            }
            EditorMode::ResizingStep {
                step_id, live_rect, ..
            } => {
                self.apply_edit_and_sync(|flow| resize_step(flow, &step_id, live_rect), window, cx);
            }
            EditorMode::ResizingLane {
                lane_id,
                start_height,
                live_height,
                ..
            } => {
                if (live_height - start_height).abs() >= 1.0 {
                    self.apply_edit_and_sync(
                        |flow| resize_lane(flow, &lane_id, live_height),
                        window,
                        cx,
                    );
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
            EditorMode::ConnectingLine { from, .. } => {
                if let Some(target_end) = self.resolve_drop_end(world_pt, &from.step) {
                    let (next, added_id) = add_line(self.flow(), from, target_end);
                    if let Some(line_id) = added_id
                        && self.history.push(next)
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
                if let Some(target_end) = self.resolve_drop_end(world_pt, &fixed_end.step) {
                    let (new_from, new_to) = if moving_from {
                        (target_end, fixed_end)
                    } else {
                        (fixed_end, target_end)
                    };
                    self.apply_edit_and_sync(
                        |flow| reconnect_line(flow, &line_id, new_from.clone(), new_to.clone()),
                        window,
                        cx,
                    );
                }
            }
            EditorMode::DraggingBend {
                line_id, live_path, ..
            } => {
                if live_path.len() >= 2 {
                    let via = &live_path[1..live_path.len() - 1];
                    self.apply_edit_and_sync(|flow| set_bends(flow, &line_id, via), window, cx);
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
                    for step in &self.history.current().steps {
                        if step.rect().intersects(rect) {
                            self.selection.insert(step.id.clone());
                        }
                    }
                    self.sync_inspector_inputs(window, cx);
                }
            }
            EditorMode::DraggingPaletteShape { kind, dragged, .. } => {
                if !dragged {
                    self.quick_kind = kind;
                } else if in_canvas {
                    // Rule D7: if dropped on an available AutoConnect arrow, quick-add joined to that step.
                    let flow = self.flow().clone();
                    if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
                        && let Some(step) = flow.steps.iter().find(|s| s.id == hovered_id)
                    {
                        for side in Side::ALL {
                            if is_side_occupied(&flow, &hovered_id, side) {
                                continue;
                            }
                            let geom = autoconnect_geometry(step, side, self.camera.zoom);
                            if geom.bridge_rect.contains(world_pt) {
                                self.trigger_autoconnect(&hovered_id, side, Some(kind), window, cx);
                                cx.notify();
                                return;
                            }
                        }
                    }
                    // Otherwise drop directly onto canvas at pointer location.
                    let snapped = Point::new(
                        (world_pt.x / SNAP_GRID).round() * SNAP_GRID,
                        (world_pt.y / SNAP_GRID).round() * SNAP_GRID,
                    );
                    let (next, new_id) = add_step(self.flow(), kind, snapped);
                    if self.history.push(next) {
                        self.selected_lane = None;
                        self.selection = HashSet::from([new_id.clone()]);
                        self.reconcile_after_flow_change(Some(window), cx);
                        self.sync_inspector_inputs(window, cx);
                        self.begin_inline_edit(&new_id, window, cx);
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
                if self.history.push(next) {
                    self.selection.clear();
                    self.selected_lane = Some(new_lane_id.clone());
                    self.reconcile_after_flow_change(Some(window), cx);
                    self.sync_inspector_inputs(window, cx);
                    self.begin_inline_lane_edit(&new_lane_id, window, cx);
                }
            }
        }
        cx.notify();
    }

    fn resolve_drop_end(&self, world_pt: Point, excluded_step: &str) -> Option<End> {
        let flow = self.flow();
        for step in flow.steps.iter().rev() {
            if step.id == excluded_step {
                continue;
            }
            if let Some(side) = hit_connection_point(step, world_pt, self.camera.zoom) {
                return Some(End {
                    step: step.id.clone(),
                    side,
                    at: 0.5,
                });
            }
        }
        if let Some(step) = hit_step(flow, world_pt)
            && step.id != excluded_step
        {
            let side = nearest_side(step, world_pt);
            return Some(End {
                step: step.id.clone(),
                side,
                at: 0.5,
            });
        }
        None
    }

    pub(in crate::editor) fn on_canvas_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let local = self.screen_to_local(event.position);
        let delta_px = match event.delta {
            ScrollDelta::Lines(lines) => lines.y * 36.0,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y),
        };
        if delta_px.abs() < 0.01 {
            return;
        }
        let factor = if delta_px > 0.0 { 1.12 } else { 1.0 / 1.12 };
        self.camera.zoom_at(local, factor);
        cx.notify();
    }

    pub(in crate::editor) fn build_connection_preview(
        &self,
        live: &Flow,
    ) -> Option<ConnectionPreview> {
        let steps_map = step_by_id(live);
        match &self.mode {
            EditorMode::ConnectingLine { from, cursor_world } => {
                let from_step = steps_map.get(from.step.as_str())?;
                let start = end_point(from_step, from);
                let target_end = self.resolve_drop_end(*cursor_world, &from.step);
                let (end_pt, to_side, target_step) = if let Some(te) = target_end {
                    let ts = steps_map.get(te.step.as_str())?;
                    (end_point(ts, &te), te.side, Some(te.step))
                } else {
                    (*cursor_world, from.side.opposite(), None)
                };
                Some(ConnectionPreview {
                    path: orthogonal_path(start, from.side, end_pt, to_side, None),
                    target_step,
                })
            }
            EditorMode::ReconnectingLine {
                moving_from,
                fixed_end,
                cursor_world,
                ..
            } => {
                let fixed_step = steps_map.get(fixed_end.step.as_str())?;
                let fixed_pt = end_point(fixed_step, fixed_end);
                let target_end = self.resolve_drop_end(*cursor_world, &fixed_end.step);
                let (drag_pt, drag_side, target_step) = if let Some(te) = target_end {
                    let ts = steps_map.get(te.step.as_str())?;
                    (end_point(ts, &te), te.side, Some(te.step))
                } else {
                    (*cursor_world, fixed_end.side.opposite(), None)
                };
                let path = if *moving_from {
                    orthogonal_path(drag_pt, drag_side, fixed_pt, fixed_end.side, None)
                } else {
                    orthogonal_path(fixed_pt, fixed_end.side, drag_pt, drag_side, None)
                };
                Some(ConnectionPreview { path, target_step })
            }
            _ => None,
        }
    }
}
