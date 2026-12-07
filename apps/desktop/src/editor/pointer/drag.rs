//! Pointer drag progression, strict-grid mouse-up commits, scroll zoom, and live connection preview.

use flow_core::{
    MAX_LABEL_OFFSET_PX, MAX_VERTICAL_SPACING, MIN_VERTICAL_SPACING, Point, Waypoint,
    drag_path_segment, ordered_flow_rows,
};
use gpui::{Context, MouseMoveEvent, Window};

use super::super::FlowchartEditor;
use super::super::panels::SHEET_TAB_SCROLL_SLOT;
use super::super::state::{EditorMode, OUTLINE_SIDEBAR_SLOT, SHEET_TAB_DRAG_THRESHOLD_PX};
use super::hit::nearest_page_break_column;
use crate::canvas_geom::{
    GridDropTarget, hit_drop_target, hit_step, lane_insert_index_at, lane_reorder_target_index,
    row_at_world_y,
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
            EditorMode::DraggingLineLabel {
                start_world,
                initial_offset,
                current_offset,
                moved,
                ..
            } => {
                let dx = (world_pt.x - start_world.x).round() as i32;
                let dy = (world_pt.y - start_world.y).round() as i32;
                if *moved || dx.abs() >= 2 || dy.abs() >= 2 {
                    *moved = true;
                    let next = Waypoint::new(
                        initial_offset
                            .x
                            .saturating_add(dx)
                            .clamp(-MAX_LABEL_OFFSET_PX, MAX_LABEL_OFFSET_PX),
                        initial_offset
                            .y
                            .saturating_add(dy)
                            .clamp(-MAX_LABEL_OFFSET_PX, MAX_LABEL_OFFSET_PX),
                    );
                    if *current_offset != next {
                        *current_offset = next;
                        cx.notify();
                    }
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
}
