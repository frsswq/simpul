//! Main Rune desktop editor view: two-row Figma-style top ribbon, fixed slim stencil rail,
//! vector + overlay canvas viewport, direct manipulation, `AutoConnect`, and inline editing.

mod actions;
mod commands;
mod context_menu;
mod discard;
mod drafts;
mod icons;
mod io;
mod layout_cache;
mod palette_ui;
mod panels;
mod paste;
mod perf;
mod pointer;
mod ribbon;
mod sheets;
mod state;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Instant;

use flow_core::{
    DEFAULT_COALESCE_WINDOW, DEFAULT_MAX_COLS_PER_PAGE, DraftStore, Flow, OffPageConnector,
    StepKind, Workbook, page_break_columns, split_flow_pages,
};
use rune::{App, Cx, El, Key, KeyEvent, MenuItem, TextEdit, Tx, Waker, col, row};
use simpul_kernel::{CommandRegistry, Seq, StateSlots, Token};

use self::commands::default_command_registry;
use self::discard::ActiveDiscardPrompt;
use self::drafts::DraftWriteReply;
use self::layout_cache::LayoutCache;
use self::perf::{PERF_SLOT, PerfMonitorHandle};
pub(crate) use self::perf::{PerfConfig, emit_launch_mark};
pub(crate) use self::sheets::StartupInspectOptions;
use self::sheets::{SheetState, resolve_startup_workbook};
pub use self::sheets::{StartupDocument, StartupOverlay};
use self::state::{
    CHROME_SLOT, CLIPBOARD_SLOT, COMMAND_PALETTE_SLOT, CONTEXT_MENU_SLOT, ChromeState,
    CommandPaletteState, ContextMenuState, DRAFT_SLOT, DiscardPromptState, DraftAutosaveState,
    DraftLibraryState, EditorMode, HeaderSelection, HoverState, HoveredGap, HoveredPort,
    InlineEditTarget, OUTLINE_SIDEBAR_SLOT, OpenFileState, PageViewMode, SaveFileState,
    StatusMessage, ToolbarMenu, reconcile_editor_state,
};
pub use self::state::{verify_desktop_state_machines, verify_desktop_state_machines_with_traces};
use crate::camera::Camera;
use crate::theme::{
    FORMAT_BAR_HEIGHT, PAGE_TAB_HEIGHT, PASTEBOARD, SHAPES_RAIL_WIDTH, STATUS_BAR_HEIGHT,
    TOOLBAR_HEIGHT, rgb,
};

pub(crate) struct FlowchartEditor {
    sheets: Vec<SheetState>,
    active_sheet: usize,
    clean_workbook: Workbook,
    doc_gen: u64,
    selection: HashSet<String>,
    selected_lane: Option<String>,
    quick_kind: StepKind,
    camera: Camera,
    canvas_rect: [f32; 4],
    window_size: (f32, f32),
    needs_initial_fit: bool,
    needs_layout_probe: bool,
    last_clock: f64,
    slots: StateSlots,
    commands: CommandRegistry,
    space_pan_held: bool,
    mode: EditorMode,
    hover: HoverState,
    hover_seq: Seq,
    pending_hover_grace: Option<(Token, f64)>,
    open_state: OpenFileState,
    open_seq: Seq,
    save_state: SaveFileState,
    save_seq: Seq,
    discard_state: DiscardPromptState,
    discard_seq: Seq,
    active_discard_prompt: Option<ActiveDiscardPrompt>,
    draft_autosave: DraftAutosaveState,
    draft_autosave_seq: Seq,
    pending_draft_debounce: Option<(Token, f64)>,
    draft_reply_tx: mpsc::Sender<DraftWriteReply>,
    draft_reply_rx: mpsc::Receiver<DraftWriteReply>,
    waker: Option<Waker>,

    // Editable text state (inline canvas edit, command palette, ribbon inputs, outline)
    inline_editor: TextEdit,
    palette_query: TextEdit,
    font_size_input: TextEdit,
    spacing_h_input: TextEdit,
    spacing_v_input: TextEdit,
    step_number_input: TextEdit,
    font_search_input: TextEdit,
    outline_input: TextEdit,

