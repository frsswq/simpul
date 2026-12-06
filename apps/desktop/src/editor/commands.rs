//! `CommandRegistry` catalog, unified command dispatch, clipboard/duplicate/select-all
//! actions, Visio connect shortcut, and automatic local draft persistence.

use std::collections::HashSet;
use std::path::PathBuf;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, DraftStore, duplicate_steps, enable_auto_page_breaks,
    extract_clipboard, new_flow, page_break_columns, paste_clipboard, remove_items,
    reset_layout_spacing, reset_page_breaks, split_flow_pages,
};
use gpui::{Context, Window};
use simpul_kernel::{CommandRegistry, CommandSpec};

use super::FlowchartEditor;
use super::actions::{
    CompactGrid, CopySelected, CutSelected, DeleteSelected, DuplicateSelected, EditSelectedStep,
    ExportDrawio, ExportPdf, ExportPng, ExportVsdx, NewFlow, OpenCommandPalette, OpenFlow,
    PasteClipboard, Redo, RenumberSteps, SaveFlow, SaveFlowAs, SelectAll, StartConnectMode,
    ToggleLibrary, ToggleMinimap, Undo, ZoomFit, ZoomIn, ZoomOut,
};
use super::state::{
    CHROME_SLOT, CLIPBOARD_SLOT, COMMAND_PALETTE_SLOT, CONTEXT_MENU_SLOT, CommandPaletteState,
    ContextMenuState, DRAFT_SLOT, EditorMode, HoverEvent, PageViewMode, ToolbarMenu,
};

