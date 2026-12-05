//! Main GPUI desktop editor view: toolbar, stencil palette, custom `canvas()` viewport,
//! direct manipulation, `AutoConnect`, inline step editing, and inspector panel.

mod actions;
mod icons;
mod inspector;
mod io;
mod panels;
mod pointer;
mod ribbon;
mod state;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use flow_core::{
    DEFAULT_COALESCE_WINDOW, Flow, History, StepKind, rename_lane, sample_flow, set_document,
    set_field, set_label, update_step_number, update_step_text,
};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, ParentElement as _, Pixels, Render,
    Styled as _, Subscription, Window, px, rgb,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui_component::{h_flex, v_flex};
use simpul_kernel::{CommandRegistry, Seq, StateSlots};

use self::actions::default_command_registry;
pub use self::actions::{
    CancelAction, DeleteSelected, EditSelectedStep, ExportDrawio, ExportPdf, ExportPng, ExportVsdx,
    NewFlow, OpenFlow, Redo, RenumberSteps, SaveFlow, ToggleMinimap, Undo, ZoomFit, ZoomIn,
    ZoomOut,
};
use self::state::{
    CHROME_SLOT, ChromeState, EditorMode, HoverState, OpenFileState, PaneVisibility, StatusMessage,
    ToolbarMenu, reconcile_editor_state,
};
use crate::camera::Camera;

pub struct FlowchartEditor {
    history: History<Flow>,
    doc_gen: u64,
    selection: HashSet<String>,
    selected_lane: Option<String>,
    quick_kind: StepKind,
    camera: Camera,
    canvas_bounds: Bounds<Pixels>,
    needs_initial_fit: bool,
    slots: StateSlots,
    _commands: CommandRegistry,
    space_pan_held: bool,
    mode: EditorMode,
    hover: HoverState,
    hover_seq: Seq,
    open_state: OpenFileState,
    open_seq: Seq,
    focus_handle: FocusHandle,

    // In-place step text editing widget
    inline_editor: Entity<TextareaState>,

    // Inspector inputs
    title_input: Entity<InputState>,
    code_input: Entity<InputState>,
    step_text_input: Entity<TextareaState>,
    step_number_input: Entity<InputState>,
    step_doc_input: Entity<InputState>,
    line_label_input: Entity<InputState>,
    lane_inputs: Vec<(String, Entity<InputState>, Subscription)>,
    syncing_inputs: bool,
    needs_inspector_sync: bool,

    // File tracking & subscriptions
    current_file: Option<PathBuf>,
    last_window_title: String,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for FlowchartEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FlowchartEditor {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_flow = sample_flow();
        let focus_handle = cx.focus_handle();

        let inline_editor = cx.new(|cx| TextareaState::new(window, cx).submit_on_enter(true));
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Flowchart title"));
        let code_input = cx.new(|cx| InputState::new(window, cx).placeholder("SOP-01.02.03"));
        let step_text_input = cx.new(|cx| TextareaState::new(window, cx).rows(3));
        let step_number_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. 1 or 9a"));
        let step_doc_input = cx.new(|cx| InputState::new(window, cx).placeholder("None"));
        let line_label_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Yes or No"));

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

        // Header fields
        for (entity, field_key) in [(&title_input, "title"), (&code_input, "code")] {
            let key = field_key.to_owned();
            subscriptions.push(cx.subscribe_in(
                entity,
                window,
                move |this, state, event: &InputEvent, _window, cx| {
                    if !this.syncing_inputs && matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().to_string();
                        this.apply_coalesced_edit(
                            format!("field:{key}"),
                            |flow| set_field(flow, &key, val.clone()),
                            cx,
                        );
                    }
                },
            ));
        }

