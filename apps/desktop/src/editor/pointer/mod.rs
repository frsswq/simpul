//! Strict-grid canvas pointer interaction, swimlane reordering, and `AutoConnect` hover timers.

mod drag;
mod drag_up;
mod hit;
mod scroll;

use std::collections::HashSet;

use flow_core::{
    Flow, MAX_HORIZONTAL_SPACING, MAX_MARGIN_SPACING, MIN_HORIZONTAL_SPACING, MIN_MARGIN_SPACING,
    Point, Side, Waypoint, add_line, frame_of, set_column_gap, set_left_margin, set_right_margin,
    set_row_gap,
};
use rune::{Drag, Phase, PointerButton, PointerEvent, Tx};

pub(super) use self::hit::{CanvasHit, mode_cursor, nearest_page_break_column};
use super::FlowchartEditor;
use super::state::{
    EditorMode, HeaderSelection, HorizontalGap, HoverEffect, HoverEvent, PageViewMode,
};
use crate::canvas_geom::{
    GridDropTarget, autoconnect_geometry, has_adjacent_lane, hit_step, is_side_occupied,
};
use crate::paint::minimap_screen_to_world;

/// Grace period (seconds) before hiding `AutoConnect` arrows after the pointer leaves.
const AUTOCONNECT_GRACE_SECS: f64 = 0.500;

impl FlowchartEditor {
    pub(in crate::editor) fn effective_horizontal_gap(flow: &Flow, target: HorizontalGap) -> u16 {
        match target {
            HorizontalGap::LeftMargin => flow.spacing.effective_left_margin_px(),
            HorizontalGap::Column(col) => flow.spacing.effective_col_gap_px(col),
            HorizontalGap::RightMargin => flow.spacing.effective_right_margin_px(),
        }
    }

    pub(super) const fn horizontal_gap_bounds(target: HorizontalGap) -> (u16, u16) {
        match target {
            HorizontalGap::LeftMargin | HorizontalGap::RightMargin => {
                (MIN_MARGIN_SPACING, MAX_MARGIN_SPACING)
            }
            HorizontalGap::Column(_) => (MIN_HORIZONTAL_SPACING, MAX_HORIZONTAL_SPACING),
        }
    }

    pub(in crate::editor) fn apply_horizontal_gap_to_flow(
        flow: &Flow,
        target: HorizontalGap,
        px: Option<u16>,
    ) -> Flow {
        match target {
            HorizontalGap::LeftMargin => set_left_margin(flow, px),
            HorizontalGap::Column(col) => set_column_gap(flow, col, px),
            HorizontalGap::RightMargin => set_right_margin(flow, px),
        }
    }

    pub(in crate::editor) fn commit_horizontal_gap(
        &mut self,
        target: HorizontalGap,
        px: Option<u16>,
        tx: Option<&mut Tx>,
    ) {
        self.apply_edit_and_sync(|f| Self::apply_horizontal_gap_to_flow(f, target, px), tx);
        let msg = match (target, px) {
            (HorizontalGap::LeftMargin, None) => "Reset left margin to global spacing.".to_owned(),
            (HorizontalGap::RightMargin, None) => {
                "Reset right margin to global spacing.".to_owned()
            }
            (HorizontalGap::Column(col), None) => {
                format!("Reset column {} gap to global spacing.", col + 1)
            }
            (HorizontalGap::LeftMargin, Some(_)) => {
                let effective = self.flow().spacing.effective_left_margin_px();
                format!("Left margin set to {effective} px.")
            }
            (HorizontalGap::RightMargin, Some(_)) => {
                let effective = self.flow().spacing.effective_right_margin_px();
                format!("Right margin set to {effective} px.")
            }
            (HorizontalGap::Column(col), Some(_)) => {
                let effective = self.flow().spacing.effective_col_gap_px(col);
                format!("Column {} gap set to {effective} px.", col + 1)
            }
        };
        self.set_status(msg, false);
    }

