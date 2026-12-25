//! Pointer drag progression across canvas, stencil rail, sheet tabs, zoom slider, and outline.

use flow_core::{
    MAX_LABEL_OFFSET_PX, MAX_VERTICAL_SPACING, MIN_VERTICAL_SPACING, Point, Waypoint,
    drag_path_segment, ordered_flow_rows,
};
use rune::Tx;

use super::super::FlowchartEditor;
use super::super::panels::SHEET_TAB_SCROLL_SLOT;
use super::super::state::{EditorMode, OUTLINE_SIDEBAR_SLOT, SHEET_TAB_DRAG_THRESHOLD_PX};
use super::hit::nearest_page_break_column;
use crate::canvas_geom::{
    GridDropTarget, hit_drop_target, hit_step, lane_insert_index_at, lane_reorder_target_index,
    row_at_world_y,
};

impl FlowchartEditor {
    /// Update the active drag mode from window-space pointer coordinates `[wx, wy]`.
    pub(in crate::editor) fn on_drag_move(&mut self, win: [f32; 2], tx: &mut Tx) {
        let in_canvas = self.window_point_in_canvas(win);
        let local = self.window_to_canvas_local(win);
        let world_pt = self.camera.local_to_world(local);
        let cached = self.cached_full_layout();
        let layout = &*cached.layout;

        match &mut self.mode {
            EditorMode::Idle
            | EditorMode::ConnectingFromStep { .. }
            | EditorMode::InlineEditing { .. } => {}
            EditorMode::Panning { last_screen } => {
                let curr = Point::new(f64::from(win[0]), f64::from(win[1]));
                self.camera
                    .pan(curr.x - last_screen.x, curr.y - last_screen.y);
                *last_screen = curr;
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
            }
            EditorMode::ConnectingLine { cursor_world, .. }
            | EditorMode::ReconnectingLine { cursor_world, .. } => {
                *cursor_world = world_pt;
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
                    *current_offset = next;
                }
            }
            EditorMode::MarqueeSelect { current_world, .. } => {
                *current_world = world_pt;
            }
            EditorMode::DraggingPaletteShape {
                start_screen,
                target,
                cursor_world,
                dragged,
                ..
            } => {
                let curr = Point::new(f64::from(win[0]), f64::from(win[1]));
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
                    self.update_autoconnect_hover(world_pt, tx);
                }
            }
            EditorMode::DraggingPaletteLane {
                start_screen,
                cursor_world,
                insert_index,
                dragged,
            } => {
                let curr = Point::new(f64::from(win[0]), f64::from(win[1]));
                if curr.distance(*start_screen) > 4.0 {
                    *dragged = true;
                }
                *cursor_world = in_canvas.then_some(world_pt);
                *insert_index = in_canvas.then(|| lane_insert_index_at(layout, world_pt.y));
            }
            EditorMode::DraggingPaletteDocument {
                start_screen,
                target_step,
                cursor_world,
                dragged,
            } => {
                let curr = Point::new(f64::from(win[0]), f64::from(win[1]));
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
                *current_gap = (f64::from(*initial_gap) + delta)
                    .round()
                    .clamp(f64::from(min_px), f64::from(max_px))
                    as u16;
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
                *current_gap = (f64::from(*initial_gap) + scaled_delta).round().clamp(
                    f64::from(MIN_VERTICAL_SPACING),
                    f64::from(MAX_VERTICAL_SPACING),
                ) as u16;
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
                        if start_lane != ns_lane
                            || *start_track != *ns_track
                            || end_lane != ne_lane
                            || *end_track != *ne_track
                        {
                            start_lane.clone_from(ns_lane);
                            *start_track = *ns_track;
                            end_lane.clone_from(ne_lane);
                            *end_track = *ne_track;
                            *moved = true;
                        }
                    }
                }
            }
            EditorMode::DraggingMinimap => {
                self.pan_to_minimap_local(local);
            }
            EditorMode::DraggingZoomSlider {
                track_left,
                track_width,
            } => {
                let left = *track_left;
                let width = *track_width;
                self.set_zoom_from_slider_x(f64::from(win[0]), left, width);
            }
            EditorMode::DraggingPageBreak { target_col, .. } => {
                if let Some(col) = nearest_page_break_column(layout, world_pt.x) {
                    *target_col = col;
                }
            }
            EditorMode::DraggingSheetTab {
                start_screen_x,
                insert_index,
                moved,
                ..
            } => {
                let sx = f64::from(win[0]);
                if (sx - *start_screen_x).abs() >= SHEET_TAB_DRAG_THRESHOLD_PX {
                    *moved = true;
                }
                if *moved {
                    let count = self.sheets.len();
                    *insert_index = self
                        .slots
                        .get(&SHEET_TAB_SCROLL_SLOT)
                        .and_then(|scroll| scroll.drag_target(count, win));
                }
            }
            EditorMode::ResizingOutlineSidebar {
                start_screen_x,
                initial_width,
            } => {
                let delta = (*start_screen_x - f64::from(win[0])) as f32;
                let next_w = *initial_width + delta;
                self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
                    state.set_width(next_w);
                });
            }
            EditorMode::DraggingOutlineRow {
                step_id,
                start_screen_y,
                moved,
                ..
            } => {
                let sy = f64::from(win[1]);
                if (sy - *start_screen_y).abs() >= 5.0 {
                    *moved = true;
                }
                if *moved {
                    let sid = step_id.clone();
                    let next_target = self.outline_hit_swap_target(win, &sid);
                    if let EditorMode::DraggingOutlineRow { target_step, .. } = &mut self.mode {
                        *target_step = next_target;
                    }
                }
            }
        }
    }
}
