//! `CommandRegistry` catalog, unified command dispatch, OS + in-app clipboard/duplicate/select-all
//! actions, Visio connect shortcut, and page splitting toggles.

use std::collections::HashSet;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, FlowClipboard, Point, duplicate_steps, enable_auto_page_breaks,
    extract_clipboard, insert_lane_at, page_break_columns, remove_items, reset_layout_spacing,
    reset_page_breaks, split_flow_pages,
};
use rune::Tx;
use simpul_kernel::{CommandRegistry, CommandSpec};

use super::FlowchartEditor;
use super::state::{
    CHROME_SLOT, CLIPBOARD_SLOT, COMMAND_PALETTE_SLOT, CONTEXT_MENU_SLOT, CommandPaletteState,
    ContextMenuState, EditorMode, HoverEvent, PageViewMode, ToolbarMenu,
};

const CLIPBOARD_MIME: &str = "application/x-simpul-clipboard";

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
            id: "file.export_json",
            title: "Export jalur JSON (.json)",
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
            title: "Delete Selected Items",
            category: "Edit",
            shortcut: Some("Del"),
        },
        CommandSpec {
            id: "edit.connect",
            title: "Connect Selected Shape to Another Shape",
            category: "Edit",
            shortcut: Some("C"),
        },
        CommandSpec {
            id: "edit.rename",
            title: "Edit Selected Shape / Lane / Label Text",
            category: "Edit",
            shortcut: Some("F2"),
        },
        CommandSpec {
            id: "layout.add_lane",
            title: "Add Swimlane at Bottom",
            category: "Layout",
            shortcut: None,
        },
        CommandSpec {
            id: "layout.renumber",
            title: "Number Shapes in Flow Order",
            category: "Layout",
            shortcut: None,
        },
        CommandSpec {
            id: "layout.compact_grid",
            title: "Compact Empty Grid Columns & Rows",
            category: "Layout",
            shortcut: None,
        },
        CommandSpec {
            id: "layout.reset_spacing",
            title: "Reset All Spacing to Defaults",
            category: "Layout",
            shortcut: None,
        },
        CommandSpec {
            id: "layout.toggle_page_splitting",
            title: "Toggle Multi-Page Print Splitting",
            category: "Layout",
            shortcut: None,
        },
        CommandSpec {
            id: "view.zoom_in",
            title: "Zoom In",
            category: "View",
            shortcut: Some(mod_key!("+")),
        },
        CommandSpec {
            id: "view.zoom_out",
            title: "Zoom Out",
            category: "View",
            shortcut: Some(mod_key!("-")),
        },
        CommandSpec {
            id: "view.zoom_fit",
            title: "Fit Flowchart to Window",
            category: "View",
            shortcut: Some(mod_key!("0")),
        },
        CommandSpec {
            id: "view.toggle_grid",
            title: "Toggle Alignment Guides",
            category: "View",
            shortcut: None,
        },
        CommandSpec {
            id: "view.toggle_minimap",
            title: "Toggle Pan & Zoom Minimap",
            category: "View",
            shortcut: None,
        },
        CommandSpec {
            id: "view.toggle_outline",
            title: "Toggle Outline Sidebar",
            category: "View",
            shortcut: Some(mod_key!("Shift+O")),
        },
        CommandSpec {
            id: "view.toggle_perf_hud",
            title: "Toggle Performance HUD",
            category: "View",
            shortcut: None,
        },
    ] {
        registry.register(spec);
    }
    registry
}

impl FlowchartEditor {
    pub(super) fn is_command_palette_open(&self) -> bool {
        self.slots
            .get(&COMMAND_PALETTE_SLOT)
            .is_some_and(|s| s.is_open())
    }

    pub(super) fn open_command_palette(&mut self, tx: Option<&mut Tx>) {
        self.slots
            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
        self.update_chrome(|c| c.toolbar_menu = ToolbarMenu::Closed);
        self.palette_query.text.clear();
        self.palette_query.set_caret(0);
        self.slots.insert(
            &COMMAND_PALETTE_SLOT,
            CommandPaletteState::Open { selected_index: 0 },
        );
        if let Some(t) = tx {
            t.focus("command-palette-input", false);
        }
    }

    pub(super) fn close_command_palette(&mut self) {
        self.slots
            .insert(&COMMAND_PALETTE_SLOT, CommandPaletteState::Closed);
        self.palette_query.text.clear();
    }

    pub(super) fn toggle_command_palette(&mut self, tx: &mut Tx) {
        if self.is_command_palette_open() {
            self.close_command_palette();
        } else {
            self.open_command_palette(Some(tx));
        }
    }

