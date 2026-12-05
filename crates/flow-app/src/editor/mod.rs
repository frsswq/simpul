//! Main GPUI desktop editor view: toolbar, stencil palette, custom `canvas()` viewport,
//! direct manipulation, `AutoConnect`, inline step editing, and inspector panel.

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
    DEFAULT_COALESCE_WINDOW, Flow, History, Point, Rect, Side, StepKind, connect_toward, frame_of,
    new_flow, quick_add, remove_items, rename_lane, renumber, sample_flow, set_document, set_field,
    set_label, step_toward, update_step_number, update_step_text,
};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, ParentElement as _, Pixels, Render,
    Styled as _, Subscription, Window, actions, px, rgb,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui_component::{h_flex, v_flex};

use self::state::{
    EditorMode, HoverState, OpenFileState, PaneVisibility, RibbonTab, StatusMessage,
    reconcile_editor_state,
};
use crate::camera::Camera;

actions!(
    flowchart,
    [
        Undo,
        Redo,
        DeleteSelected,
        NewFlow,
        OpenFlow,
        SaveFlow,
        ExportDrawio,
        ExportVsdx,
        ZoomIn,
        ZoomOut,
        ZoomFit,
        ToggleMinimap,
        RenumberSteps,
        EditSelectedStep,
        CancelAction,
    ]
);

pub struct FlowchartEditor {
    history: History<Flow>,
    doc_gen: u64,
    selection: HashSet<String>,
    quick_kind: StepKind,
    camera: Camera,
    canvas_bounds: Bounds<Pixels>,
    needs_initial_fit: bool,
    show_minimap: bool,
    show_rulers: bool,
    show_grid: bool,
    ribbon_tab: RibbonTab,
    shapes_pane: PaneVisibility,
    properties_pane: PaneVisibility,
    space_pan_held: bool,
    mode: EditorMode,
    hover: HoverState,
    next_hover_token: u64,
    open_state: OpenFileState,
    next_open_request_id: u64,
    focus_handle: FocusHandle,

    // In-place step text editing widget
    inline_editor: Entity<TextareaState>,

    // Inspector inputs
    title_input: Entity<InputState>,
    code_input: Entity<InputState>,
    version_input: Entity<InputState>,
    step_text_input: Entity<TextareaState>,
    step_number_input: Entity<InputState>,
    step_doc_input: Entity<InputState>,
    line_label_input: Entity<InputState>,
    lane_inputs: Vec<(String, Entity<InputState>, Subscription)>,
    syncing_inputs: bool,
    needs_inspector_sync: bool,

