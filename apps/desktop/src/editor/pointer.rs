//! Canvas pointer interaction, `AutoConnect` hover/grace timers, and scroll zoom.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use flow_core::style::SNAP_GRID;
use flow_core::{
    End, Flow, Point, Rect, Side, add_line, add_step, end_point, frame_of, move_step, nearest_side,
    orthogonal_path, reconnect_line, resize_step, route_all_lines, set_bends, step_by_id,
};
use gpui::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point as GpuiPoint,
    ScrollDelta, ScrollEvent, Window,
};

use super::FlowchartEditor;
use super::state::{EditorMode, HoverEffect, HoverEvent};
use crate::canvas_geom::{
    apply_segment_drag, autoconnect_geometry, autoconnect_menu_items, hit_connection_point,
    hit_line, hit_line_endpoint, hit_resize_handle, hit_segment_grip, hit_step,
};
use crate::paint::{ConnectionPreview, minimap_bounds, minimap_transform};

/// Grace period (Rule D2) before hiding `AutoConnect` arrows after the pointer leaves.
const AUTOCONNECT_GRACE_MS: u64 = 500;

impl FlowchartEditor {
    /// Return a live view of the flow incorporating active drag/resize previews.
    pub(super) fn live_flow(&self) -> Flow {
        match &self.mode {
            EditorMode::DraggingSteps { live_positions, .. } if !live_positions.is_empty() => {
                let mut flow = self.flow().clone();
                for step in &mut flow.steps {
                    if let Some(&pos) = live_positions.get(&step.id) {
                        step.x = pos.x;
                        step.y = pos.y;
                    }
                }
                flow
            }
            EditorMode::ResizingStep {
                step_id, live_rect, ..
            } => {
                let mut flow = self.flow().clone();
                for step in &mut flow.steps {
                    if step.id == *step_id {
                        step.x = live_rect.x;
                        step.y = live_rect.y;
                        step.width = live_rect.width;
                        step.height = live_rect.height;
                    }
                }
                flow
            }
            _ => self.flow().clone(),
        }
    }