    // File tracking, local draft persistence & cached layout
    current_file: Option<PathBuf>,
    draft_store: Option<DraftStore>,
    wall_clock_secs: fn() -> u64,
    last_window_title: String,
    layout_cache: LayoutCache,
}

impl FlowchartEditor {
    pub(crate) fn new(
        drafts_dir: Option<PathBuf>,
        startup_document: StartupDocument,
        startup_inspect: StartupInspectOptions,
        perf_config: PerfConfig,
        initial_window_size: (f32, f32),
        wall_clock_secs: fn() -> u64,
    ) -> Self {
        let draft_store = drafts_dir.map(DraftStore::new);
        let initial_drafts = draft_store
            .as_ref()
            .and_then(|store| store.list_drafts().ok())
            .unwrap_or_default();
        let (initial_workbook, current_file, active_draft_id, startup_status) =
            resolve_startup_workbook(startup_document, draft_store.as_ref(), &initial_drafts);
        let clean_workbook = initial_workbook.clone();
        let active_sheet = initial_workbook
            .active_sheet
            .min(initial_workbook.sheets.len().saturating_sub(1));
        let sheets: Vec<SheetState> = initial_workbook
            .sheets
            .into_iter()
            .map(SheetState::from_sheet)
            .collect();

        let (draft_reply_tx, draft_reply_rx) = mpsc::channel();

        let mut chrome = ChromeState::default();
        if let Some(msg) = startup_status {
            chrome.status = Some(msg);
        }
        let mut slots = StateSlots::new();
        slots.insert(&CHROME_SLOT, chrome);
        slots.insert(&CONTEXT_MENU_SLOT, ContextMenuState::Closed);
        slots.insert(&COMMAND_PALETTE_SLOT, CommandPaletteState::Closed);
        slots.insert(&CLIPBOARD_SLOT, None);
        slots.insert(
            &panels::SHEET_TAB_SCROLL_SLOT,
            panels::SheetTabScroll::default(),
        );
        slots.insert(
            &DRAFT_SLOT,
            DraftLibraryState {
                active_draft_id,
                drafts: initial_drafts,
            },
        );
        slots.insert(&PERF_SLOT, PerfMonitorHandle::new(perf_config));

        let top_h = TOOLBAR_HEIGHT + FORMAT_BAR_HEIGHT;
        let bottom_h = PAGE_TAB_HEIGHT + STATUS_BAR_HEIGHT;
        let est_w = (initial_window_size.0 - SHAPES_RAIL_WIDTH).max(320.0);
        let est_h = (initial_window_size.1 - top_h - bottom_h).max(200.0);

        let mut palette_query = TextEdit::new("");
        palette_query.set_single_line(true);
        let mut font_size_input = TextEdit::new("");
        font_size_input.set_single_line(true);
        let mut spacing_h_input = TextEdit::new("");
        spacing_h_input.set_single_line(true);
        let mut spacing_v_input = TextEdit::new("");
        spacing_v_input.set_single_line(true);
        let mut step_number_input = TextEdit::new("");
        step_number_input.set_single_line(true);
        let mut font_search_input = TextEdit::new("");
        font_search_input.set_single_line(true);
        let mut outline_input = TextEdit::new("");
        outline_input.set_single_line(true);

        let mut editor = Self {
            sheets,
            active_sheet,
            clean_workbook,
            doc_gen: 0,
            selection: HashSet::new(),
            selected_lane: None,
            quick_kind: StepKind::Process,
            camera: Camera::default(),
            canvas_rect: [SHAPES_RAIL_WIDTH, top_h, est_w, est_h],
            window_size: initial_window_size,
            needs_initial_fit: true,
            needs_layout_probe: true,
            last_clock: 0.0,
            slots,
            commands: default_command_registry(),
            space_pan_held: false,
            mode: EditorMode::Idle,
            hover: HoverState::Hidden,
            hover_seq: Seq::default(),
            pending_hover_grace: None,
            open_state: OpenFileState::Idle,
            open_seq: Seq::default(),
            save_state: SaveFileState::Idle,
            save_seq: Seq::default(),
            discard_state: DiscardPromptState::Idle,
            discard_seq: Seq::default(),
            active_discard_prompt: None,
            draft_autosave: DraftAutosaveState::Idle,
            draft_autosave_seq: Seq::default(),
            pending_draft_debounce: None,
            draft_reply_tx,
            draft_reply_rx,
            waker: None,
            inline_editor: TextEdit::new(""),
            palette_query,
            font_size_input,
            spacing_h_input,
            spacing_v_input,
            step_number_input,
            font_search_input,
            outline_input,
            current_file,
            draft_store,
            wall_clock_secs,
            last_window_title: String::new(),
            layout_cache: LayoutCache::default(),
        };

        editor.init_outline_sidebar();
        editor.apply_startup_inspect_options(&startup_inspect);
        editor.sync_inspector_inputs();
        editor.fit_view();
        editor
    }

