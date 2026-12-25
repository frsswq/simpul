//! Visio-style multi-sheet workbook state and tab management (`Sheet 1`, `Sheet 2`, ...).

use std::path::PathBuf;

use flow_core::{
    DraftMeta, DraftStore, Flow, History, Sheet, Workbook, load_workbook_bytes, new_flow,
    sample_flow, worst_case_workbook,
};
use rune::Tx;

use super::FlowchartEditor;
use super::io::{OpenFailure, open_failure_text};
use super::panels::SHEET_TAB_SCROLL_SLOT;
use super::state::{
    CONTEXT_MENU_SLOT, ContextMenuState, EditorMode, HoverEvent, InlineEditTarget,
    OUTLINE_SIDEBAR_SLOT, PageViewMode, StatusMessage, ToolbarMenu,
};

/// Which document source to load on desktop startup.
#[derive(Debug, Clone, Default)]
pub enum StartupDocument {
    #[default]
    RestoreDraftOrSample,
    Sample,
    WorstCase,
    File(PathBuf),
}

/// Optional dev-only overlay to open on startup for headless UI verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupOverlay {
    Export,
    FontFamily,
    CommandPalette,
    Outline,
}

/// Optional dev-only startup inspection flags.
#[derive(Debug, Clone, Default)]
pub(crate) struct StartupInspectOptions {
    pub initial_sheet: Option<usize>,
    pub select_all: bool,
    pub select_first_step: bool,
    pub open_overlay: Option<StartupOverlay>,
}