    pub(super) fn execute_command(&mut self, id: &str, tx: &mut Tx) {
        self.close_command_palette();
        match id {
            "file.new" => self.action_new(tx),
            "file.open" => self.action_open(tx),
            "file.save" => self.action_save(tx),
            "file.save_as" => self.action_save_as(tx),
            "sheet.add" => self.add_sheet(tx),
            "sheet.duplicate" => self.duplicate_sheet(self.active_sheet, tx),
            "sheet.rename" => self.begin_inline_sheet_rename(self.active_sheet, tx),
            "sheet.delete" => self.delete_sheet(self.active_sheet, tx),
            "file.export_vsdx" => self.action_export_vsdx(tx),
            "file.export_drawio" => self.action_export_drawio(tx),
            "file.export_json" => self.action_export_json(tx),
            "file.export_pdf" => self.action_export_pdf(tx),
            "file.export_svg" => self.action_export_svg(tx),
            "file.export_png" => self.action_export_png(tx),
            "edit.undo" => self.action_undo(tx),
            "edit.redo" => self.action_redo(tx),
            "edit.select_all" => self.action_select_all(),
            "edit.copy" => self.action_copy(tx),
            "edit.cut" => self.action_cut(tx),
            "edit.paste" => self.action_paste(tx),
            "edit.duplicate" => self.action_duplicate(tx),
            "edit.delete" => self.action_delete(tx),
            "edit.connect" => self.action_start_connect_mode(tx),
            "edit.rename" => self.action_edit_selected(tx),
            "layout.add_lane" => {
                let idx = self.flow().lanes.len();
                let name = format!("Role {}", idx + 1);
                self.apply_edit_and_sync(|f| insert_lane_at(f, idx, &name).0, Some(tx));
            }
            "layout.renumber" => self.action_renumber(tx),
            "layout.compact_grid" => self.action_compact_grid(tx),
            "layout.reset_spacing" => {
                self.apply_edit_and_sync(reset_layout_spacing, Some(tx));
                self.set_status("Reset all spacing to defaults.", false);
            }
            "layout.toggle_page_splitting" => self.toggle_page_splitting(tx),
            "view.zoom_in" => self.action_zoom_in(),
            "view.zoom_out" => self.action_zoom_out(),
            "view.zoom_fit" => self.action_zoom_fit(),
            "view.toggle_grid" => self.update_chrome(|c| c.show_grid = !c.show_grid),
            "view.toggle_minimap" => self.action_toggle_minimap(),
            "view.toggle_outline" => self.toggle_outline_sidebar(),
            "view.toggle_perf_hud" => self.toggle_perf_hud(),
            _ => {}
        }
    }

    pub(super) fn action_select_all(&mut self) {
        if self.mode.is_editing() {
            return;
        }
        let mut all = HashSet::new();
        for s in &self.flow().steps {
            all.insert(s.id.clone());
        }
        for l in &self.flow().lines {
            all.insert(l.id.clone());
        }
        self.selected_lane = None;
        self.update_chrome(super::state::ChromeState::clear_aux_selections);
        self.selection = all;
        self.sync_inspector_inputs();
    }

    pub(super) fn action_copy(&mut self, tx: &mut Tx) {
        if self.mode.is_editing() {
            return;
        }
        let Some(clip) = extract_clipboard(self.flow(), &self.selection) else {
            return;
        };
        let count = clip.steps.len();
        let plain: String = clip
            .steps
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if let Ok(json_bytes) = serde_json::to_vec(&clip) {
            let offer = rune::ClipboardOffer::new()
                .mime("text/plain", plain.into_bytes())
                .mime(CLIPBOARD_MIME, json_bytes);
            tx.copy_formats(offer);
        } else {
            tx.copy(plain);
        }
        self.slots.insert(&CLIPBOARD_SLOT, Some(clip));
        self.set_status(
            format!("Copied {count} shape{}.", if count == 1 { "" } else { "s" }),
            false,
        );
    }

    pub(super) fn action_cut(&mut self, tx: &mut Tx) {
        if self.mode.is_editing() {
            return;
        }
        let Some(clip) = extract_clipboard(self.flow(), &self.selection) else {
            return;
        };
        let count = clip.steps.len();
        let ids: HashSet<String> = self
            .selection
            .iter()
            .filter(|id| self.flow().steps.iter().any(|s| s.id == **id))
            .cloned()
            .collect();
        self.action_copy(tx);
        self.selection.clear();
        self.apply_edit_and_sync(|f| remove_items(f, &ids), Some(tx));
        self.set_status(
            format!("Cut {count} shape{}.", if count == 1 { "" } else { "s" }),
            false,
        );
    }

    pub(super) fn action_paste(&mut self, tx: &mut Tx) {
        if self.mode.is_editing() {
            return;
        }
        tx.read_clipboard_format(
            CLIPBOARD_MIME,
            move |this: &mut FlowchartEditor, bytes: Option<Vec<u8>>, tx: &mut Tx| {
                let clip = bytes
                    .and_then(|b| serde_json::from_slice::<FlowClipboard>(&b).ok())
                    .or_else(|| this.slots.get(&CLIPBOARD_SLOT).cloned().flatten());
                let Some(clip) = clip else {
                    return;
                };
                this.apply_paste_clipboard(&clip, tx);
            },
        );
    }

