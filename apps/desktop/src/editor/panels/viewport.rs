//! Custom GPUI canvas viewport, Visio swimlane overlay state assembly, and inline text editor.

use std::collections::HashSet;

use flow_core::{Rect, frame_of, lane_at, line_label_point, route_all_lines, step_toward};
use gpui::{
    Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Styled as _,
    canvas, div, px, rgb,
};
use gpui_component::input::Textarea;

use super::super::FlowchartEditor;
use super::super::pointer::mode_cursor;
use super::super::state::{EditorMode, InlineEditTarget};
use crate::paint::{CanvasPaintState, paint_canvas};
use crate::theme::{CARD, RADIUS_SM, RING, SPACE_1, shadow_popover};

impl FlowchartEditor {
    pub(in crate::editor) fn render_canvas_viewport(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let live = self.live_flow();
        let camera = self.camera;
        let selection = self.selection.clone();
        let selected_lane = self.selected_lane.clone();
        let editing_step = self.mode.editing_step_id().map(str::to_owned);
        let editing_lane = self.mode.editing_lane_id().map(str::to_owned);
        let hovered_step = self.hover.step_id().map(str::to_owned);
        let hovered_arrow = self.hover.arrow().map(|(id, side)| (id.to_owned(), side));
        let autoconnect_target = hovered_arrow
            .as_ref()
            .and_then(|(step_id, side)| step_toward(&live, step_id, *side).map(|s| s.id.clone()));
        let connection_preview = self.build_connection_preview(&live);

        // Visio-style green container border on the owning lane(s) of selected/dragged shapes.
        let mut active_container_lanes = HashSet::new();
        let mut dragging_over_lane = false;
        match &self.mode {
            EditorMode::DraggingSteps { moved: true, .. } => {
                dragging_over_lane = true;
                for step in &live.steps {
                    if selection.contains(&step.id) {
                        active_container_lanes.insert(step.lane.clone());
                    }
                }
            }
            EditorMode::DraggingPaletteShape {
                cursor_world: Some(pt),
                dragged: true,
                ..
            } => {
                dragging_over_lane = true;
                if let Some(lane) = lane_at(&live, pt.y) {
                    active_container_lanes.insert(lane.id.clone());
                }
            }
            _ => {
                for step in &live.steps {
                    if selection.contains(&step.id) {
                        active_container_lanes.insert(step.lane.clone());
                    }
                }
            }
        }

        // Visio-style orange horizontal insertion seam while reordering or inserting a swimlane.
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

        // Visio-style live blue ruler alignment ticks during drag or resize.
        let drag_ruler_bounds = match &self.mode {
            EditorMode::DraggingSteps { moved: true, .. } => {
                let mut bounds: Option<Rect> = None;
                for step in &live.steps {
                    if selection.contains(&step.id) {
                        let r = step.rect();
                        bounds = Some(match bounds {
                            None => r,
                            Some(acc) => {
                                let min_x = acc.x.min(r.x);
                                let min_y = acc.y.min(r.y);
                                let max_x = acc.right().max(r.right());
                                let max_y = acc.bottom().max(r.bottom());
                                Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
                            }
                        });
                    }
                }
                bounds
            }
            EditorMode::ResizingStep { live_rect, .. } => Some(*live_rect),
            EditorMode::DraggingPaletteShape {
                kind,
                cursor_world: Some(pt),
                dragged: true,
                ..
            } => {
                let (w, h) = kind.default_size();
                Some(Rect::new(pt.x - w / 2.0, pt.y - h / 2.0, w, h))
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
        let palette_ghost = match &self.mode {
            EditorMode::DraggingPaletteShape {
                kind,
                cursor_world: Some(pt),
                dragged: true,
                ..
            } => Some((*kind, *pt)),
            _ => None,
        };
        let live_bend_drag = match &self.mode {
            EditorMode::DraggingBend {
                line_id, live_path, ..
            } => Some((line_id.clone(), live_path.clone())),
            _ => None,
        };
        let show_minimap = self.show_minimap();
        let show_rulers = self.show_rulers();
        let show_grid = self.show_grid();
        let view_entity = cx.entity().downgrade();
        // Hover cursor applies over the canvas only; a drag cursor holds window-wide until release.
        let hover_cursor = self.hover_cursor();
        let drag_cursor = mode_cursor(&self.mode);

        let inline_overlay = self.mode.editing_target().and_then(|target| match target {
            InlineEditTarget::Step(step_id) => {
                let step = live.steps.iter().find(|s| s.id == *step_id)?;
                Some(camera.world_rect_to_local(step.rect()))
            }
            InlineEditTarget::Lane(lane_id) => {
                // Visio-style horizontal white box centered over the vertical swimlane header.
                let frame = frame_of(&live);
                let lane_box = frame.lanes.iter().find(|l| l.id == *lane_id)?;
                let hdr = camera.world_rect_to_local(lane_box.header);
                let box_w = 180.0;
                let box_h = 38.0;
                let cx = hdr.x + hdr.width / 2.0;
                let cy = hdr.y + hdr.height / 2.0;
                Some(Rect::new(
                    (cx - box_w / 2.0).max(8.0),
                    (cy - box_h / 2.0).max(8.0),
                    box_w,
                    box_h,
                ))
            }
            InlineEditTarget::Line(line_id) => {
                let idx = live.lines.iter().position(|l| l.id == *line_id)?;
                let paths = route_all_lines(&live);
                let anchor = line_label_point(&paths[idx])?;
                let local = camera.world_to_local(anchor);
                let box_w = 132.0;
                let box_h = 34.0;
                Some(Rect::new(
                    (local.x - box_w / 2.0).max(8.0),
                    (local.y - box_h / 2.0).max(8.0),
                    box_w,
                    box_h,
                ))
            }
        });

        div()
            .id("flowchart-canvas-viewport")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .cursor(hover_cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_canvas_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_canvas_mouse_down))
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
                            camera,
                            selection: &selection,
                            selected_lane: selected_lane.as_deref(),
                            active_container_lanes: &active_container_lanes,
                            dragging_over_lane,
                            lane_insert_index,
                            drag_ruler_bounds,
                            editing_step: editing_step.as_deref(),
                            editing_lane: editing_lane.as_deref(),
                            hovered_step: hovered_step.as_deref(),
                            hovered_arrow: hovered_arrow
                                .as_ref()
                                .map(|(id, side)| (id.as_str(), *side)),
                            autoconnect_target: autoconnect_target.as_deref(),
                            connection_preview: connection_preview.clone(),
                            marquee_world,
                            palette_ghost,
                            live_bend_drag: live_bend_drag
                                .as_ref()
                                .map(|(id, path)| (id.as_str(), path.clone())),
                            show_minimap,
                            show_rulers,
                            show_grid,
                        };
                        paint_canvas(bounds, &paint_state, window, cx);
                    },
                )
                .size_full(),
            )
            .children(inline_overlay.map(|rect| {
                let pad = f64::from(SPACE_1);
                div()
                    .absolute()
                    .left(px((rect.x + pad) as f32))
                    .top(px((rect.y + pad) as f32))
                    .w(px((rect.width - pad * 2.0).max(80.0) as f32))
                    .h(px((rect.height - pad * 2.0).max(36.0) as f32))
                    .bg(rgb(CARD))
                    .rounded(px(RADIUS_SM))
                    .border_2()
                    .border_color(rgb(RING))
                    .shadow(shadow_popover())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        Textarea::new(&self.inline_editor)
                            .appearance(false)
                            .h_full(),
                    )
            }))
    }
}
