//! Visio-style multi-sheet workbook state and tab management (`Page-1`, `Page-2`, ...).
//!
//! Each sheet owns an independent `History<Flow>` undo/redo stack so switching tabs preserves
//! per-sheet edit history while saving/exporting writes the entire multi-sheet [`Workbook`].

use std::path::PathBuf;

use flow_core::{Flow, History, Sheet, Workbook, new_flow};
use gpui::{Context, Window};

use super::FlowchartEditor;
use super::state::{
    CONTEXT_MENU_SLOT, ContextMenuState, EditorMode, HoverEvent, InlineEditTarget, PageViewMode,
    ToolbarMenu,
};

/// One live sheet tab in the desktop editor.
pub(super) struct SheetState {
    pub id: String,
    pub name: String,
    pub history: History<Flow>,
}

impl SheetState {
    pub(super) fn from_sheet(sheet: Sheet) -> Self {
        Self {
            id: sheet.id,
            name: sheet.name,
            history: History::new(sheet.flow),
        }
    }

    pub(super) fn to_sheet(&self) -> Sheet {
        Sheet {
            id: self.id.clone(),
            name: self.name.clone(),
            flow: self.history.current().clone(),
        }
    }
}

impl FlowchartEditor {
    /// Active sheet's undo/redo history.
    pub(super) fn history(&self) -> &History<Flow> {
        &self.sheets[self.active_sheet].history
    }

    /// Mutable reference to the active sheet's undo/redo history.
    pub(super) fn history_mut(&mut self) -> &mut History<Flow> {
        &mut self.sheets[self.active_sheet].history
    }

    /// Build a complete multi-sheet [`Workbook`] snapshot from all live tabs.
    pub(super) fn workbook(&self) -> Workbook {
        Workbook {
            sheets: self.sheets.iter().map(SheetState::to_sheet).collect(),
            active_sheet: self.active_sheet,
        }
    }

    /// Replace all sheets with `workbook` (used on Open, New, and startup restore).
    pub(super) fn replace_workbook(
        &mut self,
        workbook: Workbook,
        current_file: Option<PathBuf>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.clean_workbook = workbook.clone();
        self.active_sheet = workbook
            .active_sheet
            .min(workbook.sheets.len().saturating_sub(1));
        self.sheets = workbook
            .sheets
            .into_iter()
            .map(SheetState::from_sheet)
            .collect();
        self.current_file = current_file;
        self.selection.clear();
        self.selected_lane = None;
        self.mode = EditorMode::Idle;
        self.dispatch_hover(HoverEvent::Clear, cx);
        self.update_chrome(|chrome| {
            chrome.page_view = PageViewMode::All;
            chrome.toolbar_menu = ToolbarMenu::Closed;
            chrome.selected_header = None;
            chrome.hovered_gap = None;
        });
        self.slots
            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
        self.reconcile_after_flow_change(window, cx);
        self.fit_view();
    }

