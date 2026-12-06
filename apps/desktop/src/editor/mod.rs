//! Main GPUI desktop editor view: two-row Figma-style top ribbon, collapsible stencil palette,
//! custom `canvas()` viewport, direct manipulation, `AutoConnect`, and inline step editing.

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
mod perf;
mod pointer;
mod ribbon;
mod sheets;
mod state;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use flow_core::{
    DEFAULT_COALESCE_WINDOW, DEFAULT_MAX_COLS_PER_PAGE, DraftStore, Flow, MAX_FONT_SIZE,
    MIN_FONT_SIZE, OffPageConnector, StepKind, TextStylePatch, Workbook, load_workbook_bytes,
    page_break_columns, sample_flow, set_column_gap, set_document, set_layout_spacing, set_row_gap,
    split_flow_pages, update_step_number,
};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, ExternalPaths, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyUpEvent, MouseButton, ParentElement as _, Pixels,
    Render, Styled as _, Subscription, Window, px, rgb,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui_component::{h_flex, v_flex};
use simpul_kernel::{CommandRegistry, Seq, StateSlots};

pub(crate) use self::actions::{
    CancelAction, CompactGrid, CopySelected, CutSelected, DeleteSelected, DuplicateSelected,
    EditSelectedStep, ExportDrawio, ExportPdf, ExportPng, ExportVsdx, NewFlow, OpenCommandPalette,
    OpenFlow, PasteClipboard, Quit, Redo, RenumberSteps, SaveFlow, SaveFlowAs, SelectAll,
    StartConnectMode, ToggleMinimap, TogglePerfHud, Undo, ZoomFit, ZoomIn, ZoomOut,
};
use self::commands::default_command_registry;
use self::layout_cache::LayoutCache;
use self::perf::{PERF_SLOT, PerfMonitorHandle};
pub(crate) use self::perf::{PerfConfig, emit_launch_mark};
use self::sheets::SheetState;
use self::state::{
    CHROME_SLOT, CLIPBOARD_SLOT, COMMAND_PALETTE_SLOT, CONTEXT_MENU_SLOT, ChromeState,
    CommandPaletteState, ContextMenuState, DRAFT_SLOT, DiscardPromptState, DraftAutosaveState,
    DraftLibraryState, EditorMode, HeaderSelection, HoverState, HoveredGap, InlineEditTarget,
    OpenFileState, PageViewMode, SaveFileState, StatusMessage, ToolbarMenu, reconcile_editor_state,
};
pub use self::state::{verify_desktop_state_machines, verify_desktop_state_machines_with_traces};
use crate::camera::Camera;

pub(crate) struct FlowchartEditor {
    sheets: Vec<SheetState>,
    active_sheet: usize,
    clean_workbook: Workbook,
    doc_gen: u64,
    selection: HashSet<String>,
    selected_lane: Option<String>,
    quick_kind: StepKind,
    camera: Camera,
    canvas_bounds: Bounds<Pixels>,
    zoom_slider_bounds: Bounds<Pixels>,
    needs_initial_fit: bool,
    slots: StateSlots,
    commands: CommandRegistry,
    space_pan_held: bool,
    mode: EditorMode,
    hover: HoverState,
    hover_seq: Seq,
    open_state: OpenFileState,
    open_seq: Seq,
    save_state: SaveFileState,
    save_seq: Seq,
    discard_state: DiscardPromptState,
    discard_seq: Seq,
    draft_autosave: DraftAutosaveState,
    draft_autosave_seq: Seq,
    focus_handle: FocusHandle,

    // In-place step text editing & command palette search widgets
    inline_editor: Entity<TextareaState>,
    palette_query_input: Entity<InputState>,

    // Top ribbon numeric & contextual inputs
    font_size_input: Entity<InputState>,
    spacing_h_input: Entity<InputState>,
    spacing_v_input: Entity<InputState>,
    step_number_input: Entity<InputState>,
    step_doc_input: Entity<TextareaState>,
    syncing_inputs: bool,
    needs_inspector_sync: bool,