    pub(crate) fn setup(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    pub(crate) fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        self.last_clock = clock;
        let mut changed = false;

        self.sync_window_title(tx);
        if self.poll_hover_grace(clock, tx) {
            changed = true;
        }
        if self.poll_draft_autosave(clock, tx) {
            changed = true;
        }

        // Probe actual viewport and window bounds so hit-testing, fit-view, and overlays
        // stay exact across initial layout, resizes, and outline sidebar toggles.
        tx.read_layout("canvas-viewport", |ed: &mut Self, rect, _tx| {
            if let Some(r) = rect
                && r[2] > 1.0
                && r[3] > 1.0
            {
                let size_changed = (ed.canvas_rect[2] - r[2]).abs() > 0.5
                    || (ed.canvas_rect[3] - r[3]).abs() > 0.5;
                ed.canvas_rect = r;
                if ed.needs_initial_fit || (ed.needs_layout_probe && size_changed) {
                    ed.needs_initial_fit = false;
                    ed.needs_layout_probe = false;
                    ed.fit_view();
                } else {
                    ed.needs_layout_probe = false;
                }
            }
        });
        tx.read_layout("root-window", |ed: &mut Self, rect, _tx| {
            if let Some(r) = rect
                && r[2] > 1.0
                && r[3] > 1.0
            {
                ed.window_size = (r[2], r[3]);
            }
        });

        changed
    }

    pub(crate) fn on_key_up_capture(&mut self, ev: &KeyEvent, _tx: &mut Tx) -> bool {
        if matches!(&ev.key, Key::Text(s) if s == " ") && self.space_pan_held {
            self.space_pan_held = false;
            return true;
        }
        false
    }

    pub(crate) fn attach_app_menus(app: App<Self>) -> App<Self> {
        app.menu_item(MenuItem::new("New Flowchart", Self::action_new).menu("File"))
            .menu_item(MenuItem::new("Open...", Self::action_open).menu("File"))
            .menu_item(MenuItem::new("Save", Self::action_save).menu("File"))
            .menu_item(MenuItem::new("Save As...", Self::action_save_as).menu("File"))
            .menu_item(
                MenuItem::submenu(
                    "Export",
                    [
                        MenuItem::new("Visio (.vsdx)...", Self::action_export_vsdx),
                        MenuItem::new("draw.io (.drawio)...", Self::action_export_drawio),
                        MenuItem::new("jalur JSON (.json)...", Self::action_export_json),
                        MenuItem::new("PDF Document (.pdf)...", Self::action_export_pdf),
                        MenuItem::new("SVG Vector (.svg)...", Self::action_export_svg),
                        MenuItem::new("PNG Image (.png)...", Self::action_export_png),
                    ],
                )
                .menu("File"),
            )
            .menu_item(MenuItem::new("Undo", Self::action_undo).menu("Edit"))
            .menu_item(MenuItem::new("Redo", Self::action_redo).menu("Edit"))
            .menu_item(MenuItem::new("Cut", Self::action_cut).menu("Edit"))
            .menu_item(MenuItem::new("Copy", Self::action_copy).menu("Edit"))
            .menu_item(MenuItem::new("Paste", Self::action_paste).menu("Edit"))
            .menu_item(MenuItem::new("Duplicate", Self::action_duplicate).menu("Edit"))
            .menu_item(MenuItem::new("Delete", Self::action_delete).menu("Edit"))
            .menu_item(
                MenuItem::new("Select All", |ed: &mut Self, _| ed.action_select_all()).menu("Edit"),
            )
            .menu_item(MenuItem::new("Number Shapes", Self::action_renumber).menu("Edit"))
            .menu_item(
                MenuItem::new("Zoom In", |ed: &mut Self, _| ed.action_zoom_in()).menu("View"),
            )
            .menu_item(
                MenuItem::new("Zoom Out", |ed: &mut Self, _| ed.action_zoom_out()).menu("View"),
            )
            .menu_item(
                MenuItem::new("Fit to Window", |ed: &mut Self, _| ed.action_zoom_fit())
                    .menu("View"),
            )
            .menu_item(
                MenuItem::new("Toggle Outline Sidebar", |ed: &mut Self, _| {
                    ed.toggle_outline_sidebar();
                })
                .menu("View"),
            )
            .menu_item(
                MenuItem::new("Toggle Performance HUD", |ed: &mut Self, _| {
                    ed.toggle_perf_hud();
                })
                .menu("View"),
            )
            .menu_item(
                MenuItem::new("Command Palette...", Self::toggle_command_palette).menu("View"),
            )
    }

