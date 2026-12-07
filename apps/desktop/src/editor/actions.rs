//! GPUI editor actions, command registry metadata, strict-grid keyboard authoring,
//! inline editing, and `AutoConnect` triggers.

use std::collections::HashSet;

use flow_core::{
    Point, Rect, Side, StepKind, Workbook, chain_step, chain_step_same_lane, compact_grid,
    connect_toward, frame_of, new_flow, remove_items, remove_lane, rename_lane, renumber,
    set_document, set_field, set_label, step_toward, update_step_text,
};
use gpui::{Context, KeyDownEvent, Window, actions};

use super::FlowchartEditor;
use super::state::{
    CONTEXT_MENU_SLOT, ContextMenuState, DRAFT_SLOT, DiscardIntent, EditorMode, HeaderSelection,
    HorizontalGap, HoverEvent, InlineEditTarget, ToolbarMenu,
};

actions!(
    flowchart,
    [
        Undo,
        Redo,
        SelectAll,
        CopySelected,
        CutSelected,
        PasteClipboard,
        DuplicateSelected,
        DeleteSelected,
        StartConnectMode,
        OpenCommandPalette,
        NewFlow,
        OpenFlow,
        SaveFlow,
        SaveFlowAs,
        ExportDrawio,
        ExportVsdx,
        ExportPdf,
        ExportSvg,
        ExportPng,
        ZoomIn,
        ZoomOut,
        ZoomFit,
        ToggleMinimap,
        ToggleOutline,
        TogglePerfHud,
        RenumberSteps,
        CompactGrid,
        EditSelectedStep,
        CancelAction,
        Quit,
    ]
);

