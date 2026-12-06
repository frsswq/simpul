//! Strict-grid canvas pointer interaction, swimlane reordering, and `AutoConnect` hover timers.

mod drag;
mod hit;

use std::collections::HashSet;
use std::time::Duration;

use flow_core::{
    End, Point, Side, add_line, frame_of, layout_flow, place_step, place_step_in_new_column,
    place_step_in_new_track, step_at_slot,
};
use gpui::{Context, MouseButton, MouseDownEvent, Pixels, Point as GpuiPoint, Window};

pub(super) use self::hit::{CanvasHit, mode_cursor, nearest_page_break_column};
use super::FlowchartEditor;
use super::state::{EditorMode, HoverEffect, HoverEvent, PageViewMode};
use crate::canvas_geom::{
    GridDropTarget, autoconnect_geometry, has_adjacent_lane, hit_drop_target, hit_step,
    is_side_occupied,
};
use crate::paint::minimap_transform;

/// Grace period before hiding `AutoConnect` arrows after the pointer leaves.
const AUTOCONNECT_GRACE_MS: u64 = 500;

impl FlowchartEditor {
    pub(super) fn dispatch_hover(&mut self, event: HoverEvent, cx: &mut Context<Self>) {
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

    pub(super) fn update_autoconnect_hover(&mut self, world_pt: Point, cx: &mut Context<Self>) {
        if self.mode.is_editing() || matches!(self.mode, EditorMode::ConnectingFromStep { .. }) {
            return;
        }
        let flow = self.flow();
        let layout = layout_flow(flow);

        // If hovering an available arrow or its mini menu of the currently hovered step, keep alive.
        if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
            && let Some(step_rect) = layout.step_rect(&hovered_id)
        {
            for side in Side::ALL {
                if is_side_occupied(flow, &layout, &hovered_id, side) {
                    continue;
                }
                let has_same_lane = has_adjacent_lane(flow, &hovered_id, side);
                let geom = autoconnect_geometry(step_rect, side, has_same_lane, self.camera.zoom);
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
        if let Some(step) = hit_step(flow, &layout, world_pt) {
            let id = step.id.clone();
            self.dispatch_hover(HoverEvent::EnterStep(id), cx);
            return;
        }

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

    pub(super) fn pan_to_minimap_screen(&mut self, screen: GpuiPoint<Pixels>) {
        let active = self.displayed_flow();
        let frame = frame_of(&active);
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
        self.close_popovers();

        // If currently editing inline text and user clicked outside, save first.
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

        // Single-page print preview uses rebased column indices; return to `All` before editing.
        if self.page_view_mode() != PageViewMode::All {
            if self.show_minimap()
                && crate::paint::minimap_bounds(self.canvas_bounds).contains(&event.position)
            {
                self.pan_to_minimap_screen(event.position);
                self.mode = EditorMode::DraggingMinimap;
                cx.notify();
                return;
            }
            self.set_page_view(PageViewMode::All, cx);
            self.set_status("Returned to All Pages view for editing.", false, cx);
            return;
        }

        // Handle keyboard connect mode (`C`): click any target step to connect, else cancel.
        if let EditorMode::ConnectingFromStep { from_step } = self.mode.clone() {
            self.mode = EditorMode::Idle;
            if let CanvasHit::Step(target_id) = self.hit_canvas(event.position)
                && target_id != from_step
            {
                let (next, added_id) =
                    add_line(self.flow(), End::auto(&from_step), End::auto(&target_id));
                if let Some(line_id) = added_id
                    && self.history.push(next)
                {
                    self.selected_lane = None;
                    self.selection = HashSet::from([line_id]);
                    self.reconcile_after_flow_change(Some(window), cx);
                    self.sync_inspector_inputs(window, cx);
                    self.set_status("Connected shapes.", false, cx);
                } else {
                    self.set_status("Those two shapes are already connected.", false, cx);
                }
            } else {
                self.set_status("Cancelled connect mode.", false, cx);
            }
            cx.notify();
            return;
        }

        let world_pt = self.screen_to_world(event.position);

        let id = match self.hit_canvas(event.position) {
            CanvasHit::Minimap => {
                self.pan_to_minimap_screen(event.position);
                self.mode = EditorMode::DraggingMinimap;
                cx.notify();
                return;
            }
            CanvasHit::AutoConnectMenuItem {
                step_id,
                side,
                kind,
                same_lane,
            } => {
                self.trigger_autoconnect(&step_id, side, Some(kind), same_lane, window, cx);
                return;
            }
            CanvasHit::AutoConnectArrow { step_id, side } => {
                self.trigger_autoconnect(&step_id, side, None, event.modifiers.alt, window, cx);
                return;
            }
            CanvasHit::LineEndpoint {
                line_id,
                moving_from,
                fixed_end,
            } => {
                self.mode = EditorMode::ReconnectingLine {
                    line_id,
                    moving_from,
                    fixed_end,
                    cursor_world: world_pt,
                };
                cx.notify();
                return;
            }
            CanvasHit::LineSegmentHandle {
                line_id,
                seg_idx,
                horizontal,
            } => {
                let flow = self.flow();
                let layout = layout_flow(flow);
                if let Some((line_idx, line)) =
                    flow.lines.iter().enumerate().find(|(_, l)| l.id == line_id)
                    && let Some(path) = layout.line_paths.get(line_idx)
                    && let Some(&(from_side, to_side)) = layout.resolved_ends.get(line_idx)
                {
                    self.mode = EditorMode::DraggingLineSegment {
                        line_id,
                        seg_idx,
                        horizontal,
                        initial_path: path.clone(),
                        from_side,
                        to_side,
                        preview_via: line.via.clone(),
                        moved: false,
                    };
                    cx.notify();
                }
                return;
            }
            CanvasHit::ConnectionPoint { step_id, side } => {
                self.selected_lane = None;
                self.mode = EditorMode::ConnectingLine {
                    from_step: step_id,
                    from_side: Some(side),
                    cursor_world: world_pt,
                };
                cx.notify();
                return;
            }
            CanvasHit::Step(id) => id,
            CanvasHit::Line(line_id) => {
                self.press_line(line_id, event, window, cx);
                return;
            }
            CanvasHit::LaneHeader { lane_id, index } => {
                self.press_lane_header(lane_id, index, event, world_pt, window, cx);
                return;
            }
            CanvasHit::HeaderLogo => {
                self.open_logo_menu(window, cx);
                return;
            }
            CanvasHit::HeaderTitle => {
                self.begin_inline_header_edit("title", window, cx);
                return;
            }
            CanvasHit::HeaderCode => {
                self.begin_inline_header_edit("code", window, cx);
                return;
            }
            CanvasHit::PageBreak(col) => {
                self.mode = EditorMode::DraggingPageBreak {
                    original_col: col,
                    target_col: col,
                };
                cx.notify();
                return;
            }
            CanvasHit::Empty => {
                // Double-clicking empty canvas space inside a swimlane drops the active shape
                // directly (snapping to the cell, inserting a column, or opening a new row).
                if event.click_count >= 2 {
                    let flow = self.flow().clone();
                    let layout = layout_flow(&flow);
                    if let Some(target) = hit_drop_target(&flow, &layout, world_pt) {
                        let kind = self.quick_kind;
                        let (next, added) = match target {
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
                        return;
                    }
                }
                if !event.modifiers.shift {
                    self.selection.clear();
                    self.selected_lane = None;
                    self.sync_inspector_inputs(window, cx);
                }
                self.mode = EditorMode::MarqueeSelect {
                    start_world: world_pt,
                    current_world: world_pt,
                    additive: event.modifiers.shift,
                };
                cx.notify();
                return;
            }
        };

        // Step hit: select, double-click to edit, or drag to a spatial grid drop target.
        self.selected_lane = None;
        let anchor_slot = self
            .flow()
            .steps
            .iter()
            .find(|s| s.id == id)
            .map(flow_core::Step::slot);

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

        if self.selection.contains(&id)
            && let Some(start_slot) = anchor_slot
        {
            let step_ids: HashSet<String> = self
                .flow()
                .steps
                .iter()
                .filter(|s| self.selection.contains(&s.id))
                .map(|s| s.id.clone())
                .collect();
            if !step_ids.is_empty() && step_ids.contains(&id) {
                self.mode = EditorMode::MovingSteps {
                    anchor_id: id,
                    step_ids,
                    target: GridDropTarget::Cell(start_slot.clone()),
                    start_slot,
                    moved: false,
                };
            }
        }
        cx.notify();
    }

    /// Line hit: double-click to edit the label inline, single-click to select.
    fn press_line(
        &mut self,
        line_id: String,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_lane = None;
        if event.click_count >= 2 {
            self.selection = HashSet::from([line_id.clone()]);
            self.sync_inspector_inputs(window, cx);
            self.begin_inline_line_edit(&line_id, window, cx);
            return;
        }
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
    }

    /// Swimlane header hit: double-click to rename, drag to reorder, click to select.
    fn press_lane_header(
        &mut self,
        lane_id: String,
        lane_index: usize,
        event: &MouseDownEvent,
        world_pt: Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selection.clear();
        self.selected_lane = Some(lane_id.clone());
        self.sync_inspector_inputs(window, cx);
        if event.click_count >= 2 {
            self.begin_inline_lane_edit(&lane_id, window, cx);
            return;
        }
        self.mode = EditorMode::ReorderingLane {
            lane_id,
            start_world_y: world_pt.y,
            target_index: lane_index,
            moved: false,
        };
        cx.notify();
    }
}
