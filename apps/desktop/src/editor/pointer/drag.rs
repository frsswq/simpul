//! Pointer drag progression, strict-grid mouse-up commits, scroll zoom, and live connection preview.

use std::collections::HashSet;

use flow_core::{
    ComputedLayout, DEFAULT_MAX_COLS_PER_PAGE, End, Flow, Point, Rect, Side, add_line,
    best_sides_between, drag_path_segment, end_point_rect, insert_lane_at, layout_flow,
    move_page_break, move_step_to_new_column, move_step_to_new_track, move_step_to_slot,
    move_steps_by_delta, nearest_side_rect, orthogonal_path, place_step, place_step_in_new_column,
    place_step_in_new_track, reconnect_line, reorder_lane, set_line_via, step_at_slot,
};
use gpui::{Context, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, Window};

use super::super::FlowchartEditor;
use super::super::state::EditorMode;
use super::hit::nearest_page_break_column;
use crate::canvas_geom::{
    GridDropTarget, autoconnect_geometry, has_adjacent_lane, hit_connection_point, hit_drop_target,
    hit_step, is_side_occupied, lane_insert_index_at, lane_reorder_target_index,
};
use crate::paint::ConnectionPreview;

/// Visio-style drop classification for connector drawing and reconnecting.
enum DropTarget {
    /// Dropped directly on a connection point: locks to that port (Visio static glue).
    StaticPort { step_id: String, side: Side },
    /// Dropped on a shape body: resolves port dynamically (Visio dynamic glue).
    DynamicBody { step_id: String, preview_side: Side },
}