    /// Switch the active sheet tab to `index`.
    pub(super) fn switch_sheet(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.sheets.len() || index == self.active_sheet {
            return;
        }
        if self.mode.is_editing() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }
        self.active_sheet = index;
        self.selection.clear();
        self.selected_lane = None;
        self.mode = EditorMode::Idle;
        self.dispatch_hover(HoverEvent::Clear, cx);
        self.update_chrome(|chrome| {
            chrome.page_view = PageViewMode::All;
            chrome.toolbar_menu = ToolbarMenu::Closed;
            chrome.selected_header = None;
            chrome.hovered_gap = None;
        });
        self.slots
            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
        self.sync_inspector_inputs(window, cx);
        self.fit_view();
        cx.notify();
    }

    /// Append a fresh blank SOP sheet and activate it (Visio `+` sheet button).
    pub(super) fn add_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode.is_editing() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }
        let wb = self.workbook();
        let id = wb.next_sheet_id();
        let name = wb.next_sheet_name();
        let mut flow = new_flow("sop");
        flow.id.clone_from(&id);
        self.sheets.push(SheetState {
            id,
            name: name.clone(),
            history: History::new(flow),
        });
        self.active_sheet = self.sheets.len() - 1;
        self.selection.clear();
        self.selected_lane = None;
        self.mode = EditorMode::Idle;
        self.dispatch_hover(HoverEvent::Clear, cx);
        self.update_chrome(|chrome| {
            chrome.page_view = PageViewMode::All;
            chrome.toolbar_menu = ToolbarMenu::Closed;
            chrome.selected_header = None;
        });
        self.reconcile_after_flow_change(Some(window), cx);
        self.sync_inspector_inputs(window, cx);
        self.fit_view();
        self.set_status(format!("Added sheet \"{name}\"."), false, cx);
    }

    /// Duplicate sheet `index` right next to it and activate the copy.
    pub(super) fn duplicate_sheet(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.sheets.len() {
            return;
        }
        let next_wb = self.workbook().with_duplicated_sheet(index);
        let new_idx = next_wb.active_sheet;
        let new_sheet = next_wb.sheets[new_idx].clone();
        let new_name = new_sheet.name.clone();
        self.sheets
            .insert(new_idx, SheetState::from_sheet(new_sheet));
        self.active_sheet = new_idx;
        self.selection.clear();
        self.selected_lane = None;
        self.mode = EditorMode::Idle;
        self.update_chrome(|chrome| {
            chrome.page_view = PageViewMode::All;
            chrome.selected_header = None;
        });
        self.reconcile_after_flow_change(Some(window), cx);
        self.sync_inspector_inputs(window, cx);
        self.fit_view();
        self.set_status(format!("Duplicated sheet as \"{new_name}\"."), false, cx);
    }

    /// Delete sheet `index` (refuses when only 1 sheet remains).
    pub(super) fn delete_sheet(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sheets.len() <= 1 || index >= self.sheets.len() {
            self.set_status("A workbook must have at least one sheet.", false, cx);
            return;
        }
        let removed_name = self.sheets[index].name.clone();
        self.sheets.remove(index);
        if self.active_sheet >= self.sheets.len() {
            self.active_sheet = self.sheets.len() - 1;
        } else if index < self.active_sheet {
            self.active_sheet = self.active_sheet.saturating_sub(1);
        }
        self.selection.clear();
        self.selected_lane = None;
        self.mode = EditorMode::Idle;
        self.update_chrome(|chrome| {
            chrome.page_view = PageViewMode::All;
            chrome.selected_header = None;
        });
        self.reconcile_after_flow_change(Some(window), cx);
        self.sync_inspector_inputs(window, cx);
        self.fit_view();
        self.set_status(format!("Deleted sheet \"{removed_name}\"."), false, cx);
    }

    /// Move sheet `index` left (`delta = -1`) or right (`delta = 1`).
    pub(super) fn move_sheet(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let Some(target) = index.checked_add_signed(delta) else {
            return;
        };
        if index >= self.sheets.len() || target >= self.sheets.len() || index == target {
            return;
        }
        let active_id = self.sheets[self.active_sheet].id.clone();
        let sheet = self.sheets.remove(index);
        self.sheets.insert(target, sheet);
        if let Some(pos) = self.sheets.iter().position(|s| s.id == active_id) {
            self.active_sheet = pos;
        }
        self.doc_gen = self.doc_gen.wrapping_add(1);
        self.schedule_draft_autosave(cx);
        cx.notify();
    }

    /// Open inline editing to rename sheet `index`.
    pub(super) fn begin_inline_sheet_rename(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current_name) = self.sheets.get(index).map(|s| s.name.clone()) else {
            return;
        };
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::SheetTab(index),
        };
        self.dispatch_hover(HoverEvent::Clear, cx);
        self.inline_editor.update(cx, |state, cx| {
            state.set_value(&current_name, window, cx);
            state.select_all(window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    /// Apply a committed sheet rename for `index`.
    pub(super) fn apply_sheet_rename(
        &mut self,
        index: usize,
        raw_name: String,
        cx: &mut Context<Self>,
    ) {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() || index >= self.sheets.len() {
            return;
        }
        if self.sheets[index].name != trimmed {
            trimmed.clone_into(&mut self.sheets[index].name);
            self.doc_gen = self.doc_gen.wrapping_add(1);
            self.schedule_draft_autosave(cx);
            self.set_status(format!("Renamed sheet to \"{trimmed}\"."), false, cx);
        }
    }
}
