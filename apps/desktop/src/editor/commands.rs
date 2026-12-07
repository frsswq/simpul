//! `CommandRegistry` catalog, unified command dispatch, OS + in-app clipboard/duplicate/select-all
//! actions, Visio connect shortcut, and page splitting toggles.

use std::collections::HashSet;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, FlowClipboard, Point, duplicate_steps, enable_auto_page_breaks,
    extract_clipboard, insert_lane_at, page_break_columns, remove_items, reset_layout_spacing,
    reset_page_breaks, split_flow_pages,
};
use gpui::{ClipboardItem, Context, Window};
use simpul_kernel::{CommandRegistry, CommandSpec};

use super::FlowchartEditor;
use super::actions::{
    CompactGrid, CopySelected, CutSelected, DeleteSelected, DuplicateSelected, EditSelectedStep,
    ExportDrawio, ExportPdf, ExportPng, ExportSvg, ExportVsdx, NewFlow, OpenCommandPalette,
    OpenFlow, PasteClipboard, Quit, Redo, RenumberSteps, SaveFlow, SaveFlowAs, SelectAll,
    StartConnectMode, ToggleMinimap, ToggleOutline, TogglePerfHud, Undo, ZoomFit, ZoomIn, ZoomOut,
};
use super::state::{
    CHROME_SLOT, CLIPBOARD_SLOT, COMMAND_PALETTE_SLOT, CONTEXT_MENU_SLOT, CommandPaletteState,
    ContextMenuState, EditorMode, HoverEvent, PageViewMode, ToolbarMenu,
};

const CLIPBOARD_META_PREFIX: &str = "simpul-clipboard:v1:";

macro_rules! mod_key {
    ($suffix:literal) => {{
        #[cfg(target_os = "macos")]
        {
            concat!("Cmd+", $suffix)
        }
        #[cfg(not(target_os = "macos"))]
        {
            concat!("Ctrl+", $suffix)
        }
    }};
}