    pub(super) fn dispatch_hover(&mut self, event: HoverEvent, mut tx: Option<&mut Tx>) {
        let effects = self.hover.step(&mut self.hover_seq, event);
        for effect in effects {
            match effect {
                HoverEffect::ScheduleGraceHide(token) => {
                    let now = tx.as_ref().map_or(self.last_clock, |t| t.clock());
                    let due = now + AUTOCONNECT_GRACE_SECS;
                    self.pending_hover_grace = Some((token, due));
                    if let Some(t) = tx.as_deref_mut() {
                        t.wake_at(due);
                    }
                }
                HoverEffect::Redraw => {}
            }
        }
    }

    /// Expire pending `AutoConnect` grace-hide timers deterministically from `poll`.
    pub(super) fn poll_hover_grace(&mut self, clock: f64, tx: &mut Tx) -> bool {
        if let Some((token, due)) = self.pending_hover_grace {
            if clock >= due {
                self.pending_hover_grace = None;
                self.dispatch_hover(HoverEvent::GraceExpired(token), Some(tx));
                return true;
            }
            tx.wake_at(due);
        }
        false
    }

    pub(super) fn update_autoconnect_hover(&mut self, world_pt: Point, tx: &mut Tx) {
        if self.mode.is_editing() || matches!(self.mode, EditorMode::ConnectingFromStep { .. }) {
            return;
        }
        let flow = self.flow();
        let cached = self.cached_full_layout();
        let layout = &*cached.layout;

        if let Some(hovered_id) = self.hover.step_id().map(str::to_owned)
            && let Some(step_rect) = layout.step_rect(&hovered_id)
        {
            for side in Side::ALL {
                if is_side_occupied(flow, layout, &hovered_id, side) {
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
                        Some(tx),
                    );
                    return;
                }
            }
        }

        if let Some(step) = hit_step(flow, layout, world_pt) {
            let id = step.id.clone();
            self.dispatch_hover(HoverEvent::EnterStep(id), Some(tx));
            return;
        }