impl FlowchartEditor {
    pub(super) fn action_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            cx.notify();
            return;
        }
        if self.mode.is_editing() {
            return;
        }
        if self.history_mut().undo() {
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    pub(super) fn action_redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            cx.notify();
            return;
        }
        if self.mode.is_editing() {
            return;
        }
        if self.history_mut().redo() {
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    pub(super) fn action_delete(
        &mut self,
        _: &DeleteSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            cx.notify();
            return;
        }
        if self.mode.is_editing()
            || self.outline_is_editing_text()
            || self.ribbon_input_is_focused(window, cx)
        {
            return;
        }
        if let Some(step_id) = self.selected_document() {
            self.update_chrome(|chrome| chrome.selected_document = None);
            self.apply_edit_and_sync(|flow| set_document(flow, &step_id, None), window, cx);
            return;
        }
        if let Some(lane_id) = self.selected_lane.clone() {
            if self.flow().lanes.len() <= 1 {
                self.set_status("A flowchart must keep at least one swimlane.", false, cx);
                return;
            }
            self.selected_lane = None;
            self.apply_edit_and_sync(|flow| remove_lane(flow, &lane_id), window, cx);
            return;
        }
        if self.selection.is_empty() {
            return;
        }
        let ids = self.selection.clone();
        self.selection.clear();
        self.apply_edit_and_sync(|flow| remove_items(flow, &ids), window, cx);
    }

    pub(super) fn action_quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.request_discard_or_proceed(DiscardIntent::CloseWindow, window, cx);
    }

    pub(super) fn action_new(&mut self, _: &NewFlow, window: &mut Window, cx: &mut Context<Self>) {
        self.request_discard_or_proceed(DiscardIntent::NewFlow, window, cx);
    }

    pub(super) fn execute_new_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_draft_autosave();
        self.close_popovers();
        let fresh = Workbook::from_single_flow(new_flow("sop"), None);
        self.slots.update(&DRAFT_SLOT, |state| {
            state.active_draft_id = None;
        });
        self.replace_workbook(fresh, None, Some(window), cx);
        self.needs_initial_fit = true;
        self.focus_handle.focus(window, cx);
        self.sync_inspector_inputs(window, cx);
        self.set_status("Created a new Cross-Functional Flowchart.", false, cx);
    }

    pub(super) fn action_zoom_in(
        &mut self,
        _: &ZoomIn,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let center = Point::new(
            f64::from(self.canvas_bounds.size.width) / 2.0,
            f64::from(self.canvas_bounds.size.height) / 2.0,
        );
        self.camera.zoom_at(center, 1.2);
        cx.notify();
    }

    pub(super) fn action_zoom_out(
        &mut self,
        _: &ZoomOut,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let center = Point::new(
            f64::from(self.canvas_bounds.size.width) / 2.0,
            f64::from(self.canvas_bounds.size.height) / 2.0,
        );
        self.camera.zoom_at(center, 1.0 / 1.2);
        cx.notify();
    }

    pub(super) fn action_zoom_fit(
        &mut self,
        _: &ZoomFit,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fit_view();
        cx.notify();
    }

    pub(super) fn action_toggle_minimap(
        &mut self,
        _: &ToggleMinimap,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_chrome(|chrome| {
            chrome.show_minimap = !chrome.show_minimap;
        });
        cx.notify();
    }

    pub(super) fn action_toggle_outline(
        &mut self,
        _: &ToggleOutline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_outline_sidebar(window, cx);
    }

    pub(super) fn action_toggle_perf_hud(
        &mut self,
        _: &TogglePerfHud,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(perf) = self.perf_handle() {
            perf.toggle_visible();
            cx.notify();
        }
    }

    pub(super) fn action_renumber(
        &mut self,
        _: &RenumberSteps,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_edit_and_sync(renumber, window, cx);
        self.set_status("Numbered shapes in flow order.", false, cx);
    }

    pub(super) fn action_compact_grid(
        &mut self,
        _: &CompactGrid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_edit_and_sync(compact_grid, window, cx);
        self.set_status("Removed empty grid columns and rows.", false, cx);
    }

    pub(super) fn action_edit_selected(
        &mut self,
        _: &EditSelectedStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.mode.is_idle() || self.outline_is_editing_text() {
            return;
        }
        if let Some(step_id) = self.single_selected_step_id() {
            self.begin_inline_edit(&step_id, window, cx);
        } else if let Some(step_id) = self.selected_document() {
            self.begin_inline_document_edit(&step_id, window, cx);
        } else if let Some(lane_id) = self.selected_lane.clone() {
            self.begin_inline_lane_edit(&lane_id, window, cx);
        } else if let Some(line_id) = self.single_selected_line_id() {
            self.begin_inline_line_edit(&line_id, window, cx);
        } else if let Some(hdr) = self.selected_header() {
            let key = match hdr {
                HeaderSelection::Title => "title",
                HeaderSelection::Code => "code",
            };
            self.begin_inline_header_edit(key, window, cx);
        }
    }

    pub(super) fn action_cancel(
        &mut self,
        _: &CancelAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_command_palette_open() {
            self.close_command_palette(window, cx);
            return;
        }
        if self
            .slots
            .get(&CONTEXT_MENU_SLOT)
            .is_some_and(super::state::ContextMenuState::is_open)
        {
            self.slots
                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
            cx.notify();
            return;
        }
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            cx.notify();
            return;
        }
        if self.outline_has_interaction() {
            self.cancel_outline_interaction(window, cx);
            return;
        }
        if self.mode.is_editing() {
            self.commit_inline_edit(None, window, cx);
            return;
        }
        if !self.mode.is_idle() {
            self.mode = EditorMode::Idle;
            self.set_status("Cancelled.", false, cx);
            cx.notify();
            return;
        }
        if !self.selection.is_empty()
            || self.selected_lane.is_some()
            || self.selected_header().is_some()
            || self.selected_document().is_some()
        {
            self.selection.clear();
            self.selected_lane = None;
            self.update_chrome(super::state::ChromeState::clear_aux_selections);
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    pub(super) fn fit_view(&mut self) {
        let active_flow = self.displayed_flow();
        let frame = frame_of(&active_flow);
        let vw = f64::from(self.canvas_bounds.size.width).max(120.0);
        let vh = f64::from(self.canvas_bounds.size.height).max(120.0);
        self.camera.fit_rect(
            vw,
            vh,
            Rect::new(-24.0, -24.0, frame.width + 48.0, frame.height + 48.0),
            36.0,
        );
    }

    // --- Fast strict-grid keyboard authoring ---

    pub(super) fn handle_grid_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_handle.is_focused(window) || self.mode.is_editing() {
            return;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.platform {
            return;
        }
        let key = event.keystroke.key.as_str();

        // Alt + Up/Down on a selected step adds a new top or bottom row inside the same swimlane.
        if mods.alt {
            if self.mode.is_idle()
                && matches!(key, "up" | "down")
                && let Some(step_id) = self.single_selected_step_id()
            {
                self.chain_same_lane_and_edit(
                    &step_id,
                    key == "down",
                    StepKind::Process,
                    None,
                    window,
                    cx,
                );
            }
            return;
        }

        if key == "space" {
            self.space_pan_held = true;
            cx.notify();
            return;
        }

        if !self.mode.is_idle() {
            return;
        }

        // Shift + Up/Down on a selected step hands off to the adjacent swimlane immediately.
        if mods.shift
            && matches!(key, "up" | "down")
            && let Some(step_id) = self.single_selected_step_id()
        {
            let side = if key == "down" {
                Side::Bottom
            } else {
                Side::Top
            };
            self.chain_and_edit(&step_id, side, StepKind::Process, None, window, cx);
            return;
        }

        // Arrow keys navigate selection to the nearest shape in that direction.
        if matches!(key, "left" | "right" | "up" | "down") {
            self.navigate_step_selection(key, window, cx);
            return;
        }

        // Enter / Tab: chain a new Process step to the right, or edit selected lane/line/header.
        if matches!(key, "enter" | "tab") {
            if let Some(step_id) = self.single_selected_step_id() {
                self.chain_and_edit(&step_id, Side::Right, StepKind::Process, None, window, cx);
            } else if let Some(step_id) = self.selected_document() {
                self.begin_inline_document_edit(&step_id, window, cx);
            } else if let Some(lane_id) = self.selected_lane.clone() {
                self.begin_inline_lane_edit(&lane_id, window, cx);
            } else if let Some(line_id) = self.single_selected_line_id() {
                self.begin_inline_line_edit(&line_id, window, cx);
            } else if let Some(hdr) = self.selected_header() {
                let field = match hdr {
                    HeaderSelection::Title => "title",
                    HeaderSelection::Code => "code",
                };
                self.begin_inline_header_edit(field, window, cx);
            }
            return;
        }

        // Decision quick branches (`Y` = Yes right, `N` = No down).
        if matches!(key, "y" | "n")
            && let Some(step_id) = self.single_selected_step_id()
            && self
                .flow()
                .steps
                .iter()
                .any(|s| s.id == step_id && s.kind == StepKind::Decision)
        {
            let (side, lbl) = if key == "y" {
                (Side::Right, "Yes")
            } else {
                (Side::Bottom, "No")
            };
            self.chain_and_edit(
                &step_id,
                side,
                StepKind::Process,
                Some(lbl.to_owned()),
                window,
                cx,
            );
            return;
        }

        // `C`: enter click-to-connect mode from the selected step.
        if key == "c"
            && let Some(step_id) = self.single_selected_step_id()
        {
            let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
            self.mode = EditorMode::ConnectingFromStep { from_step: step_id };
            self.set_status(
                "Click a target shape to connect, or press Escape to cancel.",
                false,
                cx,
            );
            cx.notify();
            return;
        }

        // Single-key shape shortcuts (`P` Process, `D` Decision, `S` Subprocess, `T` Start/End).
        let maybe_kind = match key {
            "p" => Some(StepKind::Process),
            "d" => Some(StepKind::Decision),
            "s" => Some(StepKind::Subprocess),
            "t" | "e" => Some(if self.single_selected_step_id().is_some() {
                StepKind::End
            } else {
                StepKind::Start
            }),
            _ => None,
        };
        if let Some(kind) = maybe_kind
            && let Some(step_id) = self.single_selected_step_id()
        {
            self.chain_and_edit(&step_id, Side::Right, kind, None, window, cx);
        }
    }

    fn navigate_step_selection(&mut self, dir: &str, window: &mut Window, cx: &mut Context<Self>) {
        let side = match dir {
            "left" => Side::Left,
            "right" => Side::Right,
            "up" => Side::Top,
            "down" => Side::Bottom,
            _ => return,
        };
        let next_id = if let Some(cur_id) = self.single_selected_step_id() {
            step_toward(self.flow(), &cur_id, side).map(|s| s.id.clone())
        } else if let Some(doc_step_id) = self.selected_document() {
            step_toward(self.flow(), &doc_step_id, side)
                .map(|s| s.id.clone())
                .or(Some(doc_step_id))
        } else {
            self.flow().steps.first().map(|s| s.id.clone())
        };
        if let Some(step_id) = next_id {
            self.selected_lane = None;
            self.update_chrome(super::state::ChromeState::clear_aux_selections);
            self.selection = HashSet::from([step_id]);
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    fn chain_and_edit(
        &mut self,
        from_id: &str,
        side: Side,
        kind: StepKind,
        label: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        let (next, maybe_id) = chain_step(self.flow(), from_id, side, kind, label);
        let Some(new_id) = maybe_id else {
            return;
        };
        if self.history_mut().push(next) {
            self.selected_lane = None;
            self.selection = HashSet::from([new_id.clone()]);
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            self.begin_inline_edit(&new_id, window, cx);
            cx.notify();
        }
    }

    fn chain_same_lane_and_edit(
        &mut self,
        from_id: &str,
        below: bool,
        kind: StepKind,
        label: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        let (next, maybe_id) = chain_step_same_lane(self.flow(), from_id, below, kind, label);
        let Some(new_id) = maybe_id else {
            return;
        };
        if self.history_mut().push(next) {
            self.selected_lane = None;
            self.selection = HashSet::from([new_id.clone()]);
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            self.begin_inline_edit(&new_id, window, cx);
            cx.notify();
        }
    }

    // --- Inline text editing for steps, swimlane headers, and connector labels ---

    pub(super) fn begin_inline_edit(
        &mut self,
        step_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(step) = self.flow().steps.iter().find(|s| s.id == step_id) else {
            return;
        };
        let text = step.text.clone();
        self.selected_lane = None;
        self.update_chrome(super::state::ChromeState::clear_aux_selections);
        self.selection = HashSet::from([step_id.to_owned()]);
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::Step(step_id.to_owned()),
        };
        self.focus_inline_editor(text, window, cx);
    }

    pub(super) fn begin_inline_document_edit(
        &mut self,
        step_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(step) = self.flow().steps.iter().find(|s| s.id == step_id) else {
            return;
        };
        if !step.kind.allows_document() {
            return;
        }
        let doc_text = step.document.clone().unwrap_or_default();
        let has_doc = step.document.is_some();
        self.selection.clear();
        self.selected_lane = None;
        self.update_chrome(|chrome| {
            chrome.selected_header = None;
            chrome.selected_document = has_doc.then(|| step_id.to_owned());
        });
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::StepDocument(step_id.to_owned()),
        };
        self.focus_inline_editor(doc_text, window, cx);
    }

    pub(super) fn begin_inline_lane_edit(
        &mut self,
        lane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(lane) = self.flow().lanes.iter().find(|l| l.id == lane_id) else {
            return;
        };
        let name = lane.name.clone();
        self.selection.clear();
        self.selected_lane = Some(lane_id.to_owned());
        self.update_chrome(super::state::ChromeState::clear_aux_selections);
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::Lane(lane_id.to_owned()),
        };
        self.focus_inline_editor(name, window, cx);
    }

    pub(super) fn begin_inline_line_edit(
        &mut self,
        line_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(line) = self.flow().lines.iter().find(|l| l.id == line_id) else {
            return;
        };
        let label = line.label.clone().unwrap_or_default();
        self.selected_lane = None;
        self.update_chrome(super::state::ChromeState::clear_aux_selections);
        self.selection = HashSet::from([line_id.to_owned()]);
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::Line(line_id.to_owned()),
        };
        self.focus_inline_editor(label, window, cx);
    }

    pub(super) fn begin_inline_header_edit(
        &mut self,
        field_key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self
            .flow()
            .fields
            .get(field_key)
            .cloned()
            .unwrap_or_default();
        self.selection.clear();
        self.selected_lane = None;
        self.update_chrome(|chrome| chrome.selected_document = None);
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::HeaderField(field_key.to_owned()),
        };
        self.focus_inline_editor(value, window, cx);
    }

    pub(super) fn begin_inline_gap_edit(
        &mut self,
        target: HorizontalGap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = Self::effective_horizontal_gap(self.flow(), target).to_string();
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::HorizontalGap(target),
        };
        self.focus_inline_editor(value, window, cx);
    }

    pub(super) fn focus_inline_editor(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        self.inline_editor.update(cx, |state, cx| {
            state.set_value(value, window, cx);
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        // A double-click starts editing inside its own mouse-down, and the canvas takes focus
        // back while that event finishes. Focus and select again after the event, so typing
        // replaces the text exactly as it does after F2.
        cx.defer_in(window, |this, window, cx| {
            if this.mode.editing_target().is_some() {
                this.inline_editor.update(cx, |state, cx| {
                    state.focus(window, cx);
                    state.select_all(window, cx);
                });
            }
        });
        cx.notify();
    }

    pub(super) fn commit_inline_edit(
        &mut self,
        new_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.mode.take_inline_editing() else {
            return;
        };
        if let Some(raw) = new_text {
            let trimmed = raw.trim().to_owned();
            match target {
                InlineEditTarget::Step(step_id) => {
                    if !trimmed.is_empty() {
                        self.apply_edit_and_sync(
                            |flow| update_step_text(flow, &step_id, trimmed.clone()),
                            window,
                            cx,
                        );
                    }
                }
                InlineEditTarget::StepDocument(step_id) => {
                    let doc = (!trimmed.is_empty()).then_some(trimmed);
                    self.apply_edit_and_sync(
                        |flow| set_document(flow, &step_id, doc.clone()),
                        window,
                        cx,
                    );
                }
                InlineEditTarget::Lane(lane_id) => {
                    if !trimmed.is_empty() {
                        self.apply_edit_and_sync(
                            |flow| rename_lane(flow, &lane_id, trimmed.clone()),
                            window,
                            cx,
                        );
                    }
                }
                InlineEditTarget::Line(line_id) => {
                    let label = (!trimmed.is_empty()).then_some(trimmed);
                    self.apply_edit_and_sync(
                        |flow| set_label(flow, &line_id, label.clone()),
                        window,
                        cx,
                    );
                }
                InlineEditTarget::HeaderField(field_key) => {
                    self.apply_edit_and_sync(
                        |flow| set_field(flow, &field_key, trimmed.clone()),
                        window,
                        cx,
                    );
                }
                InlineEditTarget::HorizontalGap(target) => {
                    let digits = trimmed.trim_end_matches("px").trim_end_matches("PX").trim();
                    if digits.is_empty() {
                        self.commit_horizontal_gap(target, None, window, cx);
                    } else if let Ok(parsed) = digits.parse::<u16>()
                        && parsed != Self::effective_horizontal_gap(self.flow(), target)
                    {
                        self.commit_horizontal_gap(target, Some(parsed), window, cx);
                    }
                }
                InlineEditTarget::SheetTab(index) => {
                    self.apply_sheet_rename(index, trimmed, cx);
                }
            }
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    // --- AutoConnect trigger (grid-snapped chaining or connecting) ---

    pub(super) fn trigger_autoconnect(
        &mut self,
        from_id: &str,
        side: Side,
        explicit_kind: Option<StepKind>,
        same_lane: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        if same_lane && matches!(side, Side::Top | Side::Bottom) {
            let kind = explicit_kind.unwrap_or(self.quick_kind);
            self.chain_same_lane_and_edit(from_id, side == Side::Bottom, kind, None, window, cx);
            return;
        }
        if explicit_kind.is_none() && step_toward(self.flow(), from_id, side).is_some() {
            let (next, added_line) = connect_toward(self.flow(), from_id, side);
            if added_line.is_some() && self.history_mut().push(next) {
                self.reconcile_after_flow_change(Some(window), cx);
                self.sync_inspector_inputs(window, cx);
                cx.notify();
            }
            return;
        }
        let kind = explicit_kind.unwrap_or(self.quick_kind);
        self.chain_and_edit(from_id, side, kind, None, window, cx);
    }
}