pub(super) fn resolve_startup_workbook(
    doc: StartupDocument,
    draft_store: Option<&DraftStore>,
    initial_drafts: &[DraftMeta],
) -> (
    Workbook,
    Option<PathBuf>,
    Option<String>,
    Option<StatusMessage>,
) {
    match doc {
        StartupDocument::File(path) => match std::fs::read(&path) {
            Ok(bytes) => match load_workbook_bytes(&bytes) {
                Ok(workbook) => {
                    let count = workbook.sheets.len();
                    let text = if count > 1 {
                        format!("Opened {} ({count} sheets)", path.display())
                    } else {
                        format!("Opened {}", path.display())
                    };
                    (
                        workbook,
                        Some(path),
                        None,
                        Some(StatusMessage {
                            text,
                            is_error: false,
                        }),
                    )
                }
                Err(_) => (
                    Workbook::from_single_flow(sample_flow(), None),
                    None,
                    None,
                    Some(StatusMessage {
                        text: open_failure_text(&path, OpenFailure::Unreadable),
                        is_error: true,
                    }),
                ),
            },
            Err(_) => (
                Workbook::from_single_flow(sample_flow(), None),
                None,
                None,
                Some(StatusMessage {
                    text: open_failure_text(&path, OpenFailure::Missing),
                    is_error: true,
                }),
            ),
        },
        StartupDocument::RestoreDraftOrSample => {
            if let Some(store) = draft_store
                && let Some(latest) = initial_drafts.first()
                && let Ok(record) = store.load_draft(&latest.id)
            {
                let title = record.meta.title.clone();
                let draft_id = record.meta.id.clone();
                let path = record.meta.file_path.clone().map(PathBuf::from);
                (
                    record.into_workbook(),
                    path,
                    Some(draft_id),
                    Some(StatusMessage {
                        text: format!("Restored last session (\"{title}\")."),
                        is_error: false,
                    }),
                )
            } else {
                (
                    Workbook::from_single_flow(sample_flow(), None),
                    None,
                    None,
                    None,
                )
            }
        }
        StartupDocument::Sample => (
            Workbook::from_single_flow(sample_flow(), None),
            None,
            None,
            None,
        ),
        StartupDocument::WorstCase => (worst_case_workbook(), None, None, None),
    }
}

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
    pub(super) fn history(&self) -> &History<Flow> {
        &self.sheets[self.active_sheet].history
    }

    pub(super) fn history_mut(&mut self) -> &mut History<Flow> {
        &mut self.sheets[self.active_sheet].history
    }

    pub(super) fn workbook(&self) -> Workbook {
        Workbook {
            sheets: self.sheets.iter().map(SheetState::to_sheet).collect(),
            active_sheet: self.active_sheet,
        }
    }

    fn reset_view_for_sheet_change(&mut self, commit_inline: bool, tx: Option<&mut Tx>) {
        if commit_inline && self.mode.is_editing() {
            let value = self.inline_editor.text.clone();
            self.commit_inline_edit(Some(value), tx);
        }
        self.selection.clear();
        self.selected_lane = None;
        self.mode = EditorMode::Idle;
        self.dispatch_hover(HoverEvent::Clear, None);
        self.update_chrome(|chrome| {
            chrome.page_view = PageViewMode::All;
            chrome.toolbar_menu = ToolbarMenu::Closed;
            chrome.clear_aux_selections();
            chrome.hovered_gap = None;
            chrome.hovered_port = None;
        });
        self.slots
            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
        self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            state.clear_interaction();
            state.last_scrolled_step = None;
        });
    }

    pub(super) fn replace_workbook(
        &mut self,
        workbook: Workbook,
        current_file: Option<PathBuf>,
        mut tx: Option<&mut Tx>,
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
        self.reset_view_for_sheet_change(false, None);
        self.reconcile_after_flow_change(tx.as_deref_mut());
        self.fit_view();
        if let Some(t) = tx {
            self.sync_window_title(t);
        }
    }

    pub(super) fn switch_sheet(&mut self, index: usize, tx: &mut Tx) {
        if index >= self.sheets.len() || index == self.active_sheet {
            return;
        }
        self.reset_view_for_sheet_change(true, Some(tx));
        self.active_sheet = index;
        self.sync_inspector_inputs();
        self.fit_view();
        tx.scroll_into_view(format!("sheet-tab-{index}"));
    }

    pub(super) fn add_sheet(&mut self, tx: &mut Tx) {
        self.reset_view_for_sheet_change(true, Some(tx));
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
        self.reconcile_after_flow_change(Some(tx));
        self.sync_inspector_inputs();
        self.fit_view();
        tx.scroll_into_view(format!("sheet-tab-{}", self.active_sheet));
        self.set_status(format!("Added sheet \"{name}\"."), false);
    }

    pub(super) fn duplicate_sheet(&mut self, index: usize, tx: &mut Tx) {
        if index >= self.sheets.len() {
            return;
        }
        self.reset_view_for_sheet_change(true, Some(tx));
        let next_wb = self.workbook().with_duplicated_sheet(index);
        let new_idx = next_wb.active_sheet;
        let new_sheet = next_wb.sheets[new_idx].clone();
        let new_name = new_sheet.name.clone();
        self.sheets
            .insert(new_idx, SheetState::from_sheet(new_sheet));
        self.active_sheet = new_idx;
        self.reconcile_after_flow_change(Some(tx));
        self.sync_inspector_inputs();
        self.fit_view();
        tx.scroll_into_view(format!("sheet-tab-{new_idx}"));
        self.set_status(format!("Duplicated sheet as \"{new_name}\"."), false);
    }

    pub(super) fn delete_sheet(&mut self, index: usize, tx: &mut Tx) {
        if self.sheets.len() <= 1 || index >= self.sheets.len() {
            self.set_status("A workbook must have at least one sheet.", false);
            return;
        }
        self.reset_view_for_sheet_change(true, Some(tx));
        let removed_name = self.sheets[index].name.clone();
        self.sheets.remove(index);
        if self.active_sheet >= self.sheets.len() {
            self.active_sheet = self.sheets.len() - 1;
        } else if index < self.active_sheet {
            self.active_sheet = self.active_sheet.saturating_sub(1);
        }
        self.reconcile_after_flow_change(Some(tx));
        self.sync_inspector_inputs();
        self.fit_view();
        self.set_status(format!("Deleted sheet \"{removed_name}\"."), false);
    }

    pub(super) fn move_sheet(&mut self, index: usize, delta: isize, tx: &mut Tx) {
        let Some(target) = index.checked_add_signed(delta) else {
            return;
        };
        self.move_sheet_to(index, target, Some(tx));
    }

    pub(super) fn move_sheet_to(&mut self, from: usize, to: usize, tx: Option<&mut Tx>) {
        if from >= self.sheets.len() || to >= self.sheets.len() || from == to {
            return;
        }
        if matches!(
            self.mode,
            EditorMode::InlineEditing {
                target: InlineEditTarget::SheetTab(_)
            } | EditorMode::DraggingSheetTab { .. }
        ) {
            self.mode = EditorMode::Idle;
        }
        self.slots
            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
        let active_id = self.sheets[self.active_sheet].id.clone();
        let sheet = self.sheets.remove(from);
        self.sheets.insert(to, sheet);
        if let Some(pos) = self.sheets.iter().position(|s| s.id == active_id) {
            self.active_sheet = pos;
        }
        if let Some(scroll) = self.slots.get_mut(&SHEET_TAB_SCROLL_SLOT) {
            scroll.reset_shown();
        }
        self.doc_gen = self.doc_gen.wrapping_add(1);
        self.schedule_draft_autosave(tx);
    }

    pub(super) fn begin_inline_sheet_rename(&mut self, index: usize, tx: &mut Tx) {
        let Some(current_name) = self.sheets.get(index).map(|s| s.name.clone()) else {
            return;
        };
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::SheetTab(index),
        };
        self.dispatch_hover(HoverEvent::Clear, Some(tx));
        self.focus_inline_editor(current_name, tx);
    }

    pub(super) fn apply_sheet_rename(
        &mut self,
        index: usize,
        raw_name: String,
        tx: Option<&mut Tx>,
    ) {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() || index >= self.sheets.len() {
            return;
        }
        if self.sheets[index].name != trimmed {
            trimmed.clone_into(&mut self.sheets[index].name);
            self.doc_gen = self.doc_gen.wrapping_add(1);
            self.schedule_draft_autosave(tx);
            self.set_status(format!("Renamed sheet to \"{trimmed}\"."), false);
        }
    }

    pub(super) fn apply_startup_inspect_options(&mut self, opts: &StartupInspectOptions) {
        if let Some(idx) = opts.initial_sheet
            && idx < self.sheets.len()
        {
            self.active_sheet = idx;
        }
        if opts.select_all {
            self.selection = self.flow().steps.iter().map(|s| s.id.clone()).collect();
        } else if opts.select_first_step
            && let Some(step) = self
                .flow()
                .steps
                .iter()
                .find(|s| s.document.is_some())
                .or_else(|| self.flow().steps.first())
        {
            self.selection.insert(step.id.clone());
        }
        self.sync_inspector_inputs();
        if let Some(overlay) = opts.open_overlay {
            match overlay {
                StartupOverlay::Export => {
                    self.update_chrome(|c| c.toolbar_menu = ToolbarMenu::Export);
                }
                StartupOverlay::FontFamily => {
                    if self.selection.is_empty()
                        && let Some(step) = self.flow().steps.first()
                    {
                        self.selection.insert(step.id.clone());
                        self.sync_inspector_inputs();
                    }
                    self.toggle_font_family_menu();
                }
                StartupOverlay::CommandPalette => {
                    self.open_command_palette(None);
                }
                StartupOverlay::Outline => {
                    self.open_outline_sidebar();
                }
            }
        }
    }
}