    fn apply_paste_clipboard(&mut self, clip: &FlowClipboard, tx: &mut Tx) {
        let (next, pasted_ids) = self.paste_at_pointer_or_center(clip);
        if pasted_ids.is_empty() {
            return;
        }
        if self.history_mut().push(next) {
            self.selected_lane = None;
            self.update_chrome(super::state::ChromeState::clear_aux_selections);
            self.selection = pasted_ids.iter().cloned().collect();
            self.reconcile_after_flow_change(Some(tx));
            self.reveal_steps(&pasted_ids);
            self.sync_inspector_inputs();
            let count = pasted_ids.len();
            self.set_status(
                format!("Pasted {count} shape{}.", if count == 1 { "" } else { "s" }),
                false,
            );
        }
    }

    fn pan_selection_into_view(&mut self, step_ids: &[String]) {
        let cached = self.cached_full_layout();
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for id in step_ids {
            if let Some(r) = cached.layout.step_rect(id) {
                min_x = min_x.min(r.x);
                min_y = min_y.min(r.y);
                max_x = max_x.max(r.right());
                max_y = max_y.max(r.bottom());
            }
        }
        if !min_x.is_finite() {
            return;
        }
        let vw = f64::from(self.canvas_rect[2]).max(120.0);
        let vh = f64::from(self.canvas_rect[3]).max(120.0);
        let tl = self.camera.world_to_local(Point::new(min_x, min_y));
        let br = self.camera.world_to_local(Point::new(max_x, max_y));
        let pad = 40.0;
        if tl.x < pad || tl.y < pad || br.x > vw - pad || br.y > vh - pad {
            let cx = f64::midpoint(min_x, max_x);
            let cy = f64::midpoint(min_y, max_y);
            self.camera.offset = Point::new(
                vw * 0.5 - cx * self.camera.zoom,
                vh * 0.5 - cy * self.camera.zoom,
            );
        }
    }

    pub(super) fn action_duplicate(&mut self, tx: &mut Tx) {
        if self.mode.is_editing() || self.selection.is_empty() {
            return;
        }
        let (next, new_ids) = duplicate_steps(self.flow(), &self.selection);
        if new_ids.is_empty() {
            return;
        }
        if self.history_mut().push(next) {
            self.selected_lane = None;
            self.update_chrome(super::state::ChromeState::clear_aux_selections);
            self.selection = new_ids.iter().cloned().collect();
            self.reconcile_after_flow_change(Some(tx));
            self.sync_inspector_inputs();
            self.pan_selection_into_view(&new_ids);
            let n = new_ids.len();
            self.set_status(
                format!("Duplicated {n} shape{}.", if n == 1 { "" } else { "s" }),
                false,
            );
        }
    }

    pub(super) fn action_start_connect_mode(&mut self, tx: &mut Tx) {
        if !self.mode.is_idle() {
            return;
        }
        let Some(step_id) = self.single_selected_step_id() else {
            self.set_status("Select a shape first, then press C to connect.", false);
            return;
        };
        self.dispatch_hover(HoverEvent::Clear, Some(tx));
        self.mode = EditorMode::ConnectingFromStep { from_step: step_id };
        self.set_status(
            "Click a target shape to connect, or press Escape to cancel.",
            false,
        );
    }

    pub(super) fn toggle_page_splitting(&mut self, tx: &mut Tx) {
        let active = page_break_columns(self.flow(), DEFAULT_MAX_COLS_PER_PAGE);
        if !active.is_empty() {
            self.update_chrome(|c| c.page_view = PageViewMode::All);
            self.apply_edit_and_sync(reset_page_breaks, Some(tx));
            self.set_status("Page splitting disabled.", false);
            return;
        }
        let auto_next = enable_auto_page_breaks(self.flow(), DEFAULT_MAX_COLS_PER_PAGE);
        if auto_next.page_breaks.is_some() {
            let page_count = split_flow_pages(&auto_next, DEFAULT_MAX_COLS_PER_PAGE).len();
            self.apply_edit_and_sync(|_| auto_next, Some(tx));
            self.set_status(
                format!("Page splitting enabled ({page_count} pages)."),
                false,
            );
            return;
        }
        let max_col = self.flow().steps.iter().map(|s| s.col).max().unwrap_or(0);
        if max_col >= 1 {
            let mid = max_col.div_ceil(2);
            self.apply_edit_and_sync(|f| flow_core::set_page_breaks(f, vec![mid]), Some(tx));
            self.set_status(
                format!("Page splitting enabled (cut before Col {}).", mid + 1),
                false,
            );
        } else {
            self.set_status(
                "Add at least two columns to split into multiple pages.",
                false,
            );
        }
    }

    pub(super) fn set_page_view_mode(&mut self, mode: PageViewMode) {
        self.slots.update(&CHROME_SLOT, |c| {
            c.page_view = mode;
        });
        self.fit_view();
    }
}