impl DropTarget {
    fn into_end(self) -> End {
        match self {
            Self::StaticPort { step_id, side } => End::with_side(step_id, side),
            Self::DynamicBody { step_id, .. } => End::auto(step_id),
        }
    }
}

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
        let layout = layout_flow(&flow_snapshot);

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
                if let Some(next_target) = hit_drop_target(&flow_snapshot, &layout, world_pt) {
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
                *target_index = lane_reorder_target_index(&layout, lane_id, world_pt.y);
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
                    hit_drop_target(&flow_snapshot, &layout, world_pt)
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
                *insert_index = in_canvas.then(|| lane_insert_index_at(&layout, world_pt.y));
                cx.notify();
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
                if let Some(next_col) = nearest_page_break_column(&layout, world_pt.x)
                    && *target_col != next_col
                {
                    *target_col = next_col;
                    cx.notify();
                }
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
            | EditorMode::DraggingZoomSlider { .. } => {}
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
                ..
            } => {
                let layout = layout_flow(self.flow());
                if let Some(target) = self.resolve_drop_target(&layout, world_pt, &from_step) {
                    let from_end = match from_side {
                        Some(side) => End::with_side(&from_step, side),
                        None => End::auto(&from_step),
                    };
                    let to_end = target.into_end();
                    let (next, added_id) = add_line(self.flow(), from_end, to_end);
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
                let layout = layout_flow(self.flow());
                if let Some(target) = self.resolve_drop_target(&layout, world_pt, &fixed_end.step) {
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
                    let layout = layout_flow(self.flow());
                    for step in &self.history.current().steps {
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
                    let layout = layout_flow(&flow);
                    // If dropped on an available AutoConnect arrow, chain directly onto that step.
                    if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
                        && let Some(step_rect) = layout.step_rect(&hovered_id)
                    {
                        for side in Side::ALL {
                            if is_side_occupied(&flow, &layout, &hovered_id, side) {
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
                        target.or_else(|| hit_drop_target(&flow, &layout, world_pt))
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
                            && self.history.push(next)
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

    fn resolve_drop_target(
        &self,
        layout: &ComputedLayout,
        world_pt: Point,
        excluded_step: &str,
    ) -> Option<DropTarget> {
        let flow = self.flow();
        for step in flow.steps.iter().rev() {
            if step.id == excluded_step {
                continue;
            }
            if let Some(rect) = layout.step_rect(&step.id)
                && let Some(side) = hit_connection_point(rect, world_pt, self.camera.zoom)
            {
                return Some(DropTarget::StaticPort {
                    step_id: step.id.clone(),
                    side,
                });
            }
        }
        if let Some(step) = hit_step(flow, layout, world_pt)
            && step.id != excluded_step
            && let Some(rect) = layout.step_rect(&step.id)
        {
            let preview_side = nearest_side_rect(rect, world_pt);
            return Some(DropTarget::DynamicBody {
                step_id: step.id.clone(),
                preview_side,
            });
        }
        None
    }

    pub(in crate::editor) fn set_zoom_from_slider_x(
        &mut self,
        screen_x: f64,
        track_left: f64,
        track_width: f64,
    ) {
        if track_width <= 1.0 {
            return;
        }
        let ratio = ((screen_x - track_left) / track_width).clamp(0.0, 1.0);
        let target_zoom = 0.25 + ratio * 2.25;
        let center = Point::new(
            f64::from(self.canvas_bounds.size.width) / 2.0,
            f64::from(self.canvas_bounds.size.height) / 2.0,
        );
        if self.camera.zoom > 0.0 {
            self.camera.zoom_at(center, target_zoom / self.camera.zoom);
        }
    }

    pub(in crate::editor) fn on_canvas_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let local = self.screen_to_local(event.position);
        let zoom_modifier = event.modifiers.control || event.modifiers.platform;
        match event.delta {
            ScrollDelta::Pixels(pixels) => {
                let dx = f64::from(pixels.x);
                let dy = f64::from(pixels.y);
                if dx.abs() < 0.01 && dy.abs() < 0.01 {
                    return;
                }
                if zoom_modifier {
                    // Pinch-to-zoom or Ctrl/Cmd + trackpad: smooth exponential zoom around cursor.
                    let factor = (dy.clamp(-120.0, 120.0) * 0.006).exp();
                    self.camera.zoom_at(local, factor);
                } else {
                    // Two-finger trackpad scroll pans the canvas smoothly in both axes.
                    self.camera.pan(dx, dy);
                }
            }
            ScrollDelta::Lines(lines) => {
                let lx = f64::from(lines.x);
                let ly = f64::from(lines.y);
                if lx.abs() < 0.001 && ly.abs() < 0.001 {
                    return;
                }
                if event.modifiers.shift && !zoom_modifier {
                    self.camera.pan(ly * 48.0 + lx * 48.0, 0.0);
                } else {
                    // Discrete mouse wheel zooms smoothly scaled by notch count.
                    let factor = 1.12_f64.powf(ly.clamp(-4.0, 4.0));
                    self.camera.zoom_at(local, factor);
                }
            }
        }
        cx.notify();
    }

    pub(in crate::editor) fn build_connection_preview(
        &self,
        live: &Flow,
    ) -> Option<ConnectionPreview> {
        let layout = layout_flow(live);
        match &self.mode {
            EditorMode::ConnectingLine {
                from_step,
                from_side,
                cursor_world,
            } => {
                let from_rect = layout.step_rect(from_step)?;
                let side = from_side.unwrap_or_else(|| nearest_side_rect(from_rect, *cursor_world));
                let start = end_point_rect(from_rect, side);
                let target = self.resolve_drop_target(&layout, *cursor_world, from_step);
                let (end_pt, to_side, target_step) = match target {
                    Some(DropTarget::StaticPort { step_id, side: ts }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        (end_point_rect(ts_rect, ts), ts, Some(step_id))
                    }
                    Some(DropTarget::DynamicBody {
                        step_id,
                        preview_side,
                    }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let ts_side = match (
                            live.steps.iter().find(|s| s.id == *from_step),
                            live.steps.iter().find(|s| s.id == step_id),
                        ) {
                            (Some(fs), Some(ts)) => best_sides_between(live, fs, ts).1,
                            _ => preview_side,
                        };
                        (end_point_rect(ts_rect, ts_side), ts_side, Some(step_id))
                    }
                    None => (*cursor_world, side.opposite(), None),
                };
                Some(ConnectionPreview {
                    path: orthogonal_path(start, side, end_pt, to_side, None),
                    target_step,
                })
            }
            EditorMode::ReconnectingLine {
                moving_from,
                fixed_end,
                cursor_world,
                ..
            } => {
                let fixed_rect = layout.step_rect(&fixed_end.step)?;
                let fixed_side = fixed_end
                    .side
                    .unwrap_or_else(|| nearest_side_rect(fixed_rect, *cursor_world));
                let fixed_pt = end_point_rect(fixed_rect, fixed_side);
                let target = self.resolve_drop_target(&layout, *cursor_world, &fixed_end.step);
                let (drag_pt, drag_side, target_step) = match target {
                    Some(DropTarget::StaticPort { step_id, side: ts }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        (end_point_rect(ts_rect, ts), ts, Some(step_id))
                    }
                    Some(DropTarget::DynamicBody {
                        step_id,
                        preview_side,
                    }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let ts_side = match (
                            live.steps.iter().find(|s| s.id == fixed_end.step),
                            live.steps.iter().find(|s| s.id == step_id),
                        ) {
                            (Some(fixed_step), Some(other_step)) => {
                                if *moving_from {
                                    best_sides_between(live, other_step, fixed_step).0
                                } else {
                                    best_sides_between(live, fixed_step, other_step).1
                                }
                            }
                            _ => preview_side,
                        };
                        (end_point_rect(ts_rect, ts_side), ts_side, Some(step_id))
                    }
                    None => (*cursor_world, fixed_side.opposite(), None),
                };
                let path = if *moving_from {
                    orthogonal_path(drag_pt, drag_side, fixed_pt, fixed_side, None)
                } else {
                    orthogonal_path(fixed_pt, fixed_side, drag_pt, drag_side, None)
                };
                Some(ConnectionPreview { path, target_step })
            }
            _ => None,
        }
    }
}