    pub(crate) fn on_open_files(&mut self, paths: &[PathBuf], tx: &mut Tx) {
        if let Some(path) = paths.first() {
            self.request_open_path(path.clone(), tx);
        }
    }

    pub(crate) fn view(&self, _cx: &mut Cx<Self>) -> El {
        let mut workspace = row()
            .grow(1.0)
            .w_full()
            .min_h(0.0)
            .child(self.render_palette())
            .child(self.render_canvas_viewport());
        if let Some(outline_sidebar) = self.render_outline_sidebar() {
            workspace = workspace.child(outline_sidebar);
        }

        let mut root = col()
            .key("root-window")
            .w_full()
            .h_full()
            .fill(rgb(PASTEBOARD))
            .on_drop_files(|ed: &mut Self, paths, tx| {
                if let Some(path) = paths.first() {
                    ed.request_open_path(path.clone(), tx);
                }
            })
            .child(self.render_top_ribbon())
            .child(workspace)
            .child(self.render_sheet_tab_bar())
            .child(self.render_status_bar());

        if let Some(overlay) = self.render_perf_hud() {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.render_ribbon_popover() {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.render_context_menu() {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.render_command_palette() {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.render_discard_modal() {
            root = root.child(overlay);
        }
        root
    }

    pub(super) fn flow(&self) -> &Flow {
        self.history().current()
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.workbook() != self.clean_workbook
    }

    pub(super) fn sync_window_title(&mut self, tx: &mut Tx) {
        let doc_label = self
            .current_file
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
            .or_else(|| {
                self.flow()
                    .fields
                    .get("title")
                    .filter(|t| !t.trim().is_empty())
                    .cloned()
            })
            .unwrap_or_else(|| "Untitled Flowchart".to_owned());
        let dirty_suffix = if self.is_dirty() { "*" } else { "" };
        let next_title = format!("{doc_label}{dirty_suffix} - Simpul");
        if self.last_window_title != next_title {
            tx.set_title(&next_title);
            self.last_window_title = next_title;
        }
    }

    pub(in crate::editor) fn selected_header(&self) -> Option<HeaderSelection> {
        self.slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.selected_header)
    }

    pub(in crate::editor) fn selected_document(&self) -> Option<String> {
        self.slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.selected_document.clone())
    }

    pub(in crate::editor) fn hovered_gap(&self) -> Option<HoveredGap> {
        self.slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.hovered_gap.clone())
    }

    pub(in crate::editor) fn hovered_port(&self) -> Option<HoveredPort> {
        self.slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.hovered_port.clone())
    }

    pub(in crate::editor) fn hovered_logo(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_some_and(|chrome| chrome.hovered_logo)
    }

    pub(in crate::editor) fn page_view_mode(&self) -> PageViewMode {
        self.slots
            .get(&CHROME_SLOT)
            .map_or(PageViewMode::All, |chrome| chrome.page_view)
    }

    pub(in crate::editor) fn current_horizontal_gap(
        &self,
        target: self::state::HorizontalGap,
    ) -> u16 {
        Self::effective_horizontal_gap(self.flow(), target)
    }