    fn dispatch_hover(&mut self, event: HoverEvent, cx: &mut Context<Self>) {
        let effects = self.hover.step(&mut self.hover_seq, event);
        for effect in effects {
            match effect {
                HoverEffect::ScheduleGraceHide(token) => {
                    cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(AUTOCONNECT_GRACE_MS))
                            .await;
                        let _ = weak.update(cx, |this, cx| {
                            this.dispatch_hover(HoverEvent::GraceExpired(token), cx);
                        });
                    })
                    .detach();
                }
                HoverEffect::Redraw => cx.notify(),
            }
        }
    }

    fn update_autoconnect_hover(&mut self, world_pt: Point, cx: &mut Context<Self>) {
        if self.mode.is_editing() {
            return;
        }
        let flow = self.flow();

        // If hovering an arrow or its mini menu of the currently hovered step, keep alive.
        if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
            && let Some(step) = flow.steps.iter().find(|s| s.id == hovered_id)
        {
            for side in Side::ALL {
                let geom = autoconnect_geometry(step, side, self.camera.zoom);
                let in_menu = self.hover.arrow() == Some((hovered_id.as_str(), side))
                    && geom.menu_rect.contains(world_pt);
                if geom.bridge_rect.contains(world_pt) || in_menu {
                    self.dispatch_hover(
                        HoverEvent::EnterArrow {
                            step_id: hovered_id,
                            side,
                        },
                        cx,
                    );
                    return;
                }
            }
        }

        // Otherwise check if pointer is over a step.
        if let Some(step) = hit_step(flow, world_pt) {
            let id = step.id.clone();
            self.dispatch_hover(HoverEvent::EnterStep(id), cx);
            return;
        }

        // Pointer left step and arrows: start grace delay (Rule D2).
        self.dispatch_hover(HoverEvent::PointerLeft, cx);
    }

    pub(super) fn screen_to_local(&self, screen: GpuiPoint<Pixels>) -> Point {
        Point::new(
            f64::from(screen.x - self.canvas_bounds.origin.x),
            f64::from(screen.y - self.canvas_bounds.origin.y),
        )
    }

    pub(super) fn screen_to_world(&self, screen: GpuiPoint<Pixels>) -> Point {
        self.camera.local_to_world(self.screen_to_local(screen))
    }

    fn pan_to_minimap_screen(&mut self, screen: GpuiPoint<Pixels>) {
        let frame = frame_of(self.flow());
        let tf = minimap_transform(self.canvas_bounds, &frame);
        let world_center = tf.screen_to_world(screen);
        let vw = f64::from(self.canvas_bounds.size.width);
        let vh = f64::from(self.canvas_bounds.size.height);
        self.camera.offset = Point::new(
            vw / 2.0 - world_center.x * self.camera.zoom,
            vh / 2.0 - world_center.y * self.camera.zoom,
        );
    }

    pub(super) fn on_canvas_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);

        // If currently editing inline text and user clicked outside, save first (Rule E2).
        if self.mode.is_editing() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }

        // Middle mouse or Space+left drag pans the viewport.
        if event.button == MouseButton::Middle
            || (event.button == MouseButton::Left && self.space_pan_held)
        {
            self.mode = EditorMode::Panning {
                last_screen: Point::new(f64::from(event.position.x), f64::from(event.position.y)),
            };
            cx.notify();
            return;
        }

        if event.button != MouseButton::Left {
            return;
        }

        // Check minimap click/drag first.
        if self.show_minimap() && minimap_bounds(self.canvas_bounds).contains(&event.position) {
            self.pan_to_minimap_screen(event.position);
            self.mode = EditorMode::DraggingMinimap;
            cx.notify();
            return;
        }

        let world_pt = self.screen_to_world(event.position);
        let flow = self.flow().clone();

        // 1. Check AutoConnect mini menu and arrow clicks.
        if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
            && let Some(step) = flow.steps.iter().find(|s| s.id == hovered_id)
        {
            for side in Side::ALL {
                let geom = autoconnect_geometry(step, side, self.camera.zoom);
                if self.hover.arrow() == Some((hovered_id.as_str(), side)) {
                    for (kind, item_rect) in autoconnect_menu_items(geom, self.camera.zoom) {
                        if item_rect.contains(world_pt) {
                            self.trigger_autoconnect(&hovered_id, side, Some(kind), window, cx);
                            return;
                        }
                    }
                }
                if geom.arrow_rect.contains(world_pt) {
                    self.trigger_autoconnect(&hovered_id, side, None, window, cx);
                    return;
                }
            }
        }

        // 2. Check selected step resize handles (Rule B6).
        if let Some(step_id) = self.single_selected_step_id()
            && let Some(step) = flow.steps.iter().find(|s| s.id == step_id)
            && let Some(handle) = hit_resize_handle(step, world_pt, self.camera.zoom)
        {
            self.mode = EditorMode::ResizingStep {
                step_id,
                handle,
                start_rect: step.rect(),
                live_rect: step.rect(),
            };
            cx.notify();
            return;
        }

        // 3. Check selected line middle-segment grips & endpoint reconnect handles (Rules C1, C6).
        let routed_paths = route_all_lines(&flow);
        if let Some(line_id) = self.single_selected_line_id()
            && let Some((line_idx, line)) =
                flow.lines.iter().enumerate().find(|(_, l)| l.id == line_id)
        {
            let path = routed_paths[line_idx].clone();
            if let Some(grip) = hit_segment_grip(&path, world_pt, self.camera.zoom) {
                self.mode = EditorMode::DraggingBend {
                    line_id,
                    segment: grip.segment,
                    vertical: grip.vertical,
                    base_path: path.clone(),
                    live_path: path,
                };
                cx.notify();
                return;
            }
            if let Some(moving_from) = hit_line_endpoint(&path, world_pt, self.camera.zoom) {
                let fixed_end = if moving_from {
                    line.to.clone()
                } else {
                    line.from.clone()
                };
                self.mode = EditorMode::ReconnectingLine {
                    line_id,
                    moving_from,
                    fixed_end,
                    cursor_world: world_pt,
                };
                cx.notify();
                return;
            }
        }

        // 4. Check step connection points to start dragging a new line (Rule C1).
        for step in flow.steps.iter().rev() {
            let show_ports =
                self.selection.contains(&step.id) || self.hover.step_id() == Some(step.id.as_str());
            if show_ports && let Some(side) = hit_connection_point(step, world_pt, self.camera.zoom)
            {
                self.mode = EditorMode::ConnectingLine {
                    from: End {
                        step: step.id.clone(),
                        side,
                        at: 0.5,
                    },
                    cursor_world: world_pt,
                };
                cx.notify();
                return;
            }
        }

        // 5. Check step hit (select, double-click to edit, or drag single/multi steps).
        if let Some(step) = hit_step(&flow, world_pt) {
            let id = step.id.clone();
            if event.click_count >= 2 {
                self.selection = HashSet::from([id.clone()]);
                self.sync_inspector_inputs(window, cx);
                self.begin_inline_edit(&id, window, cx);
                return;
            }
            if event.modifiers.shift {
                if self.selection.contains(&id) {
                    self.selection.remove(&id);
                } else {
                    self.selection.insert(id.clone());
                }
            } else if !self.selection.contains(&id) {
                self.selection = HashSet::from([id.clone()]);
            }
            self.sync_inspector_inputs(window, cx);

            let mut initial_positions = HashMap::new();
            for s in &flow.steps {
                if self.selection.contains(&s.id) {
                    initial_positions.insert(s.id.clone(), Point::new(s.x, s.y));
                }
            }
            self.mode = EditorMode::DraggingSteps {
                start_world: world_pt,
                live_positions: initial_positions.clone(),
                initial_positions,
                moved: false,
            };
            cx.notify();
            return;
        }

        // 6. Check line hit.
        if let Some(line_id) = hit_line(&flow, world_pt, self.camera.zoom) {
            if event.modifiers.shift {
                if self.selection.contains(&line_id) {
                    self.selection.remove(&line_id);
                } else {
                    self.selection.insert(line_id);
                }
            } else {
                self.selection = HashSet::from([line_id]);
            }
            self.sync_inspector_inputs(window, cx);
            cx.notify();
            return;
        }

        // 7. Empty canvas: start marquee box selection.
        if !event.modifiers.shift {
            self.selection.clear();
            self.sync_inspector_inputs(window, cx);
        }
        self.mode = EditorMode::MarqueeSelect {
            start_world: world_pt,
            current_world: world_pt,
            additive: event.modifiers.shift,
        };
        cx.notify();
    }

    pub(super) fn on_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_canvas = self.canvas_bounds.contains(&event.position);
        let world_pt = self.screen_to_world(event.position);

        match &mut self.mode {
            EditorMode::Idle => {
                if in_canvas {
                    self.update_autoconnect_hover(world_pt, cx);
                }
            }
            EditorMode::InlineEditing { .. } => {}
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
            EditorMode::DraggingMinimap => {
                self.pan_to_minimap_screen(event.position);
                cx.notify();
            }
        }
    }

    pub(super) fn on_global_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_idle() || self.mode.is_editing() {
            return;
        }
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
                    self.apply_edit_and_sync(
                        |flow| {
                            let mut next = flow.clone();
                            for (id, pos) in &live_positions {
                                next = move_step(&next, id, *pos);
                            }
                            next
                        },
                        window,
                        cx,
                    );
                }
            }
            EditorMode::ResizingStep {
                step_id, live_rect, ..
            } => {
                self.apply_edit_and_sync(|flow| resize_step(flow, &step_id, live_rect), window, cx);
            }
            EditorMode::ConnectingLine { from, .. } => {
                if let Some(target_end) = self.resolve_drop_end(world_pt, &from.step) {
                    let (next, added_id) = add_line(self.flow(), from, target_end);
                    if let Some(line_id) = added_id
                        && self.history.push(next)
                    {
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
                    // Rule D7: if dropped on an AutoConnect arrow, quick-add joined to that step.
                    let flow = self.flow().clone();
                    if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
                        && let Some(step) = flow.steps.iter().find(|s| s.id == hovered_id)
                    {
                        for side in Side::ALL {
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
                        self.selection = HashSet::from([new_id.clone()]);
                        self.reconcile_after_flow_change(Some(window), cx);
                        self.sync_inspector_inputs(window, cx);
                        self.begin_inline_edit(&new_id, window, cx);
                    }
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

    pub(super) fn on_canvas_scroll_wheel(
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

    pub(super) fn build_connection_preview(&self, live: &Flow) -> Option<ConnectionPreview> {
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
