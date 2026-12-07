//! Strict-grid canvas pointer interaction, swimlane reordering, and `AutoConnect` hover timers.

mod drag;
mod drag_up;
mod hit;
mod scroll;

use std::collections::HashSet;
use std::time::Duration;

use flow_core::{
    End, Flow, MAX_HORIZONTAL_SPACING, MAX_MARGIN_SPACING, MIN_HORIZONTAL_SPACING,
    MIN_MARGIN_SPACING, Point, Side, Waypoint, add_line, frame_of, place_step,
    place_step_in_new_column, place_step_in_new_track, set_column_gap, set_left_margin,
    set_right_margin, set_row_gap, step_at_slot,
};
use gpui::{Context, MouseButton, MouseDownEvent, Pixels, Point as GpuiPoint, Window};

pub(super) use self::hit::{CanvasHit, mode_cursor, nearest_page_break_column};
use super::FlowchartEditor;
use super::state::{
    EditorMode, HeaderSelection, HorizontalGap, HoverEffect, HoverEvent, PageViewMode,
};
use crate::canvas_geom::{
    GridDropTarget, autoconnect_geometry, has_adjacent_lane, hit_drop_target, hit_step,
    is_side_occupied,
};
use crate::paint::minimap_transform;

/// Grace period before hiding `AutoConnect` arrows after the pointer leaves.
const AUTOCONNECT_GRACE_MS: u64 = 500;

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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_edit_and_sync(
            |f| Self::apply_horizontal_gap_to_flow(f, target, px),
            window,
            cx,
        );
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
        self.set_status(msg, false, cx);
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
        if self.mode.is_editing() || matches!(self.mode, EditorMode::ConnectingFromStep { .. }) {
            return;
        }
        let flow = self.flow();
        let cached = self.cached_full_layout();
        let layout = &*cached.layout;

        // If hovering an available arrow or its mini menu of the currently hovered step, keep alive.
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
                        cx,
                    );
                    return;
                }
            }
        }

        // Otherwise check if pointer is over a step.
        if let Some(step) = hit_step(flow, layout, world_pt) {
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

    /// First click on the header title or code selects it (format from the ribbon); a second
    /// click on the selected field or a double-click starts inline text editing.
    fn press_header(
        &mut self,
        field: HeaderSelection,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_selected = self.selected_header() == Some(field);
        self.selection.clear();
        self.selected_lane = None;
        self.update_chrome(|chrome| {
            chrome.selected_header = Some(field);
            chrome.selected_document = None;
        });
        self.sync_inspector_inputs(window, cx);
        if click_count >= 2 || already_selected {
            let key = match field {
                HeaderSelection::Title => "title",
                HeaderSelection::Code => "code",
            };
            self.begin_inline_header_edit(key, window, cx);
        }
        cx.notify();
    }

    /// Click on an attached Document callout shape: single-click selects it (so Delete removes
    /// just the document like in Visio); double-click edits its text inline.
    fn press_document(
        &mut self,
        step_id: String,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selection.clear();
        self.selected_lane = None;
        self.update_chrome(|chrome| {
            chrome.selected_header = None;
            chrome.selected_document = Some(step_id.clone());
        });
        self.sync_inspector_inputs(window, cx);
        if click_count >= 2 {
            self.begin_inline_document_edit(&step_id, window, cx);
        }
        cx.notify();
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
            let hit_target = match self.hit_canvas(event.position) {
                CanvasHit::Step(id) | CanvasHit::StepDocument(id) => Some(id),
                _ => None,
            };
            if let Some(target_id) = hit_target
                && target_id != from_step
            {
                let (next, added_id) =
                    add_line(self.flow(), End::auto(&from_step), End::auto(&target_id));
                if let Some(line_id) = added_id
                    && self.history_mut().push(next)
                {
                    self.selected_lane = None;
                    self.update_chrome(super::state::ChromeState::clear_aux_selections);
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
                    cx.notify();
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
                    self.dispatch_hover(HoverEvent::Clear, cx);
                    cx.notify();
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
                cx.notify();
                return;
            }
            CanvasHit::StepDocument(step_id) => {
                self.press_document(step_id, event.click_count, window, cx);
                return;
            }
            CanvasHit::LineLabel(line_id) => {
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.selected_lane = None;
                self.selection = HashSet::from([line_id.clone()]);
                self.sync_inspector_inputs(window, cx);
                if event.click_count >= 2 {
                    self.begin_inline_line_edit(&line_id, window, cx);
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
                cx.notify();
                return;
            }
            CanvasHit::Step(id) => id,
            CanvasHit::Line(line_id) => {
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.press_line(line_id, event, window, cx);
                return;
            }
            CanvasHit::LaneHeader { lane_id, index } => {
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.press_lane_header(lane_id, index, event, world_pt, window, cx);
                return;
            }
            CanvasHit::HeaderLogo => {
                if self.flow().logo.is_some() {
                    self.open_logo_menu(window, cx);
                } else {
                    self.action_replace_logo(cx);
                }
                return;
            }
            CanvasHit::HeaderTitle => {
                self.press_header(HeaderSelection::Title, event.click_count, window, cx);
                return;
            }
            CanvasHit::HeaderCode => {
                self.press_header(HeaderSelection::Code, event.click_count, window, cx);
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
            CanvasHit::HorizontalGap(target) => {
                if event.click_count >= 2 {
                    self.commit_horizontal_gap(target, None, window, cx);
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
                cx.notify();
                return;
            }
            CanvasHit::RowGap {
                lane_id,
                track,
                is_lane_bottom,
            } => {
                if event.click_count >= 2 {
                    let lid = lane_id.clone();
                    self.apply_edit_and_sync(|f| set_row_gap(f, &lid, track, None), window, cx);
                    self.set_status("Reset row spacing to global spacing.", false, cx);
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
                cx.notify();
                return;
            }
            CanvasHit::Empty => {
                // Double-clicking empty canvas space inside a swimlane drops the active shape
                // directly (snapping to the cell, inserting a column, or opening a new row).
                if event.click_count >= 2 {
                    let flow = self.flow().clone();
                    let cached = self.cached_full_layout();
                    let layout = &*cached.layout;
                    if let Some(target) = hit_drop_target(&flow, layout, world_pt) {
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
                            && self.history_mut().push(next)
                        {
                            self.selected_lane = None;
                            self.update_chrome(super::state::ChromeState::clear_aux_selections);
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
                    self.update_chrome(super::state::ChromeState::clear_aux_selections);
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
        self.update_chrome(super::state::ChromeState::clear_aux_selections);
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