/// Register all Simpul commands in a [`CommandRegistry`] for the command palette and menus.
pub(super) fn default_command_registry() -> CommandRegistry {
    let mut registry = CommandRegistry::new();
    for spec in [
        CommandSpec {
            id: "file.new",
            title: "New Flowchart",
            category: "File",
            shortcut: Some(mod_key!("N")),
        },
        CommandSpec {
            id: "file.open",
            title: "Open Flowchart",
            category: "File",
            shortcut: Some(mod_key!("O")),
        },
        CommandSpec {
            id: "file.save",
            title: "Save Flowchart",
            category: "File",
            shortcut: Some(mod_key!("S")),
        },
        CommandSpec {
            id: "file.save_as",
            title: "Save Flowchart As...",
            category: "File",
            shortcut: Some(mod_key!("Shift+S")),
        },
        CommandSpec {
            id: "sheet.add",
            title: "Add New Sheet",
            category: "Sheets",
            shortcut: None,
        },
        CommandSpec {
            id: "sheet.duplicate",
            title: "Duplicate Active Sheet",
            category: "Sheets",
            shortcut: None,
        },
        CommandSpec {
            id: "sheet.rename",
            title: "Rename Active Sheet",
            category: "Sheets",
            shortcut: None,
        },
        CommandSpec {
            id: "sheet.delete",
            title: "Delete Active Sheet",
            category: "Sheets",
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
            id: "file.export_svg",
            title: "Export SVG Vector (.svg)",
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
            shortcut: Some(mod_key!("Z")),
        },
        CommandSpec {
            id: "edit.redo",
            title: "Redo",
            category: "Edit",
            shortcut: Some(if cfg!(target_os = "macos") {
                "Cmd+Shift+Z"
            } else {
                "Ctrl+Y"
            }),
        },
        CommandSpec {
            id: "edit.select_all",
            title: "Select All Shapes & Connectors",
            category: "Edit",
            shortcut: Some(mod_key!("A")),
        },
        CommandSpec {
            id: "edit.copy",
            title: "Copy Selected Shapes",
            category: "Edit",
            shortcut: Some(mod_key!("C")),
        },
        CommandSpec {
            id: "edit.cut",
            title: "Cut Selected Shapes",
            category: "Edit",
            shortcut: Some(mod_key!("X")),
        },
        CommandSpec {
            id: "edit.paste",
            title: "Paste Shapes",
            category: "Edit",
            shortcut: Some(mod_key!("V")),
        },
        CommandSpec {
            id: "edit.duplicate",
            title: "Duplicate Selected Shapes",
            category: "Edit",
            shortcut: Some(mod_key!("D")),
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
            shortcut: Some(mod_key!("3")),
        },
        CommandSpec {
            id: "design.add_lane",
            title: "Add Swimlane",
            category: "Design",
            shortcut: None,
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
            title: "Add / Replace Flowchart Logo...",
            category: "Design",
            shortcut: None,
        },
        CommandSpec {
            id: "design.remove_logo",
            title: "Remove Flowchart Logo",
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
            shortcut: Some(mod_key!("=")),
        },
        CommandSpec {
            id: "view.zoom_out",
            title: "Zoom Out",
            category: "View",
            shortcut: Some(mod_key!("-")),
        },
        CommandSpec {
            id: "view.zoom_fit",
            title: "Fit to Window",
            category: "View",
            shortcut: Some(mod_key!("0")),
        },
        CommandSpec {
            id: "view.zoom_reset",
            title: "Reset Zoom (100%)",
            category: "View",
            shortcut: None,
        },
        CommandSpec {
            id: "view.grid",
            title: "Toggle Alignment Guides",
            category: "View",
            shortcut: None,
        },
        CommandSpec {
            id: "view.outline",
            title: "Toggle Outline Sidebar",
            category: "View",
            shortcut: Some(mod_key!("Shift+O")),
        },
        CommandSpec {
            id: "view.minimap",
            title: "Toggle Pan & Zoom Minimap",
            category: "View",
            shortcut: None,
        },
        CommandSpec {
            id: "view.perf_hud",
            title: "Toggle Performance HUD",
            category: "View",
            shortcut: None,
        },
        CommandSpec {
            id: "app.quit",
            title: "Quit Simpul",
            category: "File",
            shortcut: Some(mod_key!("Q")),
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
            "file.save" => self.action_save(&SaveFlow, window, cx),
            "file.save_as" => self.action_save_as(&SaveFlowAs, window, cx),
            "sheet.add" => self.add_sheet(window, cx),
            "sheet.duplicate" => self.duplicate_sheet(self.active_sheet, window, cx),
            "sheet.rename" => self.begin_inline_sheet_rename(self.active_sheet, window, cx),
            "sheet.delete" => self.delete_sheet(self.active_sheet, window, cx),
            "file.export_vsdx" => self.action_export_vsdx(&ExportVsdx, window, cx),
            "file.export_drawio" => self.action_export_drawio(&ExportDrawio, window, cx),
            "file.export_pdf" => self.action_export_pdf(&ExportPdf, window, cx),
            "file.export_svg" => self.action_export_svg(&ExportSvg, window, cx),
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
            "design.add_lane" => {
                let idx = self.flow().lanes.len();
                let label = format!("Function {}", idx + 1);
                let (next, new_lane_id) = insert_lane_at(self.flow(), idx, &label);
                if self.history_mut().push(next) {
                    self.selection.clear();
                    self.selected_lane = Some(new_lane_id.clone());
                    self.reconcile_after_flow_change(Some(window), cx);
                    self.sync_inspector_inputs(window, cx);
                    self.begin_inline_lane_edit(&new_lane_id, window, cx);
                }
            }
            "design.renumber" => self.action_renumber(&RenumberSteps, window, cx),
            "design.compact" => self.action_compact_grid(&CompactGrid, window, cx),
            "design.replace_logo" => self.action_replace_logo(cx),
            "design.remove_logo" => self.action_remove_logo(cx),
            "design.toggle_page_breaks" => self.toggle_page_splitting(window, cx),
            "design.reset_spacing" => {
                self.apply_edit_and_sync(reset_layout_spacing, window, cx);
                self.set_status("Reset spacing to default (80 x 56 px).", false, cx);
            }
            "view.zoom_in" => self.action_zoom_in(&ZoomIn, window, cx),
            "view.zoom_out" => self.action_zoom_out(&ZoomOut, window, cx),
            "view.zoom_fit" => self.action_zoom_fit(&ZoomFit, window, cx),
            "view.zoom_reset" => {
                let center = Point::new(
                    f64::from(self.canvas_bounds.size.width) / 2.0,
                    f64::from(self.canvas_bounds.size.height) / 2.0,
                );
                if self.camera.zoom > 0.0 {
                    self.camera.zoom_at(center, 1.0 / self.camera.zoom);
                }
                cx.notify();
            }
            "view.grid" => {
                self.update_chrome(|chrome| chrome.show_grid = !chrome.show_grid);
                cx.notify();
            }
            "view.outline" => self.action_toggle_outline(&ToggleOutline, window, cx),
            "view.minimap" => self.action_toggle_minimap(&ToggleMinimap, window, cx),
            "view.perf_hud" => self.action_toggle_perf_hud(&TogglePerfHud, window, cx),
            "app.quit" => self.action_quit(&Quit, window, cx),
            _ => {}
        }
    }

    pub(super) fn action_select_all(
        &mut self,
        _: &SelectAll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing()
            || self.is_command_palette_open()
            || self.outline_is_editing_text()
        {
            return;
        }
        self.close_popovers();
        self.selected_lane = None;
        self.update_chrome(super::state::ChromeState::clear_aux_selections);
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

    fn write_clipboard_everywhere(&mut self, clip: FlowClipboard, cx: &mut Context<Self>) {
        let plain_text = clip
            .steps
            .iter()
            .map(|s| {
                let text = s.text.trim();
                if text.is_empty() {
                    s.kind.label().to_owned()
                } else {
                    text.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        if let Ok(json) = clip.to_json() {
            let meta = format!("{CLIPBOARD_META_PREFIX}{json}");
            cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(plain_text, meta));
        }
        self.slots.insert(&CLIPBOARD_SLOT, Some(clip));
    }

    fn read_clipboard_any(&self, cx: &Context<Self>) -> Option<FlowClipboard> {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(meta) = item.metadata()
            && let Some(json) = meta.strip_prefix(CLIPBOARD_META_PREFIX)
            && let Ok(clip) = FlowClipboard::from_json(json)
            && !clip.is_empty()
        {
            return Some(clip);
        }
        self.slots.get(&CLIPBOARD_SLOT).and_then(Clone::clone)
    }

    pub(super) fn action_copy(
        &mut self,
        _: &CopySelected,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing()
            || self.is_command_palette_open()
            || self.outline_is_editing_text()
        {
            return;
        }
        let step_ids = self.selected_step_ids();
        if let Some(clip) = extract_clipboard(self.flow(), &step_ids) {
            let count = clip.steps.len();
            self.write_clipboard_everywhere(clip, cx);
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
        if self.mode.is_editing()
            || self.is_command_palette_open()
            || self.outline_is_editing_text()
        {
            return;
        }
        let step_ids = self.selected_step_ids();
        if let Some(clip) = extract_clipboard(self.flow(), &step_ids) {
            let count = clip.steps.len();
            self.write_clipboard_everywhere(clip, cx);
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
        if self.mode.is_editing()
            || self.is_command_palette_open()
            || self.outline_is_editing_text()
        {
            return;
        }
        let Some(clip) = self.read_clipboard_any(cx) else {
            return;
        };
        let (next, pasted_ids) = self.paste_at_pointer_or_center(&clip);
        if !pasted_ids.is_empty() && self.history_mut().push(next) {
            self.selected_lane = None;
            self.selection = pasted_ids.iter().cloned().collect();
            self.reconcile_after_flow_change(Some(window), cx);
            self.reveal_steps(&pasted_ids);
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
        if self.mode.is_editing()
            || self.is_command_palette_open()
            || self.outline_is_editing_text()
        {
            return;
        }
        let step_ids = self.selected_step_ids();
        if step_ids.is_empty() {
            return;
        }
        let (next, dup_ids) = duplicate_steps(self.flow(), &step_ids);
        if !dup_ids.is_empty() && self.history_mut().push(next) {
            self.selected_lane = None;
            self.selection = dup_ids.iter().cloned().collect();
            self.reconcile_after_flow_change(Some(window), cx);
            self.reveal_steps(&dup_ids);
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

    pub(super) fn has_clipboard(&self, cx: &Context<Self>) -> bool {
        self.read_clipboard_any(cx).is_some()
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