    /// Return the flow currently shown in the canvas viewport (either full flow or one split page).
    pub(super) fn displayed_flow(&self) -> Flow {
        match self.page_view_mode() {
            PageViewMode::All => self.flow().clone(),
            PageViewMode::Page(idx) => {
                let pages = split_flow_pages(self.flow(), DEFAULT_MAX_COLS_PER_PAGE);
                pages
                    .into_iter()
                    .nth(idx)
                    .map_or_else(|| self.flow().clone(), |page| page.flow)
            }
        }
    }

    /// Return `(flow, off_page_connectors, page_break_cols)` for painting.
    pub(super) fn active_page_info(&self) -> (Flow, Vec<OffPageConnector>, Vec<u16>) {
        let full = self.flow();
        match self.page_view_mode() {
            PageViewMode::All => (
                full.clone(),
                Vec::new(),
                page_break_columns(full, DEFAULT_MAX_COLS_PER_PAGE),
            ),
            PageViewMode::Page(idx) => {
                let pages = split_flow_pages(full, DEFAULT_MAX_COLS_PER_PAGE);
                if let Some(page) = pages.into_iter().nth(idx) {
                    (page.flow, page.off_page_connectors, Vec::new())
                } else {
                    (full.clone(), Vec::new(), Vec::new())
                }
            }
        }
    }

    pub(super) fn show_minimap(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_some_and(|chrome| chrome.show_minimap)
    }

    pub(super) fn show_grid(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_some_and(|chrome| chrome.show_grid)
    }

    pub(in crate::editor) fn toolbar_menu(&self) -> ToolbarMenu {
        self.slots
            .get(&CHROME_SLOT)
            .map_or(ToolbarMenu::Closed, |chrome| chrome.toolbar_menu)
    }