        // Selected step inputs
        subscriptions.push(cx.subscribe_in(
            &step_text_input,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                if !this.syncing_inputs
                    && matches!(event, InputEvent::Change)
                    && let Some(step_id) = this.single_selected_step_id()
                {
                    let val = state.read(cx).value().to_string();
                    this.apply_coalesced_edit(
                        format!("step:text:{step_id}"),
                        |flow| update_step_text(flow, &step_id, val.clone()),
                        cx,
                    );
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

        // Selected line label input
        subscriptions.push(cx.subscribe_in(
            &line_label_input,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                if !this.syncing_inputs
                    && matches!(event, InputEvent::Change)
                    && let Some(line_id) = this.single_selected_line_id()
                {
                    let val = state.read(cx).value().to_string();
                    let lbl = (!val.is_empty()).then_some(val);
                    this.apply_coalesced_edit(
                        format!("line:label:{line_id}"),
                        |flow| set_label(flow, &line_id, lbl.clone()),
                        cx,
                    );
                }
            },
        ));

        let mut slots = StateSlots::new();
        slots.insert(&CHROME_SLOT, ChromeState::default());

        let mut editor = Self {
            history: History::new(initial_flow),
            doc_gen: 0,
            selection: HashSet::new(),
            selected_lane: None,
            quick_kind: StepKind::Process,
            camera: Camera::default(),
            canvas_bounds: Bounds::default(),
            needs_initial_fit: true,
            slots,
            _commands: default_command_registry(),
            space_pan_held: false,
            mode: EditorMode::Idle,
            hover: HoverState::Hidden,
            hover_seq: Seq::default(),
            open_state: OpenFileState::Idle,
            open_seq: Seq::default(),
            focus_handle,
            inline_editor,
            title_input,
            code_input,
            step_text_input,
            step_number_input,
            step_doc_input,
            line_label_input,
            lane_inputs: Vec::new(),
            syncing_inputs: false,
            needs_inspector_sync: false,
            current_file: None,
            last_window_title: String::new(),
            _subscriptions: subscriptions,
        };

        editor.sync_inspector_inputs(window, cx);
        editor
    }

    fn flow(&self) -> &Flow {
        self.history.current()
    }

    fn show_minimap(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_some_and(|chrome| chrome.show_minimap)
    }

    fn show_rulers(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_some_and(|chrome| chrome.show_rulers)
    }

    fn show_grid(&self) -> bool {
        self.slots
            .get(&CHROME_SLOT)
            .is_none_or(|chrome| chrome.show_grid)
    }

    fn toolbar_menu(&self) -> ToolbarMenu {
        self.slots
            .get(&CHROME_SLOT)
            .map_or(ToolbarMenu::Closed, |chrome| chrome.toolbar_menu)
    }

    fn shapes_pane(&self) -> PaneVisibility {
        self.slots
            .get(&CHROME_SLOT)
            .map_or(PaneVisibility::Collapsed, |chrome| chrome.shapes_pane)
    }

    fn properties_pane(&self) -> PaneVisibility {
        self.slots
            .get(&CHROME_SLOT)
            .map_or(PaneVisibility::Collapsed, |chrome| chrome.properties_pane)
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
        let flow = self.history.current();
        debug_assert!(
            flow.check_invariants().is_ok(),
            "Flow invariant violated after edit: {:?}",
            flow.check_invariants()
        );
        debug_assert!(
            self.history.check_invariants().is_ok(),
            "History invariant violated after edit: {:?}",
            self.history.check_invariants()
        );
        let inline_cancelled = reconcile_editor_state(
            flow,
            &mut self.selection,
            &mut self.selected_lane,
            &mut self.mode,
            &mut self.hover,
        );
        if inline_cancelled && let Some(win) = window {
            self.focus_handle.focus(win, cx);
        }
    }

    pub(super) fn apply_coalesced_edit(
        &mut self,
        group: impl Into<String>,
        edit: impl FnOnce(&Flow) -> Flow,
        cx: &mut Context<Self>,
    ) {
        let next = edit(self.flow());
        if self
            .history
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
        if self.history.push(next) {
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

    pub(super) fn sync_inspector_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.syncing_inputs = true;

        let flow = self.flow().clone();
        let title = flow.fields.get("title").cloned().unwrap_or_default();
        let code = flow.fields.get("code").cloned().unwrap_or_default();

        self.title_input.update(cx, |s, cx| {
            if s.value().as_ref() != title {
                s.set_value(title, window, cx);
            }
        });
        self.code_input.update(cx, |s, cx| {
            if s.value().as_ref() != code {
                s.set_value(code, window, cx);
            }
        });

        if let Some(step_id) = self.single_selected_step_id()
            && let Some(step) = flow.steps.iter().find(|s| s.id == step_id)
        {
            let text = step.text.clone();
            let num = step.number.clone();
            let doc = step.document.clone().unwrap_or_default();
            self.step_text_input.update(cx, |s, cx| {
                if s.value().as_ref() != text {
                    s.set_value(text, window, cx);
                }
            });
            self.step_number_input.update(cx, |s, cx| {
                if s.value().as_ref() != num {
                    s.set_value(num, window, cx);
                }
            });
            self.step_doc_input.update(cx, |s, cx| {
                if s.value().as_ref() != doc {
                    s.set_value(doc, window, cx);
                }
            });
        }

        if let Some(line_id) = self.single_selected_line_id()
            && let Some(line) = flow.lines.iter().find(|l| l.id == line_id)
        {
            let lbl = line.label.clone().unwrap_or_default();
            self.line_label_input.update(cx, |s, cx| {
                if s.value().as_ref() != lbl {
                    s.set_value(lbl, window, cx);
                }
            });
        }

        // Sync lane inputs to match current lane ids and order.
        let existing_ids: Vec<&str> = self
            .lane_inputs
            .iter()
            .map(|(id, _, _)| id.as_str())
            .collect();
        let target_ids: Vec<&str> = flow.lanes.iter().map(|l| l.id.as_str()).collect();
        if existing_ids == target_ids {
            for (lane, (_, input, _)) in flow.lanes.iter().zip(self.lane_inputs.iter()) {
                let name = lane.name.clone();
                input.update(cx, |s, cx| {
                    if s.value().as_ref() != name {
                        s.set_value(name, window, cx);
                    }
                });
            }
        } else {
            let mut next_inputs = Vec::with_capacity(flow.lanes.len());
            for lane in &flow.lanes {
                let lane_id = lane.id.clone();
                let lane_name = lane.name.clone();
                let input = cx.new(|cx| {
                    let mut st = InputState::new(window, cx).placeholder("Swimlane name");
                    st.set_value(lane_name, window, cx);
                    st
                });
                let sub = cx.subscribe_in(
                    &input,
                    window,
                    move |this, state, event: &InputEvent, _window, cx| {
                        if !this.syncing_inputs && matches!(event, InputEvent::Change) {
                            let val = state.read(cx).value().to_string();
                            this.apply_coalesced_edit(
                                format!("lane:name:{lane_id}"),
                                |f| rename_lane(f, &lane_id, val.clone()),
                                cx,
                            );
                        }
                    },
                );
                next_inputs.push((lane.id.clone(), input, sub));
            }
            self.lane_inputs = next_inputs;
        }

        self.syncing_inputs = false;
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
        let next_title = format!("{doc_label} - Simpul");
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
            .on_action(cx.listener(Self::action_delete))
            .on_action(cx.listener(Self::action_new))
            .on_action(cx.listener(Self::action_open))
            .on_action(cx.listener(Self::action_save_json))
            .on_action(cx.listener(Self::action_export_drawio))
            .on_action(cx.listener(Self::action_export_vsdx))
            .on_action(cx.listener(Self::action_export_pdf))
            .on_action(cx.listener(Self::action_export_png))
            .on_action(cx.listener(Self::action_zoom_in))
            .on_action(cx.listener(Self::action_zoom_out))
            .on_action(cx.listener(Self::action_zoom_fit))
            .on_action(cx.listener(Self::action_toggle_minimap))
            .on_action(cx.listener(Self::action_renumber))
            .on_action(cx.listener(Self::action_edit_selected))
            .on_action(cx.listener(Self::action_cancel))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key == "space" && !this.mode.is_editing() {
                    this.space_pan_held = true;
                    cx.notify();
                }
            }))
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
                    .child(self.render_canvas_viewport(cx))
                    .child(self.render_inspector(cx)),
            )
            .child(self.render_status_bar(cx));

        if let Some(overlay) = self.render_export_menu(cx) {
            root = root.child(overlay);
        }
        root
    }
}