    // File tracking, local draft persistence & subscriptions
    current_file: Option<PathBuf>,
    draft_store: Option<DraftStore>,
    wall_clock_secs: fn() -> u64,
    last_window_title: String,
    layout_cache: LayoutCache,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for FlowchartEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FlowchartEditor {
    pub(crate) fn new(
        drafts_dir: Option<PathBuf>,
        initial_file: Option<PathBuf>,
        force_sample: bool,
        perf_config: PerfConfig,
        wall_clock_secs: fn() -> u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft_store = drafts_dir.map(DraftStore::new);
        let initial_drafts = draft_store
            .as_ref()
            .and_then(|store| store.list_drafts().ok())
            .unwrap_or_default();
        let (initial_workbook, current_file, active_draft_id, startup_status) = match initial_file {
            Some(path) => match std::fs::read(&path) {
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
                    Err(err) => (
                        Workbook::from_single_flow(sample_flow(), Some("Page-1".to_owned())),
                        None,
                        None,
                        Some(StatusMessage {
                            text: format!("Could not open {}: {err}", path.display()),
                            is_error: true,
                        }),
                    ),
                },
                Err(err) => (
                    Workbook::from_single_flow(sample_flow(), Some("Page-1".to_owned())),
                    None,
                    None,
                    Some(StatusMessage {
                        text: format!("Failed to read {}: {err}", path.display()),
                        is_error: true,
                    }),
                ),
            },
            None if !force_sample => {
                if let Some(store) = draft_store.as_ref()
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
                        Workbook::from_single_flow(sample_flow(), Some("Page-1".to_owned())),
                        None,
                        None,
                        None,
                    )
                }
            }
            None => (
                Workbook::from_single_flow(sample_flow(), Some("Page-1".to_owned())),
                None,
                None,
                None,
            ),
        };
        let clean_workbook = initial_workbook.clone();
        let active_sheet = initial_workbook
            .active_sheet
            .min(initial_workbook.sheets.len().saturating_sub(1));
        let sheets: Vec<SheetState> = initial_workbook
            .sheets
            .into_iter()
            .map(SheetState::from_sheet)
            .collect();
        let focus_handle = cx.focus_handle();

        let inline_editor = cx.new(|cx| TextareaState::new(window, cx).submit_on_enter(true));
        let palette_query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Type a command or shortcut..."));
        let font_size_input = cx.new(|cx| InputState::new(window, cx).placeholder("Mixed"));
        let spacing_h_input = cx.new(|cx| InputState::new(window, cx).placeholder("80"));
        let spacing_v_input = cx.new(|cx| InputState::new(window, cx).placeholder("56"));
        let step_number_input = cx.new(|cx| InputState::new(window, cx).placeholder("1"));
        let step_doc_input =
            cx.new(|cx| TextareaState::new(window, cx).placeholder("Document name (one per line)"));

        let mut subscriptions = Vec::new();

        // Inline step editor events (Rule E2: Enter saves, Shift+Enter newline, Blur saves).
        // Because `mode` transitions out of `InlineEditing` before focus shifts on Escape or
        // reconciliation, Blur only commits when `mode` is still `EditorMode::InlineEditing`.
        subscriptions.push(cx.subscribe_in(
            &inline_editor,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if this.mode.is_editing()
                    && matches!(
                        event,
                        InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur
                    )
                {
                    let value = state.read(cx).value().to_string();
                    this.commit_inline_edit(Some(value), window, cx);
                }
            },
        ));

        // Ribbon font size numeric input (commit on Enter or Blur)
        subscriptions.push(cx.subscribe_in(
            &font_size_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if !this.syncing_inputs
                    && matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                {
                    let raw = state.read(cx).value().trim().to_owned();
                    if let Ok(parsed) = raw.parse::<u16>()
                        && let Some(target) = this.current_text_target()
                    {
                        let clamped = parsed.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
                        this.apply_text_patch(
                            &target,
                            TextStylePatch::Size(Some(clamped)),
                            window,
                            cx,
                        );
                    } else {
                        this.sync_inspector_inputs(window, cx);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus_handle.focus(window, cx);
                    }
                }
            },
        ));

        // Ribbon horizontal margin/spacing input (per-column when a step is selected, else global)
        subscriptions.push(cx.subscribe_in(
            &spacing_h_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if !this.syncing_inputs
                    && matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                {
                    let raw = state.read(cx).value().trim().to_owned();
                    if let Ok(parsed) = raw.parse::<u16>() {
                        if let Some(col) = this.selected_spacing_column() {
                            this.apply_edit_and_sync(
                                |f| set_column_gap(f, col, Some(parsed)),
                                window,
                                cx,
                            );
                        } else {
                            let mut next_spacing = this.flow().spacing.clone();
                            next_spacing.horizontal = Some(parsed);
                            this.apply_edit_and_sync(
                                |f| set_layout_spacing(f, next_spacing.clone()),
                                window,
                                cx,
                            );
                        }
                    } else {
                        this.sync_inspector_inputs(window, cx);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus_handle.focus(window, cx);
                    }
                }
            },
        ));

        // Ribbon vertical margin/spacing input (per-row/lane when selected, else global)
        subscriptions.push(cx.subscribe_in(
            &spacing_v_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if !this.syncing_inputs
                    && matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                {
                    let raw = state.read(cx).value().trim().to_owned();
                    if let Ok(parsed) = raw.parse::<u16>() {
                        if let Some((lane_id, track)) = this.selected_spacing_row() {
                            this.apply_edit_and_sync(
                                |f| set_row_gap(f, &lane_id, track, Some(parsed)),
                                window,
                                cx,
                            );
                        } else {
                            let mut next_spacing = this.flow().spacing.clone();
                            next_spacing.vertical = Some(parsed);
                            this.apply_edit_and_sync(
                                |f| set_layout_spacing(f, next_spacing.clone()),
                                window,
                                cx,
                            );
                        }
                    } else {
                        this.sync_inspector_inputs(window, cx);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus_handle.focus(window, cx);
                    }
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &step_number_input,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                if !this.syncing_inputs
                    && matches!(event, InputEvent::Change)
                    && let Some(step_id) = this.single_selected_step_id()
                {
                    let val = state.read(cx).value().to_string();
                    this.apply_coalesced_edit(
                        format!("step:number:{step_id}"),
                        |flow| update_step_number(flow, &step_id, val.clone()),
                        cx,
                    );
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &step_doc_input,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                if !this.syncing_inputs
                    && matches!(event, InputEvent::Change)
                    && let Some(step_id) = this.single_selected_step_id()
                {
                    let val = state.read(cx).value().to_string();
                    let doc = (!val.is_empty()).then_some(val);
                    this.apply_coalesced_edit(
                        format!("step:doc:{step_id}"),
                        |flow| set_document(flow, &step_id, doc.clone()),
                        cx,
                    );
                }
            },
        ));

        // Command palette search box events (typing resets selection; Enter executes).
        subscriptions.push(cx.subscribe_in(
            &palette_query_input,
            window,
            |this, _state, event: &InputEvent, window, cx| {
                if !this.is_command_palette_open() {
                    return;
                }
                match event {
                    InputEvent::Change => {
                        this.slots.update(&COMMAND_PALETTE_SLOT, |st| {
                            if let CommandPaletteState::Open { selected_index } = st {
                                *selected_index = 0;
                            }
                        });
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.run_selected_palette_command(window, cx);
                    }
                    _ => {}
                }
            },
        ));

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
            &DRAFT_SLOT,
            DraftLibraryState {
                active_draft_id,
                drafts: initial_drafts,
            },
        );
        slots.insert(&PERF_SLOT, PerfMonitorHandle::new(perf_config));

        let mut editor = Self {
            sheets,
            active_sheet,
            clean_workbook,
            doc_gen: 0,
            selection: HashSet::new(),
            selected_lane: None,
            quick_kind: StepKind::Process,
            camera: Camera::default(),
            canvas_bounds: Bounds::default(),
            zoom_slider_bounds: Bounds::default(),
            needs_initial_fit: true,
            slots,
            commands: default_command_registry(),
            space_pan_held: false,
            mode: EditorMode::Idle,
            hover: HoverState::Hidden,
            hover_seq: Seq::default(),
            open_state: OpenFileState::Idle,
            open_seq: Seq::default(),
            save_state: SaveFileState::Idle,
            save_seq: Seq::default(),
            discard_state: DiscardPromptState::Idle,
            discard_seq: Seq::default(),
            draft_autosave: DraftAutosaveState::Idle,
            draft_autosave_seq: Seq::default(),
            focus_handle,
            inline_editor,
            palette_query_input,
            font_size_input,
            spacing_h_input,
            spacing_v_input,
            step_number_input,
            step_doc_input,
            syncing_inputs: false,
            needs_inspector_sync: false,
            current_file,
            draft_store,
            wall_clock_secs,
            last_window_title: String::new(),
            layout_cache: LayoutCache::default(),
            _subscriptions: subscriptions,
        };

        editor.init_font_picker(window, cx);
        editor.sync_inspector_inputs(window, cx);
        editor
    }

    fn flow(&self) -> &Flow {
        self.history().current()
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.workbook() != self.clean_workbook
    }

    pub(in crate::editor) fn selected_header(&self) -> Option<HeaderSelection> {
        self.slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.selected_header)
    }

    pub(in crate::editor) fn hovered_gap(&self) -> Option<HoveredGap> {
        self.slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.hovered_gap.clone())
    }

    pub(in crate::editor) fn hovered_logo(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_some_and(|chrome| chrome.hovered_logo)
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

    /// Return `(flow, off_page_connectors, page_break_cols, optional_preview_banner)` for painting.
    pub(super) fn active_page_info(
        &self,
    ) -> (Flow, Vec<OffPageConnector>, Vec<u16>, Option<String>) {
        let full = self.flow();
        match self.page_view_mode() {
            PageViewMode::All => (
                full.clone(),
                Vec::new(),
                page_break_columns(full, DEFAULT_MAX_COLS_PER_PAGE),
                None,
            ),
            PageViewMode::Page(idx) => {
                let pages = split_flow_pages(full, DEFAULT_MAX_COLS_PER_PAGE);
                let total = pages.len();
                if let Some(page) = pages.into_iter().nth(idx) {
                    let banner = format!(
                        "Print Preview · Page {} of {total}  (Click to return to All)",
                        page.page_number
                    );
                    (
                        page.flow,
                        page.off_page_connectors,
                        Vec::new(),
                        Some(banner),
                    )
                } else {
                    (full.clone(), Vec::new(), Vec::new(), None)
                }
            }
        }
    }

    fn show_minimap(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_some_and(|chrome| chrome.show_minimap)
    }

    fn show_grid(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_some_and(|chrome| chrome.show_grid)
    }

    fn toolbar_menu(&self) -> ToolbarMenu {
        self.slots
            .get(&CHROME_SLOT)
            .map_or(ToolbarMenu::Closed, |chrome| chrome.toolbar_menu)
    }

    fn status(&self) -> Option<&StatusMessage> {
        self.slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.status.as_ref())
    }

    fn update_chrome<R>(&mut self, f: impl FnOnce(&mut ChromeState) -> R) -> R {
        self.slots.update(&CHROME_SLOT, f)
    }

    pub(super) fn reconcile_after_flow_change(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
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
        let sheet_edit_cancelled = if let EditorMode::InlineEditing {
            target: InlineEditTarget::SheetTab(idx),
        } = self.mode
            && idx >= self.sheets.len()
        {
            self.mode = EditorMode::Idle;
            true
        } else {
            false
        };
        let valid_lanes: HashSet<&str> = flow.lanes.iter().map(|l| l.id.as_str()).collect();
        let valid_steps: HashSet<&str> = flow.steps.iter().map(|s| s.id.as_str()).collect();
        let valid_lines: HashSet<&str> = flow.lines.iter().map(|l| l.id.as_str()).collect();
        self.slots.update(&CONTEXT_MENU_SLOT, |menu| {
            menu.reconcile(&valid_lanes, &valid_steps, &valid_lines);
        });
        let page_count = split_flow_pages(&flow, DEFAULT_MAX_COLS_PER_PAGE).len();
        self.update_chrome(|chrome| chrome.page_view.reconcile(page_count));
        if (inline_cancelled || sheet_edit_cancelled)
            && let Some(win) = window
        {
            self.focus_handle.focus(win, cx);
        }
        self.schedule_draft_autosave(cx);
    }

    pub(super) fn apply_coalesced_edit(
        &mut self,
        group: impl Into<String>,
        edit: impl FnOnce(&Flow) -> Flow,
        cx: &mut Context<Self>,
    ) {
        let next = edit(self.flow());
        if self
            .history_mut()
            .push_coalesced(group, next, Instant::now(), DEFAULT_COALESCE_WINDOW)
        {
            self.reconcile_after_flow_change(None, cx);
            cx.notify();
        }
    }

    pub(super) fn apply_edit_and_sync(
        &mut self,
        edit: impl FnOnce(&Flow) -> Flow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = edit(self.flow());
        if self.history_mut().push(next) {
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    pub(super) fn set_status(
        &mut self,
        text: impl Into<String>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        let message = StatusMessage {
            text: text.into(),
            is_error,
        };
        self.update_chrome(|chrome| {
            chrome.status = Some(message);
        });
        cx.notify();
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

impl Render for FlowchartEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_inspector_sync {
            self.needs_inspector_sync = false;
            self.sync_inspector_inputs(window, cx);
        }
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
            window.set_window_title(&next_title);
            self.last_window_title = next_title;
        }

        let mut root = v_flex()
            .relative()
            .key_context("FlowchartEditor")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(rgb(crate::theme::PASTEBOARD))
            .font_family(crate::theme::UI_FONT_FAMILY)
            .font_features(crate::theme::font_features_ui())
            .on_action(cx.listener(Self::action_undo))
            .on_action(cx.listener(Self::action_redo))
            .on_action(cx.listener(Self::action_select_all))
            .on_action(cx.listener(Self::action_copy))
            .on_action(cx.listener(Self::action_cut))
            .on_action(cx.listener(Self::action_paste))
            .on_action(cx.listener(Self::action_duplicate))
            .on_action(cx.listener(Self::action_delete))
            .on_action(cx.listener(Self::action_start_connect))
            .on_action(cx.listener(Self::action_toggle_command_palette))
            .on_action(cx.listener(Self::action_new))
            .on_action(cx.listener(Self::action_open))
            .on_action(cx.listener(Self::action_save))
            .on_action(cx.listener(Self::action_save_as))
            .on_action(cx.listener(Self::action_export_drawio))
            .on_action(cx.listener(Self::action_export_vsdx))
            .on_action(cx.listener(Self::action_export_pdf))
            .on_action(cx.listener(Self::action_export_png))
            .on_action(cx.listener(Self::action_zoom_in))
            .on_action(cx.listener(Self::action_zoom_out))
            .on_action(cx.listener(Self::action_zoom_fit))
            .on_action(cx.listener(Self::action_toggle_minimap))
            .on_action(cx.listener(Self::action_toggle_perf_hud))
            .on_action(cx.listener(Self::action_renumber))
            .on_action(cx.listener(Self::action_compact_grid))
            .on_action(cx.listener(Self::action_edit_selected))
            .on_action(cx.listener(Self::action_cancel))
            .on_action(cx.listener(Self::action_quit))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first() {
                    this.request_open_path(path.clone(), window, cx);
                }
            }))
            .on_key_down(cx.listener(Self::handle_grid_key_down))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _window, cx| {
                if event.keystroke.key == "space" {
                    this.space_pan_held = false;
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(Self::on_global_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_global_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_global_mouse_up))
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .min_h(px(0.0))
                    .child(self.render_palette(cx))
                    .child(self.render_canvas_viewport(cx)),
            )
            .child(self.render_status_bar(cx));

        if let Some(overlay) = self.render_perf_hud(cx) {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.render_ribbon_menus(cx) {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.render_context_menu(cx) {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.render_command_palette(cx) {
            root = root.child(overlay);
        }
        root
    }
}