        self.dispatch_hover(HoverEvent::PointerLeft, Some(tx));
    }

    /// Convert a window-space point `[wx, wy]` into canvas-local coordinates.
    pub(super) fn window_to_canvas_local(&self, win: [f32; 2]) -> Point {
        Point::new(
            f64::from(win[0] - self.canvas_rect[0]),
            f64::from(win[1] - self.canvas_rect[1]),
        )
    }

    /// True if a window-space point `[wx, wy]` lies inside the canvas viewport rect.
    pub(super) fn window_point_in_canvas(&self, win: [f32; 2]) -> bool {
        let [cx, cy, cw, ch] = self.canvas_rect;
        cw > 1.0
            && ch > 1.0
            && win[0] >= cx
            && win[0] <= cx + cw
            && win[1] >= cy
            && win[1] <= cy + ch
    }

    pub(super) fn pan_to_minimap_local(&mut self, local: Point) {
        let active = self.displayed_flow();
        let frame = frame_of(&active);
        let world_center = minimap_screen_to_world(
            self.canvas_rect[2],
            self.canvas_rect[3],
            &frame,
            local.x as f32,
            local.y as f32,
        );
        let vw = f64::from(self.canvas_rect[2]);
        let vh = f64::from(self.canvas_rect[3]);
        self.camera.offset = Point::new(
            vw / 2.0 - world_center.x * self.camera.zoom,
            vh / 2.0 - world_center.y * self.camera.zoom,
        );
    }

    pub(super) fn on_canvas_pointer_move(&mut self, ev: PointerEvent, tx: &mut Tx) {
        if ev.w > 1.0 && ev.h > 1.0 {
            self.canvas_rect = [ev.window_x - ev.x, ev.window_y - ev.y, ev.w, ev.h];
        }
        let local = Point::new(f64::from(ev.x), f64::from(ev.y));
        let world_pt = self.camera.local_to_world(local);
        match self.mode {
            EditorMode::Idle | EditorMode::ConnectingFromStep { .. } => {
                self.update_autoconnect_hover(world_pt, tx);
                self.refresh_hover_cursor(local);
            }
            EditorMode::InlineEditing { .. } => {
                self.refresh_hover_cursor(local);
            }
            _ => {}
        }
    }

    /// Unified Rune `on_drag` handler for the canvas viewport (Primary + Middle buttons).
    pub(super) fn on_canvas_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
        if drag.w > 1.0 && drag.h > 1.0 {
            self.canvas_rect = [
                drag.window[0] - drag.x,
                drag.window[1] - drag.y,
                drag.w,
                drag.h,
            ];
        }
        match drag.phase {
            Phase::Down => self.on_canvas_mouse_down(drag, tx),
            Phase::Move => self.on_drag_move(drag.window, tx),
            Phase::Up => {
                if drag.cancelled() {
                    self.mode = EditorMode::Idle;
                } else {
                    self.on_drag_up(drag.window, tx);
                }
            }
        }
    }

    fn press_header(&mut self, field: HeaderSelection, clicks: u32, tx: &mut Tx) {
        let already_selected = self.selected_header() == Some(field);
        self.selection.clear();
        self.selected_lane = None;
        self.update_chrome(|chrome| {
            chrome.selected_header = Some(field);
            chrome.selected_document = None;
        });
        self.sync_inspector_inputs();
        if clicks >= 2 || already_selected {
            let key = match field {
                HeaderSelection::Title => "title",
                HeaderSelection::Code => "code",
            };
            self.begin_inline_header_edit(key, tx);
        }
    }

    fn press_document(&mut self, step_id: String, clicks: u32, tx: &mut Tx) {
        self.selection.clear();
        self.selected_lane = None;
        self.update_chrome(|chrome| {
            chrome.selected_header = None;
            chrome.selected_document = Some(step_id.clone());
        });
        self.sync_inspector_inputs();
        if clicks >= 2 {
            self.begin_inline_document_edit(&step_id, tx);
        }
    }

    fn on_canvas_mouse_down(&mut self, drag: &Drag, tx: &mut Tx) {
        tx.blur();
        self.close_popovers();

        if self.mode.is_editing() {
            let value = self.inline_editor.text.clone();
            self.commit_inline_edit(Some(value), Some(tx));
        }

        let button = tx.button();
        if button == PointerButton::Middle
            || (button == PointerButton::Primary && self.space_pan_held)
        {
            self.mode = EditorMode::Panning {
                last_screen: Point::new(f64::from(drag.window[0]), f64::from(drag.window[1])),
            };
            return;
        }
        if button != PointerButton::Primary {
            return;
        }

        let local = Point::new(f64::from(drag.x), f64::from(drag.y));
        let world_pt = self.camera.local_to_world(local);
        let clicks = drag.clicks;

        if self.page_view_mode() != PageViewMode::All {
            if self.point_in_minimap(local) {
                self.pan_to_minimap_local(local);
                self.mode = EditorMode::DraggingMinimap;
                return;
            }
            self.set_page_view_mode(PageViewMode::All);
            self.set_status("Returned to All Pages view for editing.", false);
            return;
        }

        if let EditorMode::ConnectingFromStep { from_step } = self.mode.clone() {
            self.mode = EditorMode::Idle;
            let hit_target = match self.hit_canvas(local) {
                CanvasHit::Step(id) | CanvasHit::StepDocument(id) => Some(id),
                _ => None,
            };
            if let Some(target_id) = hit_target
                && target_id != from_step
            {
                let (next, added_id) = add_line(
                    self.flow(),
                    flow_core::End::auto(&from_step),
                    flow_core::End::auto(&target_id),
                );
                if let Some(line_id) = added_id
                    && self.history_mut().push(next)
                {
                    self.selected_lane = None;
                    self.update_chrome(super::state::ChromeState::clear_aux_selections);
                    self.selection = HashSet::from([line_id]);
                    self.reconcile_after_flow_change(Some(tx));
                    self.sync_inspector_inputs();
                    self.set_status("Connected shapes.", false);
                } else {
                    self.set_status("Those two shapes are already connected.", false);
                }
            } else {
                self.set_status("Cancelled connect mode.", false);
            }
            return;
        }

        let step_id = match self.hit_canvas(local) {
            CanvasHit::Minimap => {
                self.pan_to_minimap_local(local);
                self.mode = EditorMode::DraggingMinimap;
                return;
            }
            CanvasHit::AutoConnectMenuItem {
                step_id,
                side,
                kind,
                same_lane,
            } => {
                self.trigger_autoconnect_shape(&step_id, side, kind, same_lane, tx);
                return;
            }
            CanvasHit::AutoConnectArrow { step_id, side } => {
                if drag.press_mods.alt && matches!(side, Side::Top | Side::Bottom) {
                    let kind = self.quick_kind;
                    self.chain_same_lane_and_edit(&step_id, side == Side::Bottom, kind, None, tx);
                } else {
                    self.trigger_autoconnect_click(&step_id, side, tx);
                }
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
                return;
            }
            CanvasHit::LineSegmentHandle {
                line_id,
                seg_idx,
                horizontal,
            } => {
                let flow = self.flow();
                let cached = self.cached_full_layout();
                let layout = &*cached.layout;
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
                }
                return;
            }
            CanvasHit::StepSpanHandle { step_id, bottom } => {
                let span_info = self.flow().steps.iter().find(|s| s.id == step_id).map(|s| {
                    (
                        s.lane.clone(),
                        s.track,
                        s.effective_end_lane().to_owned(),
                        s.effective_end_track(),
                    )
                });
                if let Some((start_lane, start_track, end_lane, end_track)) = span_info {
                    self.selected_lane = None;
                    self.mode = EditorMode::ResizingStepSpan {
                        step_id,
                        dragging_bottom: bottom,
                        start_lane,
                        start_track,
                        end_lane,
                        end_track,
                        moved: false,
                    };
                    self.dispatch_hover(HoverEvent::Clear, Some(tx));
                }
                return;
            }
            CanvasHit::ConnectionPoint {
                step_id,
                side,
                anchor,
            } => {
                self.selected_lane = None;
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.mode = EditorMode::ConnectingLine {
                    from_step: step_id,
                    from_side: Some(side),
                    from_anchor: anchor,
                    cursor_world: world_pt,
                };
                return;
            }
            CanvasHit::StepDocument(step_id) => {
                self.press_document(step_id, clicks, tx);
                return;
            }
            CanvasHit::LineLabel(line_id) => {
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.selected_lane = None;
                self.selection = HashSet::from([line_id.clone()]);
                self.sync_inspector_inputs();
                if clicks >= 2 {
                    self.begin_inline_line_edit(&line_id, tx);
                } else if let Some(line) = self.flow().lines.iter().find(|l| l.id == line_id) {
                    let initial_offset = line.label_offset.unwrap_or(Waypoint::new(0, 0));
                    self.mode = EditorMode::DraggingLineLabel {
                        line_id,
                        start_world: world_pt,
                        initial_offset,
                        current_offset: initial_offset,
                        moved: false,
                    };
                }
                return;
            }
            CanvasHit::Step(id) => id,
            CanvasHit::Line(line_id) => {
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.selected_lane = None;
                if drag.press_mods.shift {
                    if !self.selection.remove(&line_id) {
                        self.selection.insert(line_id.clone());
                    }
                } else {
                    self.selection = HashSet::from([line_id.clone()]);
                }
                self.sync_inspector_inputs();
                if clicks >= 2 {
                    self.begin_inline_line_edit(&line_id, tx);
                }
                return;
            }
            CanvasHit::LaneHeader { lane_id, index } => {
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.selection.clear();
                self.selected_lane = Some(lane_id.clone());
                self.sync_inspector_inputs();
                if clicks >= 2 {
                    self.begin_inline_lane_edit(&lane_id, tx);
                } else {
                    self.mode = EditorMode::ReorderingLane {
                        lane_id,
                        start_world_y: world_pt.y,
                        target_index: index,
                        moved: false,
                    };
                }
                return;
            }
            CanvasHit::HeaderLogo => {
                if self.flow().logo.is_some() {
                    self.open_logo_menu();
                } else {
                    self.action_replace_logo(tx);
                }
                return;
            }
            CanvasHit::HeaderTitle => {
                self.press_header(HeaderSelection::Title, clicks, tx);
                return;
            }
            CanvasHit::HeaderCode => {
                self.press_header(HeaderSelection::Code, clicks, tx);
                return;
            }
            CanvasHit::PageBreak(col) => {
                self.mode = EditorMode::DraggingPageBreak {
                    original_col: col,
                    target_col: col,
                };
                return;
            }
            CanvasHit::HorizontalGap(target) => {
                if clicks >= 2 {
                    self.commit_horizontal_gap(target, None, Some(tx));
                    return;
                }
                let initial_gap = Self::effective_horizontal_gap(self.flow(), target);
                self.mode = EditorMode::ResizingColumnGap {
                    target,
                    start_world_x: world_pt.x,
                    initial_gap,
                    current_gap: initial_gap,
                    moved: false,
                };
                return;
            }
            CanvasHit::RowGap {
                lane_id,
                track,
                is_lane_bottom,
            } => {
                if clicks >= 2 {
                    let lid = lane_id.clone();
                    self.apply_edit_and_sync(|f| set_row_gap(f, &lid, track, None), Some(tx));
                    self.set_status("Reset row spacing to global spacing.", false);
                    return;
                }
                let initial_gap = self.flow().spacing.effective_row_gap_px(&lane_id, track);
                self.mode = EditorMode::ResizingRowGap {
                    lane_id,
                    track,
                    start_world_y: world_pt.y,
                    initial_gap,
                    current_gap: initial_gap,
                    is_lane_bottom,
                    moved: false,
                };
                return;
            }
            CanvasHit::Empty => {
                if !drag.press_mods.shift {
                    self.selection.clear();
                    self.selected_lane = None;
                    self.update_chrome(super::state::ChromeState::clear_aux_selections);
                    self.sync_inspector_inputs();
                }
                self.mode = EditorMode::MarqueeSelect {
                    start_world: world_pt,
                    current_world: world_pt,
                    additive: drag.press_mods.shift,
                };
                return;
            }
        };

        // Clicked a step body: select (or toggle with Shift), double-click to edit, else start drag.
        self.selected_lane = None;
        self.update_chrome(super::state::ChromeState::clear_aux_selections);
        if drag.press_mods.shift {
            if !self.selection.remove(&step_id) {
                self.selection.insert(step_id.clone());
            }
            self.sync_inspector_inputs();
            return;
        }
        if !self.selection.contains(&step_id) {
            self.selection = HashSet::from([step_id.clone()]);
            self.sync_inspector_inputs();
        }
        if clicks >= 2 {
            self.begin_inline_edit(&step_id, tx);
            return;
        }
        if let Some(step) = self.flow().steps.iter().find(|s| s.id == step_id) {
            let start_slot = step.slot();
            let step_ids: HashSet<String> = self
                .selection
                .iter()
                .filter(|id| self.flow().steps.iter().any(|s| s.id == **id))
                .cloned()
                .collect();
            self.mode = EditorMode::MovingSteps {
                anchor_id: step_id,
                step_ids,
                start_slot: start_slot.clone(),
                target: GridDropTarget::Cell(start_slot),
                moved: false,
            };
            self.dispatch_hover(HoverEvent::Clear, Some(tx));
        }
    }
}