    // File tracking & error surfacing
    current_file: Option<PathBuf>,
    status: Option<StatusMessage>,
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
        let version_input = cx.new(|cx| InputState::new(window, cx).placeholder("1.0"));
        let step_text_input = cx.new(|cx| TextareaState::new(window, cx).rows(3));
        let step_number_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. 1 or 9a"));
        let step_doc_input = cx.new(|cx| InputState::new(window, cx).placeholder("None"));
        let line_label_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("For example Yes or No"));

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

        // Metadata inputs
        for (entity, field_key) in [
            (&title_input, "title"),
            (&code_input, "code"),
            (&version_input, "version"),
        ] {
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

        let mut editor = Self {
            history: History::new(initial_flow),
            doc_gen: 0,
            selection: HashSet::new(),
            quick_kind: StepKind::Process,
            camera: Camera::default(),
            canvas_bounds: Bounds::default(),
            needs_initial_fit: true,
            show_minimap: false,
            show_rulers: true,
            show_grid: true,
            ribbon_tab: RibbonTab::Home,
            shapes_pane: PaneVisibility::Expanded,
            properties_pane: PaneVisibility::Collapsed,
            space_pan_held: false,
            mode: EditorMode::Idle,
            hover: HoverState::Hidden,
            next_hover_token: 0,
            open_state: OpenFileState::Idle,
            next_open_request_id: 0,
            focus_handle,
            inline_editor,
            title_input,
            code_input,
            version_input,
            step_text_input,
            step_number_input,
            step_doc_input,
            line_label_input,
            lane_inputs: Vec::new(),
            syncing_inputs: false,
            needs_inspector_sync: false,
            current_file: None,
            status: Some(StatusMessage {
                text: "Loaded sample SOP flowchart. Drag shapes or hover a step for AutoConnect."
                    .to_owned(),
                is_error: false,
            }),
            _subscriptions: subscriptions,
        };

        editor.sync_inspector_inputs(window, cx);
        editor
    }

    pub(super) fn flow(&self) -> &Flow {
        self.history.current()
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
        let inline_cancelled =
            reconcile_editor_state(flow, &mut self.selection, &mut self.mode, &mut self.hover);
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
        self.status = Some(StatusMessage {
            text: text.into(),
            is_error,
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
        let version = flow.fields.get("version").cloned().unwrap_or_default();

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
        self.version_input.update(cx, |s, cx| {
            if s.value().as_ref() != version {
                s.set_value(version, window, cx);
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
                    let mut st = InputState::new(window, cx).placeholder("Lane name");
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

    // --- Actions ---

    pub(super) fn action_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode.is_editing() {
            return;
        }
        if self.history.undo() {
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    pub(super) fn action_redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode.is_editing() {
            return;
        }
        if self.history.redo() {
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
        if self.mode.is_editing() || self.selection.is_empty() {
            return;
        }
        let ids = self.selection.clone();
        self.selection.clear();
        self.apply_edit_and_sync(|flow| remove_items(flow, &ids), window, cx);
    }

    pub(super) fn action_new(&mut self, _: &NewFlow, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = EditorMode::Idle;
        self.hover.clear();
        self.selection.clear();
        self.history.reset(new_flow("sop"));
        self.doc_gen = self.doc_gen.wrapping_add(1);
        self.current_file = None;
        self.needs_initial_fit = true;
        self.focus_handle.focus(window, cx);
        self.sync_inspector_inputs(window, cx);
        self.set_status("Started a new SOP flowchart.", false, cx);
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
        self.show_minimap = !self.show_minimap;
        cx.notify();
    }

    pub(super) fn action_renumber(
        &mut self,
        _: &RenumberSteps,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_edit_and_sync(renumber, window, cx);
        self.set_status("Numbered process steps in flow order.", false, cx);
    }

    pub(super) fn action_edit_selected(
        &mut self,
        _: &EditSelectedStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.mode.is_idle() {
            return;
        }
        if let Some(step_id) = self.single_selected_step_id() {
            self.begin_inline_edit(&step_id, window, cx);
        }
    }

    fn action_cancel(&mut self, _: &CancelAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode.is_editing() {
            self.commit_inline_edit(None, window, cx);
            return;
        }
        if !self.mode.is_idle() {
            self.mode = EditorMode::Idle;
            cx.notify();
            return;
        }
        if !self.selection.is_empty() {
            self.selection.clear();
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    pub(super) fn fit_view(&mut self) {
        let frame = frame_of(self.flow());
        let ruler_pad = if self.show_rulers { 20.0 } else { 0.0 };
        let vw = (f64::from(self.canvas_bounds.size.width) - ruler_pad).max(120.0);
        let vh = (f64::from(self.canvas_bounds.size.height) - ruler_pad).max(120.0);
        self.camera.fit_rect(
            vw,
            vh,
            Rect::new(-24.0, -24.0, frame.width + 48.0, frame.height + 48.0),
            36.0,
        );
        self.camera.offset.x += ruler_pad;
        self.camera.offset.y += ruler_pad;
    }

    // --- Inline step text editing (Rules E1, E2, D9) ---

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
        self.mode = EditorMode::InlineEditing {
            step_id: step_id.to_owned(),
        };
        self.hover.clear();
        self.inline_editor.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn commit_inline_edit(
        &mut self,
        new_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(step_id) = self.mode.take_inline_editing() else {
            return;
        };
        if let Some(raw) = new_text {
            let trimmed = raw.trim().to_owned();
            if !trimmed.is_empty() {
                self.apply_edit_and_sync(
                    |flow| update_step_text(flow, &step_id, trimmed.clone()),
                    window,
                    cx,
                );
            }
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    // --- AutoConnect trigger (Rules D1 - D9) ---

    pub(super) fn trigger_autoconnect(
        &mut self,
        from_id: &str,
        side: Side,
        explicit_kind: Option<StepKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hover.clear();
        if explicit_kind.is_none() && step_toward(self.flow(), from_id, side).is_some() {
            let (next, added_line) = connect_toward(self.flow(), from_id, side);
            if added_line.is_some() && self.history.push(next) {
                self.reconcile_after_flow_change(Some(window), cx);
                self.sync_inspector_inputs(window, cx);
                cx.notify();
            }
            return;
        }
        let kind = explicit_kind.unwrap_or(self.quick_kind);
        let (next, maybe_id) = quick_add(self.flow(), from_id, side, kind);
        let Some(new_id) = maybe_id else {
            return;
        };
        if self.history.push(next) {
            self.selection = HashSet::from([new_id.clone()]);
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            self.begin_inline_edit(&new_id, window, cx);
            cx.notify();
        }
    }
}

impl Render for FlowchartEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_inspector_sync {
            self.needs_inspector_sync = false;
            self.sync_inspector_inputs(window, cx);
        }
        v_flex()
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
            .child(self.render_ribbon(cx))
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .min_h(px(0.0))
                    .child(self.render_palette(cx))
                    .child(self.render_canvas_viewport(cx))
                    .child(self.render_inspector(cx)),
            )
            .child(self.render_status_bar(cx))
    }
}
