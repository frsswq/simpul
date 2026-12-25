//! Editor actions, strict-grid keyboard authoring, inline editing, and `AutoConnect` triggers.

use std::collections::HashSet;

use flow_core::{
    Point, Rect, Side, StepKind, Workbook, chain_step, chain_step_same_lane, compact_grid,
    connect_toward, frame_of, new_flow, remove_items, remove_lane, rename_lane, renumber,
    set_document, set_field, set_label, step_toward, update_step_text,
};
use rune::{Key, KeyEvent, Tx};

use super::FlowchartEditor;
use super::state::{
    CONTEXT_MENU_SLOT, ContextMenuState, DRAFT_SLOT, DiscardIntent, EditorMode, HeaderSelection,
    HorizontalGap, HoverEvent, InlineEditTarget, ToolbarMenu,
};

impl FlowchartEditor {
    pub(super) fn action_undo(&mut self, tx: &mut Tx) {
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            return;
        }
        if self.mode.is_editing() {
            return;
        }
        if self.history_mut().undo() {
            self.reconcile_after_flow_change(Some(tx));
            self.sync_inspector_inputs();
        }
    }

    pub(super) fn action_redo(&mut self, tx: &mut Tx) {
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            return;
        }
        if self.mode.is_editing() {
            return;
        }
        if self.history_mut().redo() {
            self.reconcile_after_flow_change(Some(tx));
            self.sync_inspector_inputs();
        }
    }

    pub(super) fn action_delete(&mut self, tx: &mut Tx) {
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            return;
        }
        if self.mode.is_editing() || self.outline_is_editing_text() || tx.text_focused() {
            return;
        }
        if let Some(step_id) = self.selected_document() {
            self.update_chrome(|chrome| chrome.selected_document = None);
            self.apply_edit_and_sync(|flow| set_document(flow, &step_id, None), Some(tx));
            return;
        }
        if let Some(lane_id) = self.selected_lane.clone() {
            if self.flow().lanes.len() <= 1 {
                self.set_status("A flowchart must keep at least one swimlane.", false);
                return;
            }
            self.selected_lane = None;
            self.apply_edit_and_sync(|flow| remove_lane(flow, &lane_id), Some(tx));
            return;
        }
        if self.selection.is_empty() {
            return;
        }
        let ids = self.selection.clone();
        self.selection.clear();
        self.apply_edit_and_sync(|flow| remove_items(flow, &ids), Some(tx));
    }

    pub(super) fn action_quit(&mut self, tx: &mut Tx) {
        self.request_discard_or_proceed(DiscardIntent::CloseWindow, tx);
    }

    pub(super) fn action_new(&mut self, tx: &mut Tx) {
        self.request_discard_or_proceed(DiscardIntent::NewFlow, tx);
    }

    pub(super) fn execute_new_flow(&mut self, tx: &mut Tx) {
        self.cancel_draft_autosave();
        self.close_popovers();
        let fresh = Workbook::from_single_flow(new_flow("sop"), None);
        self.slots.update(&DRAFT_SLOT, |state| {
            state.active_draft_id = None;
        });
        self.replace_workbook(fresh, None, Some(tx));
        self.needs_initial_fit = true;
        self.sync_inspector_inputs();
        self.set_status("Created a new Cross-Functional Flowchart.", false);
    }

    pub(super) fn action_zoom_in(&mut self) {
        let center = Point::new(
            f64::from(self.canvas_rect[2]) * 0.5,
            f64::from(self.canvas_rect[3]) * 0.5,
        );
        self.camera.zoom_at(center, 1.2);
    }

    pub(super) fn action_zoom_out(&mut self) {
        let center = Point::new(
            f64::from(self.canvas_rect[2]) * 0.5,
            f64::from(self.canvas_rect[3]) * 0.5,
        );
        self.camera.zoom_at(center, 1.0 / 1.2);
    }

    pub(super) fn action_zoom_fit(&mut self) {
        self.fit_view();
    }

    pub(super) fn action_toggle_minimap(&mut self) {
        self.update_chrome(|chrome| {
            chrome.show_minimap = !chrome.show_minimap;
        });
    }

    pub(super) fn action_renumber(&mut self, tx: &mut Tx) {
        self.apply_edit_and_sync(renumber, Some(tx));
        self.set_status("Numbered shapes in flow order.", false);
    }

    pub(super) fn action_compact_grid(&mut self, tx: &mut Tx) {
        self.apply_edit_and_sync(compact_grid, Some(tx));
        self.set_status("Removed empty grid columns and rows.", false);
    }

    pub(super) fn action_edit_selected(&mut self, tx: &mut Tx) {
        if !self.mode.is_idle() || self.outline_is_editing_text() {
            return;
        }
        if let Some(step_id) = self.single_selected_step_id() {
            self.begin_inline_edit(&step_id, tx);
        } else if let Some(step_id) = self.selected_document() {
            self.begin_inline_document_edit(&step_id, tx);
        } else if let Some(lane_id) = self.selected_lane.clone() {
            self.begin_inline_lane_edit(&lane_id, tx);
        } else if let Some(line_id) = self.single_selected_line_id() {
            self.begin_inline_line_edit(&line_id, tx);
        } else if let Some(hdr) = self.selected_header() {
            let key = match hdr {
                HeaderSelection::Title => "title",
                HeaderSelection::Code => "code",
            };
            self.begin_inline_header_edit(key, tx);
        }
    }

    pub(super) fn action_cancel(&mut self, tx: &mut Tx) {
        if self.active_discard_prompt.is_some() {
            self.answer_discard_prompt(2, tx);
            return;
        }
        if self.is_command_palette_open() {
            self.close_command_palette();
            return;
        }
        if self
            .slots
            .get(&CONTEXT_MENU_SLOT)
            .is_some_and(ContextMenuState::is_open)
        {
            self.slots
                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
            return;
        }
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            return;
        }
        if self.outline_has_interaction() {
            self.cancel_outline_interaction();
            return;
        }
        if self.mode.is_editing() {
            self.commit_inline_edit(None, Some(tx));
            return;
        }
        if !self.mode.is_idle() {
            self.mode = EditorMode::Idle;
            self.set_status("Cancelled.", false);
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
            self.sync_inspector_inputs();
        }
    }

    pub(super) fn fit_view(&mut self) {
        let active_flow = self.displayed_flow();
        let frame = frame_of(&active_flow);
        let vw = f64::from(self.canvas_rect[2]).max(120.0);
        let vh = f64::from(self.canvas_rect[3]).max(120.0);
        self.camera.fit_rect(
            vw,
            vh,
            Rect::new(-24.0, -24.0, frame.width + 48.0, frame.height + 48.0),
            36.0,
        );
    }

    /// Capture-phase key router: handles Escape, modals, and global shortcuts.
    pub(crate) fn on_key_capture(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if self.active_discard_prompt.is_some() {
            return match ev.key {
                Key::Enter => {
                    self.answer_discard_prompt(0, tx);
                    true
                }
                Key::Escape => {
                    self.answer_discard_prompt(2, tx);
                    true
                }
                _ => true,
            };
        }

        if self.is_command_palette_open() {
            return self.handle_palette_key(ev, tx);
        }

        if ev.key == Key::Escape {
            if tx.text_focused() && !self.mode.is_editing() && !self.outline_is_editing_text() {
                self.sync_inspector_inputs();
                tx.blur();
                return true;
            }
            self.action_cancel(tx);
            return true;
        }

        // Rule E2: bare Enter commits inline text editing; Shift+Enter inserts a newline.
        if self.mode.is_editing() && ev.key == Key::Enter && !ev.mods.shift {
            let val = self.inline_editor.text.clone();
            self.commit_inline_edit(Some(val), Some(tx));
            tx.blur();
            return true;
        }

        // Global Ctrl/Cmd chords that should work even from canvas or toolbar.
        if ev.is_command('k') || (ev.is_command('p') && ev.mods.shift) {
            self.toggle_command_palette(tx);
            return true;
        }
        if ev.is_command('n') && !ev.mods.shift {
            self.action_new(tx);
            return true;
        }
        if ev.is_command('o') && ev.mods.shift {
            self.toggle_outline_sidebar();
            return true;
        }
        if ev.is_command('o') && !ev.mods.shift {
            self.action_open(tx);
            return true;
        }
        if ev.is_command('s') && ev.mods.shift {
            self.action_save_as(tx);
            return true;
        }
        if ev.is_command('s') && !ev.mods.shift {
            self.action_save(tx);
            return true;
        }
        if ev.is_command('q') {
            self.action_quit(tx);
            return true;
        }
        if ev.is_command('=') || ev.is_command('+') {
            self.action_zoom_in();
            return true;
        }
        if ev.is_command('-') {
            self.action_zoom_out();
            return true;
        }
        if ev.is_command('0') || (ev.is_command('w') && ev.mods.shift) {
            self.action_zoom_fit();
            return true;
        }
        if ev.is_command('3') {
            self.action_start_connect_mode(tx);
            return true;
        }

        // Let focused text inputs handle their own typing, copy/paste, undo/redo, and arrows.
        if tx.text_focused() || self.mode.is_editing() || self.outline_is_editing_text() {
            return false;
        }

        if ev.is_command('z') && ev.mods.shift {
            self.action_redo(tx);
            return true;
        }
        if ev.is_command('z') {
            self.action_undo(tx);
            return true;
        }
        if ev.is_command('y') {
            self.action_redo(tx);
            return true;
        }
        if ev.is_command('a') {
            self.action_select_all();
            return true;
        }
        if ev.is_command('c') {
            self.action_copy(tx);
            return true;
        }
        if ev.is_command('x') {
            self.action_cut(tx);
            return true;
        }
        if ev.is_command('v') {
            self.action_paste(tx);
            return true;
        }
        if ev.is_command('d') {
            self.action_duplicate(tx);
            return true;
        }

        false
    }

    /// Fallback key handler when no text input is focused: canvas authoring & navigation.
    pub(crate) fn on_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if tx.text_focused() || self.mode.is_editing() || self.outline_is_editing_text() {
            return false;
        }

        match &ev.key {
            Key::Function(2) => {
                self.action_edit_selected(tx);
                return true;
            }
            Key::Delete | Key::Backspace => {
                self.action_delete(tx);
                return true;
            }
            _ => {}
        }

        if ev.mods.cmd || ev.mods.ctrl {
            return false;
        }

        // Alt + Up/Down adds a new row inside the same swimlane.
        if ev.mods.alt {
            if self.mode.is_idle()
                && matches!(ev.key, Key::Up | Key::Down)
                && let Some(step_id) = self.single_selected_step_id()
            {
                self.chain_same_lane_and_edit(
                    &step_id,
                    ev.key == Key::Down,
                    StepKind::Process,
                    None,
                    tx,
                );
                return true;
            }
            return false;
        }

        if matches!(&ev.key, Key::Text(s) if s == " ") {
            self.space_pan_held = true;
            return true;
        }

        if !self.mode.is_idle() {
            return false;
        }

        // Shift + Up/Down hands off to the adjacent swimlane.
        if ev.mods.shift
            && matches!(ev.key, Key::Up | Key::Down)
            && let Some(step_id) = self.single_selected_step_id()
        {
            let side = if ev.key == Key::Down {
                Side::Bottom
            } else {
                Side::Top
            };
            self.chain_and_edit(&step_id, side, StepKind::Process, None, tx);
            return true;
        }

        // Arrow keys navigate selection.
        match ev.key {
            Key::Left => {
                self.navigate_step_selection(Side::Left);
                return true;
            }
            Key::Right => {
                self.navigate_step_selection(Side::Right);
                return true;
            }
            Key::Up => {
                self.navigate_step_selection(Side::Top);
                return true;
            }
            Key::Down => {
                self.navigate_step_selection(Side::Bottom);
                return true;
            }
            Key::Enter | Key::Tab => {
                if let Some(step_id) = self.single_selected_step_id() {
                    self.chain_and_edit(&step_id, Side::Right, StepKind::Process, None, tx);
                } else if let Some(step_id) = self.selected_document() {
                    self.begin_inline_document_edit(&step_id, tx);
                } else if let Some(lane_id) = self.selected_lane.clone() {
                    self.begin_inline_lane_edit(&lane_id, tx);
                } else if let Some(line_id) = self.single_selected_line_id() {
                    self.begin_inline_line_edit(&line_id, tx);
                } else if let Some(hdr) = self.selected_header() {
                    let field = match hdr {
                        HeaderSelection::Title => "title",
                        HeaderSelection::Code => "code",
                    };
                    self.begin_inline_header_edit(field, tx);
                }
                return true;
            }
            _ => {}
        }

        let Key::Text(raw) = &ev.key else {
            return false;
        };
        let lower = raw.to_ascii_lowercase();
        match lower.as_str() {
            "y" | "n" => {
                if let Some(step_id) = self.single_selected_step_id()
                    && self
                        .flow()
                        .steps
                        .iter()
                        .any(|s| s.id == step_id && s.kind == StepKind::Decision)
                {
                    let (side, lbl) = if lower == "y" {
                        (Side::Right, "Yes")
                    } else {
                        (Side::Bottom, "No")
                    };
                    self.chain_and_edit(
                        &step_id,
                        side,
                        StepKind::Process,
                        Some(lbl.to_owned()),
                        tx,
                    );
                    return true;
                }
            }
            "c" => {
                if let Some(step_id) = self.single_selected_step_id() {
                    self.dispatch_hover(HoverEvent::Clear, Some(tx));
                    self.mode = EditorMode::ConnectingFromStep { from_step: step_id };
                    self.set_status(
                        "Click a target shape to connect, or press Escape to cancel.",
                        false,
                    );
                    return true;
                }
            }
            "p" | "d" | "s" | "t" | "e" => {
                if let Some(step_id) = self.single_selected_step_id() {
                    let kind = match lower.as_str() {
                        "p" => StepKind::Process,
                        "d" => StepKind::Decision,
                        "s" => StepKind::Subprocess,
                        _ => StepKind::End,
                    };
                    self.chain_and_edit(&step_id, Side::Right, kind, None, tx);
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    fn navigate_step_selection(&mut self, side: Side) {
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
            self.sync_inspector_inputs();
        }
    }

    pub(super) fn chain_and_edit(
        &mut self,
        from_id: &str,
        side: Side,
        kind: StepKind,
        label: Option<String>,
        tx: &mut Tx,
    ) {
        self.dispatch_hover(HoverEvent::Clear, Some(tx));
        let (next, maybe_id) = chain_step(self.flow(), from_id, side, kind, label);
        let Some(new_id) = maybe_id else {
            return;
        };
        if self.history_mut().push(next) {
            self.selected_lane = None;
            self.selection = HashSet::from([new_id.clone()]);
            self.reconcile_after_flow_change(Some(tx));
            self.sync_inspector_inputs();
            self.begin_inline_edit(&new_id, tx);
        }
    }

    pub(super) fn chain_same_lane_and_edit(
        &mut self,
        from_id: &str,
        below: bool,
        kind: StepKind,
        label: Option<String>,
        tx: &mut Tx,
    ) {
        self.dispatch_hover(HoverEvent::Clear, Some(tx));
        let (next, maybe_id) = chain_step_same_lane(self.flow(), from_id, below, kind, label);
        let Some(new_id) = maybe_id else {
            return;
        };
        if self.history_mut().push(next) {
            self.selected_lane = None;
            self.selection = HashSet::from([new_id.clone()]);
            self.reconcile_after_flow_change(Some(tx));
            self.sync_inspector_inputs();
            self.begin_inline_edit(&new_id, tx);
        }
    }

    pub(super) fn trigger_autoconnect_click(&mut self, from_id: &str, side: Side, tx: &mut Tx) {
        self.dispatch_hover(HoverEvent::Clear, Some(tx));
        if let Some(existing) = step_toward(self.flow(), from_id, side) {
            let existing_id = existing.id.clone();
            let (next, added) = connect_toward(self.flow(), from_id, side);
            if added.is_some() && self.history_mut().push(next) {
                self.selection = HashSet::from([existing_id]);
                self.reconcile_after_flow_change(Some(tx));
                self.sync_inspector_inputs();
                return;
            }
        }
        let kind = self.quick_kind;
        self.chain_and_edit(from_id, side, kind, None, tx);
    }

    pub(super) fn trigger_autoconnect_shape(
        &mut self,
        from_id: &str,
        side: Side,
        kind: StepKind,
        same_lane: bool,
        tx: &mut Tx,
    ) {
        self.quick_kind = kind;
        if same_lane && matches!(side, Side::Top | Side::Bottom) {
            self.chain_same_lane_and_edit(from_id, side == Side::Bottom, kind, None, tx);
        } else {
            self.chain_and_edit(from_id, side, kind, None, tx);
        }
    }

    // --- Inline text editing ---

    pub(super) fn begin_inline_edit(&mut self, step_id: &str, tx: &mut Tx) {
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
        self.focus_inline_editor(text, tx);
    }

    pub(super) fn begin_inline_document_edit(&mut self, step_id: &str, tx: &mut Tx) {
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
        self.focus_inline_editor(doc_text, tx);
    }

    pub(super) fn begin_inline_lane_edit(&mut self, lane_id: &str, tx: &mut Tx) {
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
        self.focus_inline_editor(name, tx);
    }

    pub(super) fn begin_inline_line_edit(&mut self, line_id: &str, tx: &mut Tx) {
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
        self.focus_inline_editor(label, tx);
    }

    pub(super) fn begin_inline_header_edit(&mut self, field_key: &str, tx: &mut Tx) {
        let value = self
            .flow()
            .fields
            .get(field_key)
            .cloned()
            .unwrap_or_default();
        self.selection.clear();
        self.selected_lane = None;
        self.update_chrome(|chrome| {
            chrome.selected_document = None;
            chrome.selected_header = match field_key {
                "title" => Some(HeaderSelection::Title),
                "code" => Some(HeaderSelection::Code),
                _ => None,
            };
        });
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::HeaderField(field_key.to_owned()),
        };
        self.focus_inline_editor(value, tx);
    }

    pub(super) fn begin_inline_gap_edit(&mut self, target: HorizontalGap, tx: &mut Tx) {
        let current = self.current_horizontal_gap(target);
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::HorizontalGap(target),
        };
        self.focus_inline_editor(current.to_string(), tx);
    }

    pub(super) fn focus_inline_editor(&mut self, initial: String, tx: &mut Tx) {
        let single_line = matches!(
            self.mode.editing_target(),
            Some(InlineEditTarget::SheetTab(_) | InlineEditTarget::HorizontalGap(_))
        );
        self.inline_editor = rune::TextEdit::new(initial);
        self.inline_editor.set_single_line(single_line);
        let len = self.inline_editor.text.len();
        self.inline_editor.set_selection(0, len);
        tx.focus("inline-editor", false);
    }

    pub(super) fn commit_inline_edit(&mut self, maybe_value: Option<String>, tx: Option<&mut Tx>) {
        let prev = std::mem::replace(&mut self.mode, EditorMode::Idle);
        let EditorMode::InlineEditing { target } = prev else {
            return;
        };
        let Some(value) = maybe_value else {
            return;
        };
        match target {
            InlineEditTarget::Step(step_id) => {
                self.apply_edit_and_sync(|f| update_step_text(f, &step_id, value.clone()), tx);
            }
            InlineEditTarget::StepDocument(step_id) => {
                let trimmed = value.trim();
                let doc = (!trimmed.is_empty()).then(|| value.clone());
                self.apply_edit_and_sync(|f| set_document(f, &step_id, doc.clone()), tx);
            }
            InlineEditTarget::Lane(lane_id) => {
                let trimmed = value.trim();
                if !trimmed.is_empty() {
                    self.apply_edit_and_sync(|f| rename_lane(f, &lane_id, trimmed.to_owned()), tx);
                }
            }
            InlineEditTarget::Line(line_id) => {
                let trimmed = value.trim();
                let lbl = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                self.apply_edit_and_sync(|f| set_label(f, &line_id, lbl.clone()), tx);
            }
            InlineEditTarget::HeaderField(field_key) => {
                self.apply_edit_and_sync(|f| set_field(f, &field_key, value), tx);
            }
            InlineEditTarget::HorizontalGap(gap_target) => {
                if let Ok(parsed) = value.trim().parse::<u16>() {
                    self.apply_edit_and_sync(
                        |f| Self::apply_horizontal_gap_to_flow(f, gap_target, Some(parsed)),
                        tx,
                    );
                }
            }
            InlineEditTarget::SheetTab(idx) => {
                self.apply_sheet_rename(idx, value, tx);
            }
        }
    }
}