/// Register all Simpul commands in a [`CommandRegistry`] for the command palette and menus.
pub(super) fn default_command_registry() -> CommandRegistry {
    let mut registry = CommandRegistry::new();
    for spec in [
        CommandSpec {
            id: "file.new",
            title: "New Flowchart",
            category: "File",
            shortcut: Some("Ctrl+N"),
        },
        CommandSpec {
            id: "file.open",
            title: "Open Flowchart",
            category: "File",
            shortcut: Some("Ctrl+O"),
        },
        CommandSpec {
            id: "file.save",
            title: "Save Flowchart",
            category: "File",
            shortcut: Some("Ctrl+S"),
        },
        CommandSpec {
            id: "file.save_as",
            title: "Save Flowchart As...",
            category: "File",
            shortcut: Some("Ctrl+Shift+S"),
        },
        CommandSpec {
            id: "file.drafts",
            title: "Open Drafts Library",
            category: "File",
            shortcut: None,
        },
        CommandSpec {
            id: "file.export_vsdx",
            title: "Export Visio (.vsdx)",
            category: "Export",
            shortcut: None,
        },
        CommandSpec {
            id: "file.export_drawio",
            title: "Export draw.io (.drawio)",
            category: "Export",
            shortcut: None,
        },
        CommandSpec {
            id: "file.export_pdf",
            title: "Export PDF Document (.pdf)",
            category: "Export",
            shortcut: None,
        },
        CommandSpec {
            id: "file.export_png",
            title: "Export PNG Image (.png)",
            category: "Export",
            shortcut: None,
        },
        CommandSpec {
            id: "edit.undo",
            title: "Undo",
            category: "Edit",
            shortcut: Some("Ctrl+Z"),
        },
        CommandSpec {
            id: "edit.redo",
            title: "Redo",
            category: "Edit",
            shortcut: Some("Ctrl+Y"),
        },
        CommandSpec {
            id: "edit.select_all",
            title: "Select All Shapes & Connectors",
            category: "Edit",
            shortcut: Some("Ctrl+A"),
        },
        CommandSpec {
            id: "edit.copy",
            title: "Copy Selected Shapes",
            category: "Edit",
            shortcut: Some("Ctrl+C"),
        },
        CommandSpec {
            id: "edit.cut",
            title: "Cut Selected Shapes",
            category: "Edit",
            shortcut: Some("Ctrl+X"),
        },
        CommandSpec {
            id: "edit.paste",
            title: "Paste Shapes",
            category: "Edit",
            shortcut: Some("Ctrl+V"),
        },
        CommandSpec {
            id: "edit.duplicate",
            title: "Duplicate Selected Shapes",
            category: "Edit",
            shortcut: Some("Ctrl+D"),
        },
        CommandSpec {
            id: "edit.delete",
            title: "Delete Selected",
            category: "Edit",
            shortcut: Some("Delete"),
        },
        CommandSpec {
            id: "edit.inline",
            title: "Edit Selected Text",
            category: "Edit",
            shortcut: Some("F2"),
        },
        CommandSpec {
            id: "edit.connect",
            title: "Connect From Selected Shape",
            category: "Edit",
            shortcut: Some("Ctrl+3"),
        },
        CommandSpec {
            id: "design.renumber",
            title: "Number Shapes in Flow Order",
            category: "Design",
            shortcut: None,
        },
        CommandSpec {
            id: "design.compact",
            title: "Compact Grid (Remove Empty Columns & Rows)",
            category: "Design",
            shortcut: None,
        },
        CommandSpec {
            id: "design.replace_logo",
            title: "Replace Flowchart Logo...",
            category: "Design",
            shortcut: None,
        },
        CommandSpec {
            id: "design.reset_logo",
            title: "Reset Flowchart Logo to Default",
            category: "Design",
            shortcut: None,
        },
        CommandSpec {
            id: "design.hide_logo",
            title: "Hide Flowchart Logo",
            category: "Design",
            shortcut: None,
        },
        CommandSpec {
            id: "design.toggle_page_breaks",
            title: "Toggle Page Splitting",
            category: "Design",
            shortcut: None,
        },
        CommandSpec {
            id: "design.reset_spacing",
            title: "Reset Horizontal & Vertical Spacing",
            category: "Design",
            shortcut: None,
        },
        CommandSpec {
            id: "view.zoom_in",
            title: "Zoom In",
            category: "View",
            shortcut: Some("Ctrl+="),
        },
        CommandSpec {
            id: "view.zoom_out",
            title: "Zoom Out",
            category: "View",
            shortcut: Some("Ctrl+-"),
        },
        CommandSpec {
            id: "view.zoom_fit",
            title: "Fit to Window",
            category: "View",
            shortcut: Some("Ctrl+0"),
        },
        CommandSpec {
            id: "view.grid",
            title: "Toggle Alignment Guides",
            category: "View",
            shortcut: None,
        },
        CommandSpec {
            id: "view.minimap",
            title: "Toggle Pan & Zoom Minimap",
            category: "View",
            shortcut: None,
        },
        CommandSpec {
            id: "view.shapes_pane",
            title: "Toggle Shapes Pane",
            category: "View",
            shortcut: None,
        },
    ] {
        registry.register(spec);
    }
    registry
}

