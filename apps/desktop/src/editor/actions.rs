//! GPUI editor actions, command registry metadata, strict-grid keyboard authoring,
//! inline editing, and `AutoConnect` triggers.

use std::collections::HashSet;

use flow_core::{
    GridSlot, Point, Rect, Side, StepKind, chain_step, compact_grid, connect_toward, frame_of,
    layout_flow, new_flow, place_step, remove_items, remove_lane, rename_lane, renumber, set_label,
    step_at_slot, step_toward, update_step_text,
};
use gpui::{Context, KeyDownEvent, Window, actions};
use simpul_kernel::{CommandRegistry, CommandSpec};

use super::FlowchartEditor;
use super::state::{EditorMode, HoverEvent, InlineEditTarget, ToolbarMenu};
use crate::canvas_geom::visible_col_count;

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
        ExportPdf,
        ExportPng,
        ZoomIn,
        ZoomOut,
        ZoomFit,
        ToggleMinimap,
        RenumberSteps,
        CompactGrid,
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
            id: "file.export_pdf",
            title: "Export .pdf",
            category: "File",
            shortcut: None,
        },
        CommandSpec {
            id: "file.export_png",
            title: "Export .png",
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
            id: "design.compact",
            title: "Compact Grid",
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
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            cx.notify();
            return;
        }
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
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            cx.notify();
            return;
        }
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
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            cx.notify();
            return;
        }
        if self.mode.is_editing() {
            return;
        }
        if let Some(lane_id) = self.selected_lane.clone() {
            if self.flow().lanes.len() <= 1 {
                self.set_status("A flowchart must keep at least one swimlane.", false, cx);
                return;
            }
            self.selected_lane = None;
            self.apply_edit_and_sync(|flow| remove_lane(flow, &lane_id), window, cx);
            return;
        }
        if self.selection.is_empty() {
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
        self.selected_lane = None;
        let fresh = new_flow("sop");
        self.cursor_slot = fresh
            .lanes
            .first()
            .map(|lane| GridSlot::new(lane.id.clone(), 0, 0));
        self.history.reset(fresh);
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
        self.set_status("Numbered shapes in flow order.", false, cx);
    }

    pub(super) fn action_compact_grid(
        &mut self,
        _: &CompactGrid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_edit_and_sync(compact_grid, window, cx);
        self.set_status("Removed empty grid columns and rows.", false, cx);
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
        } else if let Some(lane_id) = self.selected_lane.clone() {
            self.begin_inline_lane_edit(&lane_id, window, cx);
        } else if let Some(line_id) = self.single_selected_line_id() {
            self.begin_inline_line_edit(&line_id, window, cx);
        }
    }

    pub(super) fn action_cancel(
        &mut self,
        _: &CancelAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.toolbar_menu() != ToolbarMenu::Closed {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
            cx.notify();
            return;
        }
        if self.mode.is_editing() {
            self.commit_inline_edit(None, window, cx);
            return;
        }
        if !self.mode.is_idle() {
            self.mode = EditorMode::Idle;
            self.set_status("Cancelled.", false, cx);
            cx.notify();
            return;
        }
        if !self.selection.is_empty() || self.selected_lane.is_some() {
            self.selection.clear();
            self.selected_lane = None;
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    pub(super) fn fit_view(&mut self) {
        let frame = frame_of(self.flow());
        let vw = f64::from(self.canvas_bounds.size.width).max(120.0);
        let vh = f64::from(self.canvas_bounds.size.height).max(120.0);
        self.camera.fit_rect(
            vw,
            vh,
            Rect::new(-24.0, -36.0, frame.width + 48.0, frame.height + 60.0),
            36.0,
        );
    }

    // --- Fast strict-grid keyboard authoring ---

    pub(super) fn handle_grid_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_handle.is_focused(window) || self.mode.is_editing() {
            return;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.platform || mods.alt {
            return;
        }
        let key = event.keystroke.key.as_str();

        if key == "space" {
            self.space_pan_held = true;
            cx.notify();
            return;
        }

        if !self.mode.is_idle() {
            return;
        }

        // Shift + Up/Down on a selected step hands off to the adjacent swimlane immediately.
        if mods.shift
            && matches!(key, "up" | "down")
            && let Some(step_id) = self.single_selected_step_id()
        {
            let side = if key == "down" {
                Side::Bottom
            } else {
                Side::Top
            };
            self.chain_and_edit(&step_id, side, StepKind::Process, None, window, cx);
            return;
        }

        // Arrow keys move the active grid cursor across cells (selecting any occupied step).
        if matches!(key, "left" | "right" | "up" | "down") {
            self.move_grid_cursor(key, window, cx);
            return;
        }

        // Enter / Tab: chain a new Process step to the right (or place on an empty cursor cell).
        if matches!(key, "enter" | "tab") {
            if let Some(step_id) = self.single_selected_step_id() {
                self.chain_and_edit(&step_id, Side::Right, StepKind::Process, None, window, cx);
            } else if let Some(slot) = self.cursor_slot.clone() {
                self.place_at_cursor_and_edit(slot, StepKind::Process, window, cx);
            } else if let Some(lane_id) = self.selected_lane.clone() {
                self.begin_inline_lane_edit(&lane_id, window, cx);
            } else if let Some(line_id) = self.single_selected_line_id() {
                self.begin_inline_line_edit(&line_id, window, cx);
            }
            return;
        }

        // Decision quick branches (`Y` = Yes right, `N` = No down).
        if matches!(key, "y" | "n")
            && let Some(step_id) = self.single_selected_step_id()
            && self
                .flow()
                .steps
                .iter()
                .any(|s| s.id == step_id && s.kind == StepKind::Decision)
        {
            let (side, lbl) = if key == "y" {
                (Side::Right, "Yes")
            } else {
                (Side::Bottom, "No")
            };
            self.chain_and_edit(
                &step_id,
                side,
                StepKind::Process,
                Some(lbl.to_owned()),
                window,
                cx,
            );
            return;
        }

        // `C`: enter click-to-connect mode from the selected step.
        if key == "c"
            && let Some(step_id) = self.single_selected_step_id()
        {
            let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
            self.mode = EditorMode::ConnectingFromStep { from_step: step_id };
            self.set_status(
                "Click a target shape to connect, or press Escape to cancel.",
                false,
                cx,
            );
            cx.notify();
            return;
        }

        // Single-key shape shortcuts (`P` Process, `D` Decision, `S` Subprocess, `T` Start/End).
        let maybe_kind = match key {
            "p" => Some(StepKind::Process),
            "d" => Some(StepKind::Decision),
            "s" => Some(StepKind::Subprocess),
            "t" | "e" => Some(if self.single_selected_step_id().is_some() {
                StepKind::End
            } else {
                StepKind::Start
            }),
            _ => None,
        };
        if let Some(kind) = maybe_kind {
            if let Some(step_id) = self.single_selected_step_id() {
                self.chain_and_edit(&step_id, Side::Right, kind, None, window, cx);
            } else if let Some(slot) = self.cursor_slot.clone() {
                self.place_at_cursor_and_edit(slot, kind, window, cx);
            }
        }
    }

    fn move_grid_cursor(&mut self, dir: &str, window: &mut Window, cx: &mut Context<Self>) {
        let flow = self.flow();
        if flow.lanes.is_empty() {
            return;
        }
        let layout = layout_flow(flow);
        let max_col = visible_col_count(&layout).saturating_sub(1);

        let current = self
            .cursor_slot
            .clone()
            .or_else(|| {
                self.single_selected_step_id()
                    .and_then(|id| flow.steps.iter().find(|s| s.id == id))
                    .map(flow_core::Step::slot)
            })
            .unwrap_or_else(|| GridSlot::new(flow.lanes[0].id.clone(), 0, 0));

        let lane_idx = flow
            .lanes
            .iter()
            .position(|l| l.id == current.lane)
            .unwrap_or(0);
        let track_count = layout
            .lanes
            .get(lane_idx)
            .map_or(1, |l| l.track_ys.len().max(1)) as u16;

        let next = match dir {
            "left" => GridSlot::new(current.lane, current.track, current.col.saturating_sub(1)),
            "right" => GridSlot::new(
                current.lane,
                current.track,
                current.col.saturating_add(1).min(max_col),
            ),
            "down" => {
                if current.track + 1 < track_count {
                    GridSlot::new(current.lane, current.track + 1, current.col)
                } else if lane_idx + 1 < flow.lanes.len() {
                    GridSlot::new(flow.lanes[lane_idx + 1].id.clone(), 0, current.col)
                } else {
                    current
                }
            }
            "up" => {
                if current.track > 0 {
                    GridSlot::new(current.lane, current.track - 1, current.col)
                } else if lane_idx > 0 {
                    let prev_tracks = layout
                        .lanes
                        .get(lane_idx - 1)
                        .map_or(1, |l| l.track_ys.len().max(1))
                        as u16;
                    GridSlot::new(
                        flow.lanes[lane_idx - 1].id.clone(),
                        prev_tracks.saturating_sub(1),
                        current.col,
                    )
                } else {
                    current
                }
            }
            _ => current,
        };

        let hit_step_id = step_at_slot(flow, &next).map(|step| step.id.clone());
        self.selected_lane = None;
        self.selection.clear();
        if let Some(step_id) = hit_step_id {
            self.selection.insert(step_id);
        }
        self.cursor_slot = Some(next);
        self.sync_inspector_inputs(window, cx);
        cx.notify();
    }

    fn place_at_cursor_and_edit(
        &mut self,
        slot: GridSlot,
        kind: StepKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (next, maybe_id) = place_step(self.flow(), kind, slot.clone());
        let Some(new_id) = maybe_id else {
            return;
        };
        if self.history.push(next) {
            self.selected_lane = None;
            self.selection = HashSet::from([new_id.clone()]);
            self.cursor_slot = Some(slot);
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            self.begin_inline_edit(&new_id, window, cx);
            cx.notify();
        }
    }

    fn chain_and_edit(
        &mut self,
        from_id: &str,
        side: Side,
        kind: StepKind,
        label: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        let (next, maybe_id) = chain_step(self.flow(), from_id, side, kind, label);
        let Some(new_id) = maybe_id else {
            return;
        };
        let new_slot = next
            .steps
            .iter()
            .find(|s| s.id == new_id)
            .map(flow_core::Step::slot);
        if self.history.push(next) {
            self.selected_lane = None;
            self.selection = HashSet::from([new_id.clone()]);
            self.cursor_slot = new_slot;
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            self.begin_inline_edit(&new_id, window, cx);
            cx.notify();
        }
    }

    // --- Inline text editing for steps, swimlane headers, and connector labels ---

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
        let slot = step.slot();
        self.selected_lane = None;
        self.selection = HashSet::from([step_id.to_owned()]);
        self.cursor_slot = Some(slot);
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::Step(step_id.to_owned()),
        };
        self.focus_inline_editor(text, window, cx);
    }

    pub(super) fn begin_inline_lane_edit(
        &mut self,
        lane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(lane) = self.flow().lanes.iter().find(|l| l.id == lane_id) else {
            return;
        };
        let name = lane.name.clone();
        self.selection.clear();
        self.selected_lane = Some(lane_id.to_owned());
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::Lane(lane_id.to_owned()),
        };
        self.focus_inline_editor(name, window, cx);
    }

    pub(super) fn begin_inline_line_edit(
        &mut self,
        line_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(line) = self.flow().lines.iter().find(|l| l.id == line_id) else {
            return;
        };
        let label = line.label.clone().unwrap_or_default();
        self.selected_lane = None;
        self.selection = HashSet::from([line_id.to_owned()]);
        self.mode = EditorMode::InlineEditing {
            target: InlineEditTarget::Line(line_id.to_owned()),
        };
        self.focus_inline_editor(label, window, cx);
    }

    fn focus_inline_editor(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        self.inline_editor.update(cx, |state, cx| {
            state.set_value(value, window, cx);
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
        let Some(target) = self.mode.take_inline_editing() else {
            return;
        };
        if let Some(raw) = new_text {
            let trimmed = raw.trim().to_owned();
            match target {
                InlineEditTarget::Step(step_id) => {
                    if !trimmed.is_empty() {
                        self.apply_edit_and_sync(
                            |flow| update_step_text(flow, &step_id, trimmed.clone()),
                            window,
                            cx,
                        );
                    }
                }
                InlineEditTarget::Lane(lane_id) => {
                    if !trimmed.is_empty() {
                        self.apply_edit_and_sync(
                            |flow| rename_lane(flow, &lane_id, trimmed.clone()),
                            window,
                            cx,
                        );
                    }
                }
                InlineEditTarget::Line(line_id) => {
                    let label = (!trimmed.is_empty()).then_some(trimmed);
                    self.apply_edit_and_sync(
                        |flow| set_label(flow, &line_id, label.clone()),
                        window,
                        cx,
                    );
                }
            }
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    // --- AutoConnect trigger (grid-snapped chaining or connecting) ---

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
        self.chain_and_edit(from_id, side, kind, None, window, cx);
    }
}
