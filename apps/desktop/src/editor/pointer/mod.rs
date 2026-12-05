//! Canvas pointer interaction, swimlane direct manipulation, `AutoConnect` hover/grace timers.

mod drag;
mod hit;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use flow_core::{End, Flow, Point, Side, frame_of, move_steps, resize_lane, resize_step};
use gpui::{Context, MouseButton, MouseDownEvent, Pixels, Point as GpuiPoint, Window};

use self::hit::CanvasHit;
pub(super) use self::hit::mode_cursor;
use super::FlowchartEditor;
use super::state::{EditorMode, HoverEffect, HoverEvent};
use crate::canvas_geom::{autoconnect_geometry, hit_step, is_side_occupied};
use crate::paint::minimap_transform;

/// Grace period (Rule D2) before hiding `AutoConnect` arrows after the pointer leaves.
const AUTOCONNECT_GRACE_MS: u64 = 500;

impl FlowchartEditor {
    /// Return a live view of the flow incorporating active drag/resize/lane-resize previews.
    pub(super) fn live_flow(&self) -> Flow {
        match &self.mode {
            EditorMode::DraggingSteps {
                live_positions,
                moved: true,
                ..
            } if !live_positions.is_empty() => move_steps(self.flow(), live_positions),
            EditorMode::ResizingStep {
                step_id, live_rect, ..
            } => resize_step(self.flow(), step_id, *live_rect),
            EditorMode::ResizingLane {
                lane_id,
                live_height,
                ..
            } => resize_lane(self.flow(), lane_id, *live_height),
            _ => self.flow().clone(),
        }
    }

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
        if self.mode.is_editing() {
            return;
        }
        let flow = self.flow();

        // If hovering an available arrow or its mini menu of the currently hovered step, keep alive.
        if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
            && let Some(step) = flow.steps.iter().find(|s| s.id == hovered_id)
        {
            for side in Side::ALL {
                if is_side_occupied(flow, &hovered_id, side) {
                    continue;
                }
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

    pub(super) fn pan_to_minimap_screen(&mut self, screen: GpuiPoint<Pixels>) {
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

        let world_pt = self.screen_to_world(event.position);

        // One classifier drives both this dispatch and the hover cursor (see `hit.rs`).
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
            } => {
                self.trigger_autoconnect(&step_id, side, Some(kind), window, cx);
                return;
            }
            CanvasHit::AutoConnectArrow { step_id, side } => {
                self.trigger_autoconnect(&step_id, side, None, window, cx);
                return;
            }
            CanvasHit::ResizeHandle {
                step_id,
                handle,
                rect,
            } => {
                self.mode = EditorMode::ResizingStep {
                    step_id,
                    handle,
                    start_rect: rect,
                    live_rect: rect,
                };
                cx.notify();
                return;
            }
            CanvasHit::SegmentGrip {
                line_id,
                grip,
                path,
            } => {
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
            CanvasHit::ConnectionPoint { step_id, side } => {
                self.selected_lane = None;
                self.mode = EditorMode::ConnectingLine {
                    from: End {
                        step: step_id,
                        side,
                        at: 0.5,
                    },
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
            CanvasHit::LaneDivider { lane_id, height } => {
                self.selection.clear();
                self.selected_lane = Some(lane_id.clone());
                self.sync_inspector_inputs(window, cx);
                self.mode = EditorMode::ResizingLane {
                    lane_id,
                    start_height: height,
                    start_world_y: world_pt.y,
                    live_height: height,
                };
                cx.notify();
                return;
            }
            CanvasHit::LaneHeader { lane_id, index } => {
                self.press_lane_header(lane_id, index, event, world_pt, window, cx);
                return;
            }
            CanvasHit::Empty => {
                // Empty lane body or pasteboard: clear selection and start marquee selection.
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

        // Step hit: select, double-click to edit, or drag single/multi steps.
        self.selected_lane = None;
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

        let initial_positions: HashMap<String, Point> = self
            .flow()
            .steps
            .iter()
            .filter(|s| self.selection.contains(&s.id))
            .map(|s| (s.id.clone(), Point::new(s.x, s.y)))
            .collect();
        self.mode = EditorMode::DraggingSteps {
            start_world: world_pt,
            live_positions: initial_positions.clone(),
            initial_positions,
            moved: false,
        };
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