impl FlowchartEditor {
    /// Execute a registered command by its stable `CommandSpec::id`.
    pub(super) fn execute_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_command_palette(window, cx);
        match id {
            "file.new" => self.action_new(&NewFlow, window, cx),
            "file.open" => self.action_open(&OpenFlow, window, cx),
            "file.save" => self.action_save_json(&SaveFlow, window, cx),
            "file.save_as" => self.action_save_as(&SaveFlowAs, window, cx),
            "file.drafts" => self.action_toggle_library(&ToggleLibrary, window, cx),
            "file.export_vsdx" => self.action_export_vsdx(&ExportVsdx, window, cx),
            "file.export_drawio" => self.action_export_drawio(&ExportDrawio, window, cx),
            "file.export_pdf" => self.action_export_pdf(&ExportPdf, window, cx),
            "file.export_png" => self.action_export_png(&ExportPng, window, cx),
            "edit.undo" => self.action_undo(&Undo, window, cx),
            "edit.redo" => self.action_redo(&Redo, window, cx),
            "edit.select_all" => self.action_select_all(&SelectAll, window, cx),
            "edit.copy" => self.action_copy(&CopySelected, window, cx),
            "edit.cut" => self.action_cut(&CutSelected, window, cx),
            "edit.paste" => self.action_paste(&PasteClipboard, window, cx),
            "edit.duplicate" => self.action_duplicate(&DuplicateSelected, window, cx),
            "edit.delete" => self.action_delete(&DeleteSelected, window, cx),
            "edit.inline" => self.action_edit_selected(&EditSelectedStep, window, cx),
            "edit.connect" => self.action_start_connect(&StartConnectMode, window, cx),
            "design.renumber" => self.action_renumber(&RenumberSteps, window, cx),
            "design.compact" => self.action_compact_grid(&CompactGrid, window, cx),
            "design.replace_logo" => self.action_replace_logo(cx),
            "design.reset_logo" => self.action_reset_logo(cx),
            "design.hide_logo" => self.action_hide_logo(cx),
            "design.toggle_page_breaks" => self.toggle_page_splitting(window, cx),
            "design.reset_spacing" => {
                self.apply_edit_and_sync(reset_layout_spacing, window, cx);
                self.set_status("Reset spacing to default (80 x 56 px).", false, cx);
            }
            "view.zoom_in" => self.action_zoom_in(&ZoomIn, window, cx),
            "view.zoom_out" => self.action_zoom_out(&ZoomOut, window, cx),
            "view.zoom_fit" => self.action_zoom_fit(&ZoomFit, window, cx),
            "view.grid" => {
                self.update_chrome(|chrome| chrome.show_grid = !chrome.show_grid);
                cx.notify();
            }
            "view.minimap" => self.action_toggle_minimap(&ToggleMinimap, window, cx),
            "view.shapes_pane" => {
                self.update_chrome(|chrome| chrome.shapes_pane.toggle());
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn action_select_all(
        &mut self,
        _: &SelectAll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing() || self.is_command_palette_open() {
            return;
        }
        self.close_popovers();
        self.selected_lane = None;
        self.selection = self
            .flow()
            .steps
            .iter()
            .map(|s| s.id.clone())
            .chain(self.flow().lines.iter().map(|l| l.id.clone()))
            .collect();
        self.sync_inspector_inputs(window, cx);
        cx.notify();
    }

    pub(super) fn action_copy(
        &mut self,
        _: &CopySelected,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing() || self.is_command_palette_open() {
            return;
        }
        let step_ids = self.selected_step_ids();
        if let Some(clip) = extract_clipboard(self.flow(), &step_ids) {
            let count = clip.steps.len();
            self.slots.insert(&CLIPBOARD_SLOT, Some(clip));
            self.set_status(
                format!("Copied {count} shape{}.", if count == 1 { "" } else { "s" }),
                false,
                cx,
            );
        }
    }

    pub(super) fn action_cut(
        &mut self,
        _: &CutSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing() || self.is_command_palette_open() {
            return;
        }
        let step_ids = self.selected_step_ids();
        if let Some(clip) = extract_clipboard(self.flow(), &step_ids) {
            let count = clip.steps.len();
            self.slots.insert(&CLIPBOARD_SLOT, Some(clip));
            self.selection.clear();
            self.apply_edit_and_sync(|flow| remove_items(flow, &step_ids), window, cx);
            self.set_status(
                format!("Cut {count} shape{}.", if count == 1 { "" } else { "s" }),
                false,
                cx,
            );
        }
    }

    pub(super) fn action_paste(
        &mut self,
        _: &PasteClipboard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing() || self.is_command_palette_open() {
            return;
        }
        let Some(clip) = self.slots.get(&CLIPBOARD_SLOT).and_then(Clone::clone) else {
            return;
        };
        let (next, pasted_ids) = paste_clipboard(self.flow(), &clip, 1);
        if !pasted_ids.is_empty() && self.history.push(next) {
            self.selected_lane = None;
            self.selection = pasted_ids.into_iter().collect();
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            self.set_status("Pasted shapes.", false, cx);
        }
    }

    pub(super) fn action_duplicate(
        &mut self,
        _: &DuplicateSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing() || self.is_command_palette_open() {
            return;
        }
        let step_ids = self.selected_step_ids();
        if step_ids.is_empty() {
            return;
        }
        let (next, dup_ids) = duplicate_steps(self.flow(), &step_ids);
        if !dup_ids.is_empty() && self.history.push(next) {
            self.selected_lane = None;
            self.selection = dup_ids.into_iter().collect();
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            self.set_status("Duplicated selected shapes.", false, cx);
        }
    }

    pub(super) fn action_start_connect(
        &mut self,
        _: &StartConnectMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.mode.is_idle() || self.is_command_palette_open() {
            return;
        }
        self.close_popovers();
        if let Some(step_id) = self.single_selected_step_id() {
            let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
            self.mode = EditorMode::ConnectingFromStep { from_step: step_id };
            self.set_status(
                "Click a target shape to connect, or press Escape to cancel.",
                false,
                cx,
            );
            cx.notify();
        } else {
            self.set_status(
                "Select a single shape first to start connecting.",
                false,
                cx,
            );
        }
    }

    pub(super) fn action_toggle_command_palette(
        &mut self,
        _: &OpenCommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_command_palette_open() {
            self.close_command_palette(window, cx);
            return;
        }
        if self.mode.is_editing() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }
        self.close_popovers();
        self.slots.insert(
            &COMMAND_PALETTE_SLOT,
            CommandPaletteState::Open { selected_index: 0 },
        );
        self.palette_query_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_command_palette_open() {
            self.slots
                .insert(&COMMAND_PALETTE_SLOT, CommandPaletteState::Closed);
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn is_command_palette_open(&self) -> bool {
        self.slots
            .get(&COMMAND_PALETTE_SLOT)
            .is_some_and(|st| st.is_open())
    }

    pub(super) fn action_toggle_library(
        &mut self,
        _: &ToggleLibrary,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots
            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
        self.refresh_draft_list();
        self.update_chrome(|chrome| chrome.toolbar_menu.toggle_library());
        cx.notify();
    }

    pub(super) fn close_popovers(&mut self) {
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        self.slots
            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
    }

    pub(super) fn selected_step_ids(&self) -> HashSet<String> {
        self.flow()
            .steps
            .iter()
            .filter(|s| self.selection.contains(&s.id))
            .map(|s| s.id.clone())
            .collect()
    }

    pub(super) fn has_clipboard(&self) -> bool {
        self.slots
            .get(&CLIPBOARD_SLOT)
            .and_then(Option::as_ref)
            .is_some_and(|c| !c.is_empty())
    }

    // --- Page view helpers ---

    pub(super) fn page_view_mode(&self) -> PageViewMode {
        self.slots
            .get(&CHROME_SLOT)
            .map_or(PageViewMode::All, |chrome| chrome.page_view)
    }

    pub(super) fn set_page_view(&mut self, mode: PageViewMode, cx: &mut Context<Self>) {
        let count = split_flow_pages(self.flow(), DEFAULT_MAX_COLS_PER_PAGE).len();
        let mut next = mode;
        next.reconcile(count);
        self.update_chrome(|chrome| chrome.page_view = next);
        self.fit_view();
        cx.notify();
    }

    // --- Local draft library persistence ---

    pub(super) fn refresh_draft_list(&mut self) {
        let Some(ref store) = self.draft_store else {
            return;
        };
        if let Ok(drafts) = store.list_drafts() {
            self.slots.update(&DRAFT_SLOT, |state| {
                state.drafts = drafts;
            });
        }
    }

    pub(super) fn persist_active_draft(&mut self) {
        let Some(store) = self.draft_store.clone() else {
            return;
        };
        let draft_id = self.slots.update(&DRAFT_SLOT, |state| {
            if let Some(ref existing) = state.active_draft_id {
                existing.clone()
            } else {
                let next_id = DraftStore::next_draft_id(&state.drafts);
                state.active_draft_id = Some(next_id.clone());
                next_id
            }
        });
        let now_secs = (self.wall_clock_secs)();
        if store
            .save_draft(
                &draft_id,
                self.flow(),
                self.current_file.as_deref(),
                now_secs,
            )
            .is_ok()
        {
            self.refresh_draft_list();
        }
    }

    pub(super) fn open_draft_by_id(
        &mut self,
        draft_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.draft_store.clone() else {
            return;
        };
        match store.load_draft(draft_id) {
            Ok(record) => {
                self.close_popovers();
                self.mode = EditorMode::Idle;
                let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
                self.selection.clear();
                self.selected_lane = None;
                self.history.reset(record.flow.clone());
                self.clean_snapshot = record.flow;
                self.doc_gen = self.doc_gen.wrapping_add(1);
                self.current_file = record.meta.file_path.map(PathBuf::from);
                self.slots.update(&DRAFT_SLOT, |state| {
                    state.active_draft_id = Some(record.meta.id.clone());
                });
                self.update_chrome(|chrome| chrome.page_view = PageViewMode::All);
                self.needs_initial_fit = true;
                self.sync_inspector_inputs(window, cx);
                self.set_status(
                    format!("Opened draft \"{}\".", record.meta.title),
                    false,
                    cx,
                );
            }
            Err(err) => {
                self.set_status(format!("Could not load draft: {err}"), true, cx);
            }
        }
    }

    pub(super) fn create_new_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        self.refresh_draft_list();
        let next_id = self.slots.update(&DRAFT_SLOT, |state| {
            let id = DraftStore::next_draft_id(&state.drafts);
            state.active_draft_id = Some(id.clone());
            id
        });
        self.mode = EditorMode::Idle;
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        self.selection.clear();
        self.selected_lane = None;
        let fresh = new_flow("sop");
        self.history.reset(fresh.clone());
        self.clean_snapshot = fresh;
        self.doc_gen = self.doc_gen.wrapping_add(1);
        self.current_file = None;
        self.update_chrome(|chrome| chrome.page_view = PageViewMode::All);
        self.needs_initial_fit = true;
        self.focus_handle.focus(window, cx);
        self.sync_inspector_inputs(window, cx);
        let now_secs = (self.wall_clock_secs)();
        if let Some(ref store) = self.draft_store {
            let _ = store.save_draft(&next_id, self.flow(), None, now_secs);
            self.refresh_draft_list();
        }
        self.set_status("Created a new draft flowchart.", false, cx);
    }

    pub(super) fn delete_draft_by_id(&mut self, draft_id: &str, cx: &mut Context<Self>) {
        let Some(ref store) = self.draft_store else {
            return;
        };
        if store.delete_draft(draft_id).is_ok() {
            self.slots.update(&DRAFT_SLOT, |state| {
                if state.active_draft_id.as_deref() == Some(draft_id) {
                    state.active_draft_id = None;
                }
            });
            self.refresh_draft_list();
            self.set_status("Deleted draft.", false, cx);
        }
    }

    pub(super) fn toggle_page_splitting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = page_break_columns(self.flow(), DEFAULT_MAX_COLS_PER_PAGE);
        if !active.is_empty() {
            self.apply_edit_and_sync(reset_page_breaks, window, cx);
            self.set_status("Page splitting disabled.", false, cx);
            return;
        }
        let auto_next = enable_auto_page_breaks(self.flow(), DEFAULT_MAX_COLS_PER_PAGE);
        if auto_next.page_breaks.is_some() {
            let page_count = split_flow_pages(&auto_next, DEFAULT_MAX_COLS_PER_PAGE).len();
            self.apply_edit_and_sync(|_| auto_next, window, cx);
            self.set_status(
                format!("Page splitting enabled ({page_count} pages)."),
                false,
                cx,
            );
            return;
        }
        let max_col = self.flow().steps.iter().map(|s| s.col).max().unwrap_or(0);
        if max_col >= 1 {
            let mid = max_col.div_ceil(2);
            self.apply_edit_and_sync(|f| flow_core::set_page_breaks(f, vec![mid]), window, cx);
            self.set_status(
                format!("Page splitting enabled (cut before Col {}).", mid + 1),
                false,
                cx,
            );
        } else {
            self.set_status(
                "Add at least two columns to split into multiple pages.",
                false,
                cx,
            );
        }
    }
}
