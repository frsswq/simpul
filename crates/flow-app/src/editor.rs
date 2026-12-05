//! Main GPUI desktop editor view: toolbar, stencil palette, custom `canvas()` viewport,
//! direct manipulation, `AutoConnect`, inline step editing, and inspector panel.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use flow_core::style::SNAP_GRID;
use flow_core::{
    DEFAULT_COALESCE_WINDOW, End, Flow, History, Point, Rect, Side, StepKind, add_lane, add_line,
    add_step, connect_toward, end_point, frame_of, move_lane, move_step, nearest_side, new_flow,
    orthogonal_path, parse_flow_json, quick_add, reconnect_line, remove_items, remove_lane,
    rename_lane, renumber, resize_step, route_all_lines, sample_flow, set_bends, set_document,
    set_field, set_label, step_by_id, step_toward, template_for, unpin, update_step_kind,
    update_step_number, update_step_text, write_drawio, write_flow_json, write_vsdx,
};
use gpui::{
    App, AppContext as _, Bounds, Context, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, PathPromptOptions, Pixels,
    Point as GpuiPoint, Render, ScrollDelta, ScrollEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, actions, canvas, div,
    px, rgb, rgba, svg,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{Disableable as _, Sizable as _, h_flex, v_flex};

use crate::camera::Camera;
use crate::canvas_geom::{
    ResizeHandle, apply_segment_drag, autoconnect_geometry, autoconnect_menu_items,
    hit_connection_point, hit_line, hit_line_endpoint, hit_resize_handle, hit_segment_grip,
    hit_step,
};
use crate::paint::{
    CanvasPaintState, ConnectionPreview, minimap_bounds, minimap_transform, paint_canvas,
};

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

/// Grace period (Rule D2) before hiding `AutoConnect` arrows after the pointer leaves.
const AUTOCONNECT_GRACE_MS: u64 = 500;

#[derive(Debug, Clone)]
enum Interaction {
    Idle,
    Panning {
        last_screen: Point,
    },
    DraggingSteps {
        start_world: Point,
        initial_positions: HashMap<String, Point>,
        live_positions: HashMap<String, Point>,
        moved: bool,
    },
    ResizingStep {
        step_id: String,
        handle: ResizeHandle,
        start_rect: Rect,
        live_rect: Rect,
    },
    ConnectingLine {
        from: End,
        cursor_world: Point,
    },
    ReconnectingLine {
        line_id: String,
        moving_from: bool,
        fixed_end: End,
        cursor_world: Point,
    },
    DraggingBend {
        line_id: String,
        segment: usize,
        vertical: bool,
        base_path: Vec<Point>,
        live_path: Vec<Point>,
    },
    MarqueeSelect {
        start_world: Point,
        current_world: Point,
        additive: bool,
    },
    DraggingPaletteShape {
        kind: StepKind,
        start_screen: Point,
        cursor_world: Option<Point>,
        dragged: bool,
    },
    DraggingMinimap,
}

#[derive(Debug, Clone)]
struct StatusMessage {
    text: String,
    is_error: bool,
}

pub struct FlowchartEditor {
    history: History<Flow>,
    selection: HashSet<String>,
    quick_kind: StepKind,
    camera: Camera,
    canvas_bounds: Bounds<Pixels>,
    needs_initial_fit: bool,
    show_minimap: bool,
    space_pan_held: bool,
    interaction: Interaction,
    focus_handle: FocusHandle,

    // AutoConnect hover & grace timer
    hovered_step: Option<String>,
    hovered_arrow: Option<(String, Side)>,
    hide_deadline: Option<Instant>,
    hide_timer: Option<Task<()>>,

    // In-place step text editing
    editing_step: Option<String>,
    inline_editor: Entity<TextareaState>,
    cancelling_inline: bool,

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

        // Inline step editor events (Rule E2: Enter saves, Shift+Enter newline, Blur saves)
        subscriptions.push(cx.subscribe_in(
            &inline_editor,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => {
                    let value = state.read(cx).value().to_string();
                    this.commit_inline_edit(Some(value), window, cx);
                }
                InputEvent::Blur if !this.cancelling_inline && this.editing_step.is_some() => {
                    let value = state.read(cx).value().to_string();
                    this.commit_inline_edit(Some(value), window, cx);
                }
                _ => {}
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
            selection: HashSet::new(),
            quick_kind: StepKind::Process,
            camera: Camera::default(),
            canvas_bounds: Bounds::default(),
            needs_initial_fit: true,
            show_minimap: false,
            space_pan_held: false,
            interaction: Interaction::Idle,
            focus_handle,
            hovered_step: None,
            hovered_arrow: None,
            hide_deadline: None,
            hide_timer: None,
            editing_step: None,
            inline_editor,
            cancelling_inline: false,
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

    fn flow(&self) -> &Flow {
        self.history.current()
    }

    /// Return a live view of the flow incorporating active drag/resize previews.
    fn live_flow(&self) -> Flow {
        match &self.interaction {
            Interaction::DraggingSteps { live_positions, .. } if !live_positions.is_empty() => {
                let mut flow = self.flow().clone();
                for step in &mut flow.steps {
                    if let Some(&pos) = live_positions.get(&step.id) {
                        step.x = pos.x;
                        step.y = pos.y;
                    }
                }
                flow
            }
            Interaction::ResizingStep {
                step_id, live_rect, ..
            } => {
                let mut flow = self.flow().clone();
                for step in &mut flow.steps {
                    if step.id == *step_id {
                        step.x = live_rect.x;
                        step.y = live_rect.y;
                        step.width = live_rect.width;
                        step.height = live_rect.height;
                    }
                }
                flow
            }
            _ => self.flow().clone(),
        }
    }

    fn apply_coalesced_edit(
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
            cx.notify();
        }
    }

    fn apply_edit_and_sync(
        &mut self,
        edit: impl FnOnce(&Flow) -> Flow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = edit(self.flow());
        if self.history.push(next) {
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    fn set_status(&mut self, text: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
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

    fn single_selected_step_id(&self) -> Option<String> {
        let id = self.single_selected_id()?;
        self.flow()
            .steps
            .iter()
            .any(|s| s.id == id)
            .then(|| id.to_owned())
    }

    fn single_selected_line_id(&self) -> Option<String> {
        let id = self.single_selected_id()?;
        self.flow()
            .lines
            .iter()
            .any(|l| l.id == id)
            .then(|| id.to_owned())
    }

    fn sync_inspector_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

        // Sync lane inputs to match current lane ids and order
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

    fn action_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_step.is_some() {
            return;
        }
        if self.history.undo() {
            self.prune_selection();
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    fn action_redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_step.is_some() {
            return;
        }
        if self.history.redo() {
            self.prune_selection();
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    fn action_delete(&mut self, _: &DeleteSelected, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_step.is_some() || self.selection.is_empty() {
            return;
        }
        let ids = self.selection.clone();
        self.selection.clear();
        self.apply_edit_and_sync(|flow| remove_items(flow, &ids), window, cx);
    }

    fn action_new(&mut self, _: &NewFlow, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_step = None;
        self.selection.clear();
        self.hovered_step = None;
        self.hovered_arrow = None;
        self.history.reset(new_flow("sop"));
        self.current_file = None;
        self.needs_initial_fit = true;
        self.sync_inspector_inputs(window, cx);
        self.set_status("Started a new SOP flowchart.", false, cx);
    }

    #[allow(clippy::unused_self)]
    fn action_open(&mut self, _: &OpenFlow, _window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from("Open Flowchart JSON (.json)")),
        });
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(paths)) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    match std::fs::read_to_string(&path) {
                        Ok(content) => match parse_flow_json(&content) {
                            Ok(flow) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.editing_step = None;
                                    this.selection.clear();
                                    this.history.reset(flow);
                                    this.current_file = Some(path.clone());
                                    this.needs_initial_fit = true;
                                    this.needs_inspector_sync = true;
                                    this.set_status(
                                        format!("Opened {}", path.display()),
                                        false,
                                        cx,
                                    );
                                });
                            }
                            Err(err) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Could not parse flowchart JSON: {err}"),
                                        true,
                                        cx,
                                    );
                                });
                            }
                        },
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(
                                    format!("Failed to read {}: {err}", path.display()),
                                    true,
                                    cx,
                                );
                            });
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_status(format!("File open dialog unavailable: {err}"), true, cx);
                    });
                }
            }
        })
        .detach();
    }

    fn action_save_json(&mut self, _: &SaveFlow, _window: &mut Window, cx: &mut Context<Self>) {
        let flow = self.flow().clone();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.json", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("json");
                    }
                    match write_flow_json(&flow).and_then(|json| {
                        std::fs::write(&path, json)
                            .map_err(|e| flow_core::FlowError::Validation(e.to_string()))
                    }) {
                        Ok(()) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.current_file = Some(path.clone());
                                this.set_status(format!("Saved {}", path.display()), false, cx);
                            });
                        }
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(format!("Failed to save JSON: {err}"), true, cx);
                            });
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_status(format!("Save dialog unavailable: {err}"), true, cx);
                    });
                }
            }
        })
        .detach();
    }

    fn action_export_drawio(
        &mut self,
        _: &ExportDrawio,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flow = self.flow().clone();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.drawio", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("drawio");
                    }
                    let xml = write_drawio(&flow);
                    match std::fs::write(&path, xml) {
                        Ok(()) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(
                                    format!("Exported draw.io file to {}", path.display()),
                                    false,
                                    cx,
                                );
                            });
                        }
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(
                                    format!("Failed to write draw.io file: {err}"),
                                    true,
                                    cx,
                                );
                            });
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_status(format!("Export dialog unavailable: {err}"), true, cx);
                    });
                }
            }
        })
        .detach();
    }

    fn action_export_vsdx(&mut self, _: &ExportVsdx, _window: &mut Window, cx: &mut Context<Self>) {
        let flow = self.flow().clone();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.vsdx", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("vsdx");
                    }
                    match write_vsdx(&flow) {
                        Ok(bytes) => match std::fs::write(&path, bytes) {
                            Ok(()) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Exported Visio file to {}", path.display()),
                                        false,
                                        cx,
                                    );
                                });
                            }
                            Err(err) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Failed to write Visio file: {err}"),
                                        true,
                                        cx,
                                    );
                                });
                            }
                        },
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(
                                    format!("Failed to build Visio archive: {err}"),
                                    true,
                                    cx,
                                );
                            });
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_status(format!("Export dialog unavailable: {err}"), true, cx);
                    });
                }
            }
        })
        .detach();
    }

    fn action_zoom_in(&mut self, _: &ZoomIn, _window: &mut Window, cx: &mut Context<Self>) {
        let center = Point::new(
            f64::from(self.canvas_bounds.size.width) / 2.0,
            f64::from(self.canvas_bounds.size.height) / 2.0,
        );
        self.camera.zoom_at(center, 1.2);
        cx.notify();
    }

    fn action_zoom_out(&mut self, _: &ZoomOut, _window: &mut Window, cx: &mut Context<Self>) {
        let center = Point::new(
            f64::from(self.canvas_bounds.size.width) / 2.0,
            f64::from(self.canvas_bounds.size.height) / 2.0,
        );
        self.camera.zoom_at(center, 1.0 / 1.2);
        cx.notify();
    }

    fn action_zoom_fit(&mut self, _: &ZoomFit, _window: &mut Window, cx: &mut Context<Self>) {
        self.fit_view();
        cx.notify();
    }

    fn action_toggle_minimap(
        &mut self,
        _: &ToggleMinimap,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_minimap = !self.show_minimap;
        cx.notify();
    }

    fn action_renumber(&mut self, _: &RenumberSteps, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_edit_and_sync(renumber, window, cx);
        self.set_status("Numbered process steps in flow order.", false, cx);
    }

    fn action_edit_selected(
        &mut self,
        _: &EditSelectedStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_step.is_some() {
            return;
        }
        if let Some(step_id) = self.single_selected_step_id() {
            self.begin_inline_edit(&step_id, window, cx);
        }
    }

    fn action_cancel(&mut self, _: &CancelAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_step.is_some() {
            self.commit_inline_edit(None, window, cx);
            return;
        }
        if !matches!(self.interaction, Interaction::Idle) {
            self.interaction = Interaction::Idle;
            cx.notify();
            return;
        }
        if !self.selection.is_empty() {
            self.selection.clear();
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    fn fit_view(&mut self) {
        let frame = frame_of(self.flow());
        self.camera.fit_rect(
            f64::from(self.canvas_bounds.size.width),
            f64::from(self.canvas_bounds.size.height),
            Rect::new(0.0, 0.0, frame.width, frame.height),
            36.0,
        );
    }

    fn default_dialog_dir(&self) -> PathBuf {
        self.current_file
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn suggested_file_stem(&self) -> String {
        let template = template_for(&self.flow().template);
        let raw = self
            .flow()
            .fields
            .get(template.code_field)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.flow()
                    .fields
                    .get(template.title_field)
                    .filter(|s| !s.trim().is_empty())
            })
            .map_or("flowchart", String::as_str);
        let clean: String = raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        if clean.is_empty() {
            "flowchart".to_owned()
        } else {
            clean
        }
    }

    fn prune_selection(&mut self) {
        let flow = self.history.current();
        let valid_steps: HashSet<&str> = flow.steps.iter().map(|s| s.id.as_str()).collect();
        let valid_lines: HashSet<&str> = flow.lines.iter().map(|l| l.id.as_str()).collect();
        self.selection
            .retain(|id| valid_steps.contains(id.as_str()) || valid_lines.contains(id.as_str()));
    }

    // --- Inline step text editing (Rules E1, E2, D9) ---

    fn begin_inline_edit(&mut self, step_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.flow().steps.iter().find(|s| s.id == step_id) else {
            return;
        };
        let text = step.text.clone();
        self.editing_step = Some(step_id.to_owned());
        self.cancelling_inline = false;
        self.hovered_arrow = None;
        self.inline_editor.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.notify();
    }

    fn commit_inline_edit(
        &mut self,
        new_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(step_id) = self.editing_step.take() else {
            return;
        };
        if new_text.is_none() {
            self.cancelling_inline = true;
        }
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
        self.cancelling_inline = false;
        cx.notify();
    }

    // --- AutoConnect helpers (Rules D1 - D9) ---

    fn trigger_autoconnect(
        &mut self,
        from_id: &str,
        side: Side,
        explicit_kind: Option<StepKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hovered_arrow = None;
        if explicit_kind.is_none() && step_toward(self.flow(), from_id, side).is_some() {
            let (next, added_line) = connect_toward(self.flow(), from_id, side);
            if added_line.is_some() && self.history.push(next) {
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
            self.sync_inspector_inputs(window, cx);
            self.begin_inline_edit(&new_id, window, cx);
            cx.notify();
        }
    }

    fn schedule_autoconnect_hide(&mut self, cx: &mut Context<Self>) {
        let deadline = Instant::now() + Duration::from_millis(AUTOCONNECT_GRACE_MS);
        self.hide_deadline = Some(deadline);
        self.hide_timer = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(AUTOCONNECT_GRACE_MS + 20))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(due) = this.hide_deadline
                    && Instant::now() >= due
                {
                    this.hovered_step = None;
                    this.hovered_arrow = None;
                    this.hide_deadline = None;
                    cx.notify();
                }
            });
        }));
    }

    fn update_autoconnect_hover(&mut self, world_pt: Point, cx: &mut Context<Self>) {
        if self.editing_step.is_some() {
            return;
        }
        let flow = self.flow();

        // If hovering an arrow or its mini menu of the currently hovered step, keep alive!
        if let Some(ref hovered_id) = self.hovered_step.clone()
            && let Some(step) = flow.steps.iter().find(|s| s.id == *hovered_id)
        {
            for side in Side::ALL {
                let geom = autoconnect_geometry(step, side, self.camera.zoom);
                let in_menu = self.hovered_arrow == Some((hovered_id.clone(), side))
                    && geom.menu_rect.contains(world_pt);
                if geom.bridge_rect.contains(world_pt) || in_menu {
                    self.hide_deadline = None;
                    if self.hovered_arrow != Some((hovered_id.clone(), side)) {
                        self.hovered_arrow = Some((hovered_id.clone(), side));
                        cx.notify();
                    }
                    return;
                }
            }
        }

        // Otherwise check if pointer is over a step
        if let Some(step) = hit_step(flow, world_pt) {
            let id = step.id.clone();
            self.hide_deadline = None;
            let changed =
                self.hovered_step.as_deref() != Some(id.as_str()) || self.hovered_arrow.is_some();
            self.hovered_step = Some(id);
            self.hovered_arrow = None;
            if changed {
                cx.notify();
            }
            return;
        }

        // Pointer left step and arrows: start grace delay (Rule D2)
        if self.hovered_step.is_some() && self.hide_deadline.is_none() {
            self.schedule_autoconnect_hide(cx);
        }
    }

    // --- Coordinate conversion ---

    fn screen_to_local(&self, screen: GpuiPoint<Pixels>) -> Point {
        Point::new(
            f64::from(screen.x - self.canvas_bounds.origin.x),
            f64::from(screen.y - self.canvas_bounds.origin.y),
        )
    }

    fn screen_to_world(&self, screen: GpuiPoint<Pixels>) -> Point {
        self.camera.local_to_world(self.screen_to_local(screen))
    }

    fn pan_to_minimap_screen(&mut self, screen: GpuiPoint<Pixels>) {
        let frame = frame_of(self.flow());
        let tf = minimap_transform(self.canvas_bounds, &frame);
        let world_center = tf.screen_to_world(screen);
        let vw = f64::from(self.canvas_bounds.size.width);
        let vh = f64::from(self.canvas_bounds.size.height);
        self.camera.offset = Point::new(
            vw / 2.0 - world_center.x * self.camera.zoom,
            vh / 2.0 - world_center.y * self.camera.zoom,
        );
    }

    // --- Canvas mouse & wheel handlers ---

    fn on_canvas_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);

        // If currently editing inline text and user clicked outside, save first (Rule E2)
        if self.editing_step.is_some() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }

        // Middle mouse or Space+left drag pans the viewport
        if event.button == MouseButton::Middle
            || (event.button == MouseButton::Left && self.space_pan_held)
        {
            self.interaction = Interaction::Panning {
                last_screen: Point::new(f64::from(event.position.x), f64::from(event.position.y)),
            };
            cx.notify();
            return;
        }

        if event.button != MouseButton::Left {
            return;
        }

        // Check minimap click/drag first
        if self.show_minimap && minimap_bounds(self.canvas_bounds).contains(&event.position) {
            self.pan_to_minimap_screen(event.position);
            self.interaction = Interaction::DraggingMinimap;
            cx.notify();
            return;
        }

        let world_pt = self.screen_to_world(event.position);
        let flow = self.flow().clone();

        // 1. Check AutoConnect mini menu and arrow clicks
        if let Some(ref hovered_id) = self.hovered_step.clone()
            && let Some(step) = flow.steps.iter().find(|s| s.id == *hovered_id)
        {
            for side in Side::ALL {
                let geom = autoconnect_geometry(step, side, self.camera.zoom);
                if self.hovered_arrow == Some((hovered_id.clone(), side)) {
                    for (kind, item_rect) in autoconnect_menu_items(geom, self.camera.zoom) {
                        if item_rect.contains(world_pt) {
                            self.trigger_autoconnect(hovered_id, side, Some(kind), window, cx);
                            return;
                        }
                    }
                }
                if geom.arrow_rect.contains(world_pt) {
                    self.trigger_autoconnect(hovered_id, side, None, window, cx);
                    return;
                }
            }
        }

        // 2. Check selected step resize handles (Rule B6)
        if let Some(step_id) = self.single_selected_step_id()
            && let Some(step) = flow.steps.iter().find(|s| s.id == step_id)
            && let Some(handle) = hit_resize_handle(step, world_pt, self.camera.zoom)
        {
            self.interaction = Interaction::ResizingStep {
                step_id,
                handle,
                start_rect: step.rect(),
                live_rect: step.rect(),
            };
            cx.notify();
            return;
        }

        // 3. Check selected line middle-segment grips & endpoint reconnect handles (Rules C1, C6)
        let routed_paths = route_all_lines(&flow);
        if let Some(line_id) = self.single_selected_line_id()
            && let Some((line_idx, line)) =
                flow.lines.iter().enumerate().find(|(_, l)| l.id == line_id)
        {
            let path = routed_paths[line_idx].clone();
            if let Some(grip) = hit_segment_grip(&path, world_pt, self.camera.zoom) {
                self.interaction = Interaction::DraggingBend {
                    line_id,
                    segment: grip.segment,
                    vertical: grip.vertical,
                    base_path: path.clone(),
                    live_path: path,
                };
                cx.notify();
                return;
            }
            if let Some(moving_from) = hit_line_endpoint(&path, world_pt, self.camera.zoom) {
                let fixed_end = if moving_from {
                    line.to.clone()
                } else {
                    line.from.clone()
                };
                self.interaction = Interaction::ReconnectingLine {
                    line_id,
                    moving_from,
                    fixed_end,
                    cursor_world: world_pt,
                };
                cx.notify();
                return;
            }
        }

        // 4. Check step connection points to start dragging a new line (Rule C1)
        for step in flow.steps.iter().rev() {
            let show_ports = self.selection.contains(&step.id)
                || self.hovered_step.as_deref() == Some(step.id.as_str());
            if show_ports && let Some(side) = hit_connection_point(step, world_pt, self.camera.zoom)
            {
                self.interaction = Interaction::ConnectingLine {
                    from: End {
                        step: step.id.clone(),
                        side,
                        at: 0.5,
                    },
                    cursor_world: world_pt,
                };
                cx.notify();
                return;
            }
        }

        // 5. Check step hit (select, double-click to edit, or drag single/multi steps)
        if let Some(step) = hit_step(&flow, world_pt) {
            let id = step.id.clone();
            if event.click_count >= 2 {
                self.selection = HashSet::from([id.clone()]);
                self.sync_inspector_inputs(window, cx);
                self.begin_inline_edit(&id, window, cx);
                return;
            }
            if event.modifiers.shift {
                if self.selection.contains(&id) {
                    self.selection.remove(&id);
                } else {
                    self.selection.insert(id.clone());
                }
            } else if !self.selection.contains(&id) {
                self.selection = HashSet::from([id.clone()]);
            }
            self.sync_inspector_inputs(window, cx);

            let mut initial_positions = HashMap::new();
            for s in &flow.steps {
                if self.selection.contains(&s.id) {
                    initial_positions.insert(s.id.clone(), Point::new(s.x, s.y));
                }
            }
            self.interaction = Interaction::DraggingSteps {
                start_world: world_pt,
                live_positions: initial_positions.clone(),
                initial_positions,
                moved: false,
            };
            cx.notify();
            return;
        }

        // 6. Check line hit
        if let Some(line_id) = hit_line(&flow, world_pt, self.camera.zoom) {
            if event.modifiers.shift {
                if self.selection.contains(&line_id) {
                    self.selection.remove(&line_id);
                } else {
                    self.selection.insert(line_id);
                }
            } else {
                self.selection = HashSet::from([line_id]);
            }
            self.sync_inspector_inputs(window, cx);
            cx.notify();
            return;
        }

        // 7. Empty canvas: start marquee box selection
        if !event.modifiers.shift {
            self.selection.clear();
            self.sync_inspector_inputs(window, cx);
        }
        self.interaction = Interaction::MarqueeSelect {
            start_world: world_pt,
            current_world: world_pt,
            additive: event.modifiers.shift,
        };
        cx.notify();
    }

    fn on_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_canvas = self.canvas_bounds.contains(&event.position);
        let world_pt = self.screen_to_world(event.position);

        match &mut self.interaction {
            Interaction::Idle => {
                if in_canvas {
                    self.update_autoconnect_hover(world_pt, cx);
                }
            }
            Interaction::Panning { last_screen } => {
                let curr = Point::new(f64::from(event.position.x), f64::from(event.position.y));
                self.camera
                    .pan(curr.x - last_screen.x, curr.y - last_screen.y);
                *last_screen = curr;
                cx.notify();
            }
            Interaction::DraggingSteps {
                start_world,
                initial_positions,
                live_positions,
                moved,
            } => {
                let dx = world_pt.x - start_world.x;
                let dy = world_pt.y - start_world.y;
                if dx.hypot(dy) > 2.0 {
                    *moved = true;
                }
                for (id, &orig) in initial_positions.iter() {
                    let nx = ((orig.x + dx) / SNAP_GRID).round() * SNAP_GRID;
                    let ny = ((orig.y + dy) / SNAP_GRID).round() * SNAP_GRID;
                    live_positions.insert(id.clone(), Point::new(nx, ny));
                }
                cx.notify();
            }
            Interaction::ResizingStep {
                handle,
                start_rect,
                live_rect,
                ..
            } => {
                *live_rect = handle.apply(*start_rect, world_pt);
                cx.notify();
            }
            Interaction::ConnectingLine { cursor_world, .. }
            | Interaction::ReconnectingLine { cursor_world, .. } => {
                *cursor_world = world_pt;
                cx.notify();
            }
            Interaction::DraggingBend {
                segment,
                vertical,
                base_path,
                live_path,
                ..
            } => {
                *live_path = apply_segment_drag(base_path, *segment, *vertical, world_pt);
                cx.notify();
            }
            Interaction::MarqueeSelect { current_world, .. } => {
                *current_world = world_pt;
                cx.notify();
            }
            Interaction::DraggingPaletteShape {
                start_screen,
                cursor_world,
                dragged,
                ..
            } => {
                let curr = Point::new(f64::from(event.position.x), f64::from(event.position.y));
                if curr.distance(*start_screen) > 4.0 {
                    *dragged = true;
                }
                *cursor_world = in_canvas.then_some(world_pt);
                if in_canvas {
                    self.update_autoconnect_hover(world_pt, cx);
                }
                cx.notify();
            }
            Interaction::DraggingMinimap => {
                self.pan_to_minimap_screen(event.position);
                cx.notify();
            }
        }
    }

    fn on_global_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let world_pt = self.screen_to_world(event.position);
        let in_canvas = self.canvas_bounds.contains(&event.position);
        let prev = std::mem::replace(&mut self.interaction, Interaction::Idle);

        match prev {
            Interaction::Idle | Interaction::Panning { .. } | Interaction::DraggingMinimap => {}
            Interaction::DraggingSteps {
                live_positions,
                moved,
                ..
            } => {
                if moved && !live_positions.is_empty() {
                    self.apply_edit_and_sync(
                        |flow| {
                            let mut next = flow.clone();
                            for (id, pos) in &live_positions {
                                next = move_step(&next, id, *pos);
                            }
                            next
                        },
                        window,
                        cx,
                    );
                }
            }
            Interaction::ResizingStep {
                step_id, live_rect, ..
            } => {
                self.apply_edit_and_sync(|flow| resize_step(flow, &step_id, live_rect), window, cx);
            }
            Interaction::ConnectingLine { from, .. } => {
                if let Some(target_end) = self.resolve_drop_end(world_pt, &from.step) {
                    let (next, added_id) = add_line(self.flow(), from, target_end);
                    if let Some(line_id) = added_id
                        && self.history.push(next)
                    {
                        self.selection = HashSet::from([line_id]);
                        self.sync_inspector_inputs(window, cx);
                    }
                }
            }
            Interaction::ReconnectingLine {
                line_id,
                moving_from,
                fixed_end,
                ..
            } => {
                if let Some(target_end) = self.resolve_drop_end(world_pt, &fixed_end.step) {
                    let (new_from, new_to) = if moving_from {
                        (target_end, fixed_end)
                    } else {
                        (fixed_end, target_end)
                    };
                    self.apply_edit_and_sync(
                        |flow| reconnect_line(flow, &line_id, new_from.clone(), new_to.clone()),
                        window,
                        cx,
                    );
                }
            }
            Interaction::DraggingBend {
                line_id, live_path, ..
            } => {
                if live_path.len() >= 2 {
                    let via = &live_path[1..live_path.len() - 1];
                    self.apply_edit_and_sync(|flow| set_bends(flow, &line_id, via), window, cx);
                }
            }
            Interaction::MarqueeSelect {
                start_world,
                current_world,
                additive,
            } => {
                let min_x = start_world.x.min(current_world.x);
                let min_y = start_world.y.min(current_world.y);
                let rect = Rect::new(
                    min_x,
                    min_y,
                    (start_world.x - current_world.x).abs(),
                    (start_world.y - current_world.y).abs(),
                );
                if rect.width > 4.0 || rect.height > 4.0 {
                    if !additive {
                        self.selection.clear();
                    }
                    for step in &self.history.current().steps {
                        if step.rect().intersects(rect) {
                            self.selection.insert(step.id.clone());
                        }
                    }
                    self.sync_inspector_inputs(window, cx);
                }
            }
            Interaction::DraggingPaletteShape { kind, dragged, .. } => {
                if !dragged {
                    self.quick_kind = kind;
                } else if in_canvas {
                    // Rule D7: if dropped on an AutoConnect arrow, quick-add joined to that step!
                    let flow = self.flow().clone();
                    if let Some(ref hovered_id) = self.hovered_step.clone()
                        && let Some(step) = flow.steps.iter().find(|s| s.id == *hovered_id)
                    {
                        for side in Side::ALL {
                            let geom = autoconnect_geometry(step, side, self.camera.zoom);
                            if geom.bridge_rect.contains(world_pt) {
                                self.trigger_autoconnect(hovered_id, side, Some(kind), window, cx);
                                cx.notify();
                                return;
                            }
                        }
                    }
                    // Otherwise drop directly onto canvas at pointer location
                    let snapped = Point::new(
                        (world_pt.x / SNAP_GRID).round() * SNAP_GRID,
                        (world_pt.y / SNAP_GRID).round() * SNAP_GRID,
                    );
                    let (next, new_id) = add_step(self.flow(), kind, snapped);
                    if self.history.push(next) {
                        self.selection = HashSet::from([new_id.clone()]);
                        self.sync_inspector_inputs(window, cx);
                        self.begin_inline_edit(&new_id, window, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    fn resolve_drop_end(&self, world_pt: Point, excluded_step: &str) -> Option<End> {
        let flow = self.flow();
        for step in flow.steps.iter().rev() {
            if step.id == excluded_step {
                continue;
            }
            if let Some(side) = hit_connection_point(step, world_pt, self.camera.zoom) {
                return Some(End {
                    step: step.id.clone(),
                    side,
                    at: 0.5,
                });
            }
        }
        if let Some(step) = hit_step(flow, world_pt)
            && step.id != excluded_step
        {
            let side = nearest_side(step, world_pt);
            return Some(End {
                step: step.id.clone(),
                side,
                at: 0.5,
            });
        }
        None
    }

    fn on_canvas_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let local = self.screen_to_local(event.position);
        let delta_px = match event.delta {
            ScrollDelta::Lines(lines) => lines.y * 36.0,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y),
        };
        if delta_px.abs() < 0.01 {
            return;
        }
        let factor = if delta_px > 0.0 { 1.12 } else { 1.0 / 1.12 };
        self.camera.zoom_at(local, factor);
        cx.notify();
    }

    fn build_connection_preview(&self, live: &Flow) -> Option<ConnectionPreview> {
        let steps_map = step_by_id(live);
        match &self.interaction {
            Interaction::ConnectingLine { from, cursor_world } => {
                let from_step = steps_map.get(from.step.as_str())?;
                let start = end_point(from_step, from);
                let target_end = self.resolve_drop_end(*cursor_world, &from.step);
                let (end_pt, to_side, target_step) = if let Some(te) = target_end {
                    let ts = steps_map.get(te.step.as_str())?;
                    (end_point(ts, &te), te.side, Some(te.step))
                } else {
                    (*cursor_world, from.side.opposite(), None)
                };
                Some(ConnectionPreview {
                    path: orthogonal_path(start, from.side, end_pt, to_side, None),
                    target_step,
                })
            }
            Interaction::ReconnectingLine {
                moving_from,
                fixed_end,
                cursor_world,
                ..
            } => {
                let fixed_step = steps_map.get(fixed_end.step.as_str())?;
                let fixed_pt = end_point(fixed_step, fixed_end);
                let target_end = self.resolve_drop_end(*cursor_world, &fixed_end.step);
                let (drag_pt, drag_side, target_step) = if let Some(te) = target_end {
                    let ts = steps_map.get(te.step.as_str())?;
                    (end_point(ts, &te), te.side, Some(te.step))
                } else {
                    (*cursor_world, fixed_end.side.opposite(), None)
                };
                let path = if *moving_from {
                    orthogonal_path(drag_pt, drag_side, fixed_pt, fixed_end.side, None)
                } else {
                    orthogonal_path(fixed_pt, fixed_end.side, drag_pt, drag_side, None)
                };
                Some(ConnectionPreview { path, target_step })
            }
            _ => None,
        }
    }

    // --- UI Builders ---

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let can_undo = self.history.can_undo();
        let can_redo = self.history.can_redo();
        let zoom_pct = format!("{}%", (self.camera.zoom * 100.0).round() as i32);

        h_flex()
            .w_full()
            .h(px(44.0))
            .px(px(12.0))
            .gap(px(6.0))
            .items_center()
            .bg(rgb(0xFFFFFF))
            .border_b_1()
            .border_color(rgb(0xE2E8F0))
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(0x0F172A))
                    .pr(px(8.0))
                    .child("Flowchart Editor"),
            )
            .child(toolbar_divider())
            .child(
                Button::new("btn-new")
                    .ghost()
                    .small()
                    .label("New")
                    .tooltip("New SOP flowchart (Ctrl+N)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_new(&NewFlow, window, cx);
                    })),
            )
            .child(
                Button::new("btn-open")
                    .ghost()
                    .small()
                    .label("Open .json")
                    .tooltip("Open flowchart JSON (Ctrl+O)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_open(&OpenFlow, window, cx);
                    })),
            )
            .child(
                Button::new("btn-save")
                    .ghost()
                    .small()
                    .label("Save .json")
                    .tooltip("Save flowchart JSON (Ctrl+S)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_save_json(&SaveFlow, window, cx);
                    })),
            )
            .child(
                Button::new("btn-drawio")
                    .outline()
                    .small()
                    .label("Export .drawio")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_export_drawio(&ExportDrawio, window, cx);
                    })),
            )
            .child(
                Button::new("btn-vsdx")
                    .primary()
                    .small()
                    .label("Export .vsdx")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_export_vsdx(&ExportVsdx, window, cx);
                    })),
            )
            .child(toolbar_divider())
            .child(
                Button::new("btn-undo")
                    .ghost()
                    .small()
                    .label("Undo")
                    .tooltip("Undo (Ctrl+Z)")
                    .disabled(!can_undo)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_undo(&Undo, window, cx);
                    })),
            )
            .child(
                Button::new("btn-redo")
                    .ghost()
                    .small()
                    .label("Redo")
                    .tooltip("Redo (Ctrl+Y)")
                    .disabled(!can_redo)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_redo(&Redo, window, cx);
                    })),
            )
            .child(toolbar_divider())
            .child(
                Button::new("btn-zoom-out")
                    .ghost()
                    .small()
                    .label("-")
                    .tooltip("Zoom out (Ctrl+-)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_zoom_out(&ZoomOut, window, cx);
                    })),
            )
            .child(
                div()
                    .w(px(46.0))
                    .text_center()
                    .text_xs()
                    .text_color(rgb(0x475569))
                    .child(zoom_pct),
            )
            .child(
                Button::new("btn-zoom-in")
                    .ghost()
                    .small()
                    .label("+")
                    .tooltip("Zoom in (Ctrl+=)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_zoom_in(&ZoomIn, window, cx);
                    })),
            )
            .child(
                Button::new("btn-fit")
                    .ghost()
                    .small()
                    .label("Fit")
                    .tooltip("Fit flowchart in view (Ctrl+0)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_zoom_fit(&ZoomFit, window, cx);
                    })),
            )
            .child(
                Button::new("btn-minimap")
                    .outline()
                    .small()
                    .label(if self.show_minimap {
                        "Map: On"
                    } else {
                        "Map: Off"
                    })
                    .tooltip("Toggle overview map (Rule F5)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_toggle_minimap(&ToggleMinimap, window, cx);
                    })),
            )
            .child(toolbar_divider())
            .child(
                Button::new("btn-renumber")
                    .outline()
                    .small()
                    .label("Number steps in flow order")
                    .tooltip("Number process steps 1, 2, 3 along flow lines (Rule B4)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_renumber(&RenumberSteps, window, cx);
                    })),
            )
    }

    fn render_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w(px(164.0))
            .h_full()
            .p(px(12.0))
            .gap(px(8.0))
            .bg(rgb(0xFFFFFF))
            .border_r_1()
            .border_color(rgb(0xE2E8F0))
            .child(section_heading("STENCIL"))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(0x64748B))
                    .child("Click to pick Quick Shape, or drag onto canvas / arrow."),
            )
            .children(StepKind::ALL.into_iter().map(|kind| {
                let is_active = self.quick_kind == kind;
                let border = if is_active {
                    rgb(0x2563EB)
                } else {
                    rgb(0xE2E8F0)
                };
                let bg = if is_active {
                    rgb(0xEFF6FF)
                } else {
                    rgb(0xFFFFFF)
                };
                let icon_svg = shape_icon_svg(kind);
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "palette-{kind:?}"
                    ))))
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .cursor_grab()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            this.quick_kind = kind;
                            this.interaction = Interaction::DraggingPaletteShape {
                                kind,
                                start_screen: Point::new(
                                    f64::from(event.position.x),
                                    f64::from(event.position.y),
                                ),
                                cursor_world: None,
                                dragged: false,
                            };
                            cx.notify();
                        }),
                    )
                    .child(
                        svg()
                            .data(icon_svg.as_bytes())
                            .size(px(22.0))
                            .text_color(rgb(0x0F172A)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if is_active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .text_color(rgb(0x0F172A))
                            .child(kind.label()),
                    )
            }))
    }

    fn render_canvas_viewport(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let live = self.live_flow();
        let camera = self.camera;
        let selection = self.selection.clone();
        let editing_step = self.editing_step.clone();
        let hovered_step = self.hovered_step.clone();
        let hovered_arrow = self.hovered_arrow.clone();
        let autoconnect_target = hovered_arrow
            .as_ref()
            .and_then(|(step_id, side)| step_toward(&live, step_id, *side).map(|s| s.id.clone()));
        let connection_preview = self.build_connection_preview(&live);
        let marquee_world = match &self.interaction {
            Interaction::MarqueeSelect {
                start_world,
                current_world,
                ..
            } => Some(Rect::new(
                start_world.x.min(current_world.x),
                start_world.y.min(current_world.y),
                (start_world.x - current_world.x).abs(),
                (start_world.y - current_world.y).abs(),
            )),
            _ => None,
        };
        let palette_ghost = match &self.interaction {
            Interaction::DraggingPaletteShape {
                kind,
                cursor_world: Some(pt),
                dragged: true,
                ..
            } => Some((*kind, *pt)),
            _ => None,
        };
        let live_bend_drag = match &self.interaction {
            Interaction::DraggingBend {
                line_id, live_path, ..
            } => Some((line_id.clone(), live_path.clone())),
            _ => None,
        };
        let show_minimap = self.show_minimap;
        let view_entity = cx.entity().downgrade();

        // Compute inline editor overlay coordinates if editing a step
        let inline_overlay = self.editing_step.as_ref().and_then(|step_id| {
            let step = live.steps.iter().find(|s| s.id == *step_id)?;
            let local_rect = camera.world_rect_to_local(step.rect());
            Some(local_rect)
        });

        div()
            .id("flowchart-canvas-viewport")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_canvas_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_canvas_mouse_down))
            .on_scroll(cx.listener(Self::on_canvas_scroll_wheel))
            .child(
                canvas(
                    move |bounds, _window, cx| {
                        let _ = view_entity.update(cx, |this, _cx| {
                            this.canvas_bounds = bounds;
                            if this.needs_initial_fit
                                && f64::from(bounds.size.width) > 40.0
                                && f64::from(bounds.size.height) > 40.0
                            {
                                this.needs_initial_fit = false;
                                this.fit_view();
                            }
                        });
                        bounds
                    },
                    move |bounds, _, window, cx| {
                        let paint_state = CanvasPaintState {
                            flow: &live,
                            camera,
                            selection: &selection,
                            editing_step: editing_step.as_deref(),
                            hovered_step: hovered_step.as_deref(),
                            hovered_arrow: hovered_arrow
                                .as_ref()
                                .map(|(id, side)| (id.as_str(), *side)),
                            autoconnect_target: autoconnect_target.as_deref(),
                            connection_preview: connection_preview.clone(),
                            marquee_world,
                            palette_ghost,
                            live_bend_drag: live_bend_drag
                                .as_ref()
                                .map(|(id, path)| (id.as_str(), path.clone())),
                            show_minimap,
                        };
                        paint_canvas(bounds, &paint_state, window, cx);
                    },
                )
                .size_full(),
            )
            .children(inline_overlay.map(|rect| {
                let pad = 4.0;
                div()
                    .absolute()
                    .left(px((rect.x + pad) as f32))
                    .top(px((rect.y + pad) as f32))
                    .w(px((rect.width - pad * 2.0).max(80.0) as f32))
                    .h(px((rect.height - pad * 2.0).max(36.0) as f32))
                    .bg(rgb(0xFFFFFF))
                    .rounded(px(4.0))
                    .border_2()
                    .border_color(rgb(0x2563EB))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        Textarea::new(&self.inline_editor)
                            .appearance(false)
                            .h_full(),
                    )
            }))
    }

    fn render_inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let flow = self.flow();
        let selected_step = self
            .single_selected_step_id()
            .and_then(|id| flow.steps.iter().find(|s| s.id == id).cloned());
        let selected_line = self
            .single_selected_line_id()
            .and_then(|id| flow.lines.iter().find(|l| l.id == id).cloned());
        let multi_count = self.selection.len();
        let lane_count = flow.lanes.len();

        let mut panel = v_flex()
            .id("inspector-panel")
            .w(px(276.0))
            .h_full()
            .p(px(12.0))
            .gap(px(14.0))
            .bg(rgb(0xFFFFFF))
            .border_l_1()
            .border_color(rgb(0xE2E8F0))
            .overflow_y_scroll();

        // Selected Step Section
        if let Some(step) = selected_step {
            let step_id = step.id.clone();
            let current_kind = step.kind;
            let is_pinned = step.pinned;
            let header = if step.number.is_empty() {
                format!("STEP ({})", step.kind.label().to_uppercase())
            } else {
                format!("STEP {}", step.number)
            };

            let mut step_section =
                v_flex()
                    .gap(px(8.0))
                    .pb(px(10.0))
                    .border_b_1()
                    .border_color(rgb(0xE2E8F0))
                    .child(section_heading(&header))
                    .child(field_label("What happens"))
                    .child(Textarea::new(&self.step_text_input).small())
                    .child(field_label("Shape"))
                    .child(h_flex().flex_wrap().gap(px(4.0)).children(
                        StepKind::ALL.into_iter().map(|kind| {
                            let sid = step_id.clone();
                            let btn = Button::new(SharedString::from(format!("kind-{kind:?}")))
                                .xsmall()
                                .label(kind.label());
                            let btn = if kind == current_kind {
                                btn.primary()
                            } else {
                                btn.outline()
                            };
                            btn.on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(
                                    |f| update_step_kind(f, &sid, kind),
                                    window,
                                    cx,
                                );
                            }))
                        }),
                    ))
                    .child(field_label("Number (process steps)"))
                    .child(Input::new(&self.step_number_input).small())
                    .child(field_label("Document it makes"))
                    .child(Input::new(&self.step_doc_input).small());

            if is_pinned {
                let sid = step_id.clone();
                step_section = step_section.child(
                    Button::new("btn-unpin-step")
                        .outline()
                        .small()
                        .label("Unpin step")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_edit_and_sync(|f| unpin(f, &sid), window, cx);
                        })),
                );
            }

            let del_id = step_id;
            step_section = step_section.child(
                Button::new("btn-del-step")
                    .danger()
                    .small()
                    .label("Delete step")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let ids = HashSet::from([del_id.clone()]);
                        this.selection.clear();
                        this.apply_edit_and_sync(|f| remove_items(f, &ids), window, cx);
                    })),
            );

            panel = panel.child(step_section);
        } else if let Some(line) = selected_line {
            let line_id = line.id.clone();
            let mut line_section = v_flex()
                .gap(px(8.0))
                .pb(px(10.0))
                .border_b_1()
                .border_color(rgb(0xE2E8F0))
                .child(section_heading("LINE"))
                .child(field_label("Label"))
                .child(Input::new(&self.line_label_input).small());

            if line.pinned {
                let lid = line_id.clone();
                line_section = line_section.child(
                    Button::new("btn-unpin-line")
                        .outline()
                        .small()
                        .label("Reset line path")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_edit_and_sync(|f| unpin(f, &lid), window, cx);
                        })),
                );
            }

            line_section = line_section.child(
                Button::new("btn-del-line")
                    .danger()
                    .small()
                    .label("Delete line")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let ids = HashSet::from([line_id.clone()]);
                        this.selection.clear();
                        this.apply_edit_and_sync(|f| remove_items(f, &ids), window, cx);
                    })),
            );

            panel = panel.child(line_section);
        } else if multi_count > 1 {
            panel = panel.child(
                v_flex()
                    .gap(px(8.0))
                    .pb(px(10.0))
                    .border_b_1()
                    .border_color(rgb(0xE2E8F0))
                    .child(section_heading(&format!("{multi_count} ITEMS SELECTED")))
                    .child(
                        Button::new("btn-del-multi")
                            .danger()
                            .small()
                            .label("Delete selected")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.action_delete(&DeleteSelected, window, cx);
                            })),
                    ),
            );
        }

        // Flowchart Metadata Section
        panel = panel.child(
            v_flex()
                .gap(px(8.0))
                .pb(px(10.0))
                .border_b_1()
                .border_color(rgb(0xE2E8F0))
                .child(section_heading("FLOWCHART"))
                .child(field_label("Title"))
                .child(Input::new(&self.title_input).small())
                .child(field_label("Code"))
                .child(Input::new(&self.code_input).small())
                .child(field_label("Version"))
                .child(Input::new(&self.version_input).small()),
        );

        // Lanes Section (Rule F2)
        let mut lanes_section = v_flex().gap(px(6.0)).child(section_heading("LANES"));
        for (index, (lane_id, input_state, _)) in self.lane_inputs.iter().enumerate() {
            let lid = lane_id.clone();
            lanes_section = lanes_section.child(
                h_flex()
                    .w_full()
                    .gap(px(4.0))
                    .items_center()
                    .child(div().flex_1().child(Input::new(input_state).small()))
                    .child(
                        Button::new(SharedString::from(format!("lane-up-{index}")))
                            .ghost()
                            .xsmall()
                            .label("Up")
                            .disabled(index == 0)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| move_lane(f, index, -1), window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("lane-dn-{index}")))
                            .ghost()
                            .xsmall()
                            .label("Dn")
                            .disabled(index + 1 >= lane_count)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| move_lane(f, index, 1), window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("lane-rm-{index}")))
                            .danger()
                            .xsmall()
                            .label("x")
                            .disabled(lane_count <= 1)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| remove_lane(f, &lid), window, cx);
                            })),
                    ),
            );
        }

        lanes_section = lanes_section.child(
            Button::new("btn-add-lane")
                .outline()
                .small()
                .label("+ Add lane")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_edit_and_sync(|f| add_lane(f, "New lane"), window, cx);
                })),
        );

        panel.child(lanes_section)
    }

    fn render_status_bar(&self) -> impl IntoElement {
        let (msg_text, msg_color, bg_color) = match &self.status {
            Some(s) if s.is_error => (s.text.clone(), rgb(0xB91C1C), rgb(0xFEF2F2)),
            Some(s) => (s.text.clone(), rgb(0x334155), rgb(0xF8FAFC)),
            None => (
                "Space+Drag or Middle-Drag to pan  |  Scroll to zoom  |  Double-click / F2 to edit step text"
                    .to_owned(),
                rgb(0x64748B),
                rgb(0xF8FAFC),
            ),
        };
        let counts = format!(
            "{} lanes  |  {} steps  |  {} lines",
            self.flow().lanes.len(),
            self.flow().steps.len(),
            self.flow().lines.len(),
        );

        h_flex()
            .w_full()
            .h(px(28.0))
            .px(px(12.0))
            .justify_between()
            .items_center()
            .bg(bg_color)
            .border_t_1()
            .border_color(rgb(0xE2E8F0))
            .text_xs()
            .child(div().text_color(msg_color).child(msg_text))
            .child(div().text_color(rgb(0x64748B)).child(counts))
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
            .bg(rgb(0xF5F7FA))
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
                if event.keystroke.key == "space" && this.editing_step.is_none() {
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
            .child(self.render_status_bar())
    }
}

fn toolbar_divider() -> impl IntoElement {
    div()
        .w(px(1.0))
        .h(px(20.0))
        .mx(px(4.0))
        .bg(rgba(0xCBD5E1FF))
}

fn section_heading(title: &str) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(rgb(0x475569))
        .child(title.to_owned())
}

fn field_label(label: &str) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(rgb(0x64748B))
        .child(label.to_owned())
}

fn shape_icon_svg(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Process => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 5H22V19H2Z" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#
        }
        StepKind::Decision => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2L22 12L12 22L2 12Z" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#
        }
        StepKind::Subprocess => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 5H22V19H2Z M5.5 5V19 M18.5 5V19" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#
        }
        StepKind::Start | StepKind::End => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M8 7H16A5 5 0 0 1 16 17H8A5 5 0 0 1 8 7Z" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#
        }
    }
}
