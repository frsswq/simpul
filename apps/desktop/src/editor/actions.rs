//! GPUI editor actions, command registry metadata, inline step editing, and `AutoConnect` triggers.

use std::collections::HashSet;

use flow_core::{
    Point, Rect, Side, StepKind, connect_toward, frame_of, new_flow, quick_add, remove_items,
    renumber, step_toward, update_step_text,
};
use gpui::{Context, Window, actions};
use simpul_kernel::{CommandRegistry, CommandSpec};

use super::FlowchartEditor;
use super::state::{EditorMode, HoverEvent};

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

/// Register Simpul's built-in commands in a [`CommandRegistry`] for menus, tooltips,
/// and future command palettes.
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
            id: "file.export_drawio",
            title: "Export .drawio",
            category: "File",
            shortcut: None,
        },
        CommandSpec {
            id: "file.export_vsdx",
            title: "Export .vsdx",
            category: "File",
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
            id: "edit.delete",
            title: "Delete Selected",
            category: "Edit",
            shortcut: Some("Delete"),
        },
        CommandSpec {
            id: "edit.inline",
            title: "Edit Selected Step",
            category: "Edit",
            shortcut: Some("F2"),
        },
        CommandSpec {
            id: "design.renumber",
            title: "Number Shapes",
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
            id: "view.minimap",
            title: "Toggle Pan & Zoom",
            category: "View",
            shortcut: None,
        },
    ] {
        registry.register(spec);
    }
    registry
}

impl FlowchartEditor {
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
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        self.selection.clear();
        self.history.reset(new_flow("sop"));
        self.doc_gen = self.doc_gen.wrapping_add(1);
        self.current_file = None;
        self.needs_initial_fit = true;
        self.focus_handle.focus(window, cx);
        self.sync_inspector_inputs(window, cx);
        self.set_status("Created a new Cross-Functional Flowchart.", false, cx);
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
        self.update_chrome(|chrome| {
            chrome.show_minimap = !chrome.show_minimap;
        });
        cx.notify();
    }

    pub(super) fn action_renumber(
        &mut self,
        _: &RenumberSteps,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_edit_and_sync(renumber, window, cx);
        self.set_status("Numbered Process shapes in flow order.", false, cx);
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

    pub(super) fn action_cancel(
        &mut self,
        _: &CancelAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        let ruler_pad = if self.show_rulers() { 20.0 } else { 0.0 };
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
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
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
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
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