    pub(in crate::editor) fn status_message(&self) -> Option<&StatusMessage> {
        self.slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.status.as_ref())
    }

    pub(in crate::editor) fn update_chrome<R>(
        &mut self,
        f: impl FnOnce(&mut ChromeState) -> R,
    ) -> R {
        self.slots.update(&CHROME_SLOT, f)
    }

    pub(super) fn close_popovers(&mut self) {
        self.slots
            .update(&CONTEXT_MENU_SLOT, |m| *m = ContextMenuState::Closed);
        self.update_chrome(|chrome| {
            chrome.toolbar_menu = ToolbarMenu::Closed;
        });
    }

    pub(super) fn sync_inspector_inputs(&mut self) {
        let font_size_str = self
            .current_text_target()
            .and_then(|target| ribbon::summarize_text_format(self.flow(), &target).size)
            .map_or_else(String::new, |sz| sz.to_string());
        let h_val = if let Some(col) = self.selected_spacing_column() {
            self.flow().spacing.effective_col_gap_px(col)
        } else {
            self.flow().spacing.effective_horizontal()
        };
        let v_val = if let Some((lane_id, track)) = self.selected_spacing_row() {
            self.flow().spacing.effective_row_gap_px(&lane_id, track)
        } else {
            self.flow().spacing.effective_vertical()
        };
        let step_num_str = self
            .single_selected_step_id()
            .and_then(|id| self.flow().steps.iter().find(|s| s.id == id))
            .map_or_default(|s| s.number.clone());

        if self.font_size_input.text != font_size_str {
            self.font_size_input.text = font_size_str;
            let len = self.font_size_input.text.len();
            self.font_size_input.set_caret(len);
        }
        let h_str = h_val.to_string();
        if self.spacing_h_input.text != h_str {
            self.spacing_h_input.text = h_str;
            let len = self.spacing_h_input.text.len();
            self.spacing_h_input.set_caret(len);
        }
        let v_str = v_val.to_string();
        if self.spacing_v_input.text != v_str {
            self.spacing_v_input.text = v_str;
            let len = self.spacing_v_input.text.len();
            self.spacing_v_input.set_caret(len);
        }
        if self.step_number_input.text != step_num_str {
            self.step_number_input.text = step_num_str;
            let len = self.step_number_input.text.len();
            self.step_number_input.set_caret(len);
        }
    }

    pub(super) fn reconcile_after_flow_change(&mut self, mut tx: Option<&mut Tx>) {
        self.doc_gen = self.doc_gen.wrapping_add(1);
        let flow = self.history().current().clone();
        debug_assert!(
            flow.check_invariants().is_ok(),
            "Flow invariant violated after edit: {:?}",
            flow.check_invariants()
        );
        debug_assert!(
            self.history().check_invariants().is_ok(),
            "History invariant violated after edit: {:?}",
            self.history().check_invariants()
        );
        let inline_cancelled = reconcile_editor_state(
            &flow,
            &mut self.selection,
            &mut self.selected_lane,
            &mut self.mode,
            &mut self.hover,
        );
        let sheet_edit_cancelled = match self.mode {
            EditorMode::InlineEditing {
                target: InlineEditTarget::SheetTab(idx),
            } if idx >= self.sheets.len() => {
                self.mode = EditorMode::Idle;
                true
            }
            EditorMode::DraggingSheetTab { from_index, .. } if from_index >= self.sheets.len() => {
                self.mode = EditorMode::Idle;
                false
            }
            _ => false,
        };
        let valid_lanes: HashSet<&str> = flow.lanes.iter().map(|l| l.id.as_str()).collect();
        let valid_steps: HashSet<&str> = flow.steps.iter().map(|s| s.id.as_str()).collect();
        let valid_lines: HashSet<&str> = flow.lines.iter().map(|l| l.id.as_str()).collect();
        self.slots.update(&CONTEXT_MENU_SLOT, |menu| {
            menu.reconcile(&valid_lanes, &valid_steps, &valid_lines);
        });
        let page_count = split_flow_pages(&flow, DEFAULT_MAX_COLS_PER_PAGE).len();
        let has_other_selection = !self.selection.is_empty() || self.selected_lane.is_some();
        self.update_chrome(|chrome| {
            chrome.page_view.reconcile(page_count);
            chrome.reconcile_document_selection(&flow, has_other_selection);
        });
        let outline_edit_cancelled = self
            .slots
            .get(&OUTLINE_SIDEBAR_SLOT)
            .is_some_and(|s| s.interaction.is_editing_text());
        self.slots
            .update(&OUTLINE_SIDEBAR_SLOT, |state| state.reconcile(&flow));
        let outline_still_editing = self
            .slots
            .get(&OUTLINE_SIDEBAR_SLOT)
            .is_some_and(|s| s.interaction.is_editing_text());
        if (inline_cancelled
            || sheet_edit_cancelled
            || (outline_edit_cancelled && !outline_still_editing))
            && let Some(t) = tx.as_deref_mut()
        {
            t.blur();
        }
        if let Some(t) = tx.as_deref_mut() {
            self.sync_window_title(t);
        }
        self.schedule_draft_autosave(tx);
    }

    pub(super) fn apply_coalesced_edit(
        &mut self,
        group: impl Into<String>,
        edit: impl FnOnce(&Flow) -> Flow,
        tx: Option<&mut Tx>,
    ) {
        let next = edit(self.flow());
        if self
            .history_mut()
            .push_coalesced(group, next, Instant::now(), DEFAULT_COALESCE_WINDOW)
        {
            self.reconcile_after_flow_change(tx);
        }
    }

    pub(super) fn apply_edit_and_sync(
        &mut self,
        edit: impl FnOnce(&Flow) -> Flow,
        tx: Option<&mut Tx>,
    ) {
        let next = edit(self.flow());
        if self.history_mut().push(next) {
            self.reconcile_after_flow_change(tx);
            self.sync_inspector_inputs();
        }
    }

    pub(super) fn set_status(&mut self, text: impl Into<String>, is_error: bool) {
        let message = StatusMessage {
            text: text.into(),
            is_error,
        };
        self.update_chrome(|chrome| {
            chrome.status = Some(message);
        });
    }

    fn single_selected_id(&self) -> Option<&str> {
        if self.selection.len() == 1 {
            self.selection.iter().next().map(String::as_str)
        } else {
            None
        }
    }

    pub(super) fn single_selected_step_id(&self) -> Option<String> {
        let id = self.single_selected_id()?;
        self.flow()
            .steps
            .iter()
            .any(|s| s.id == id)
            .then(|| id.to_owned())
    }

    pub(super) fn single_selected_line_id(&self) -> Option<String> {
        let id = self.single_selected_id()?;
        self.flow()
            .lines
            .iter()
            .any(|l| l.id == id)
            .then(|| id.to_owned())
    }
}
