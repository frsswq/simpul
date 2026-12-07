//! Interactive two-way sync actions for the right outline sidebar.
//!
//! Every mutation dispatches the same undoable `flow-core` edit commands and central
//! reconciliation used by canvas interactions so canvas, sidebar, undo/redo, dirty state,
//! and draft autosave remain synchronized.

use std::collections::HashSet;

use flow_core::{
    DocumentStyle, End, Side, StepKind, add_line, chain_step, move_step_to_lane, remove_items,
    set_document, set_document_style, set_label, swap_steps, update_step_kind, update_step_number,
    update_step_text,
};
use gpui::{Context, Pixels, Point, Window};

use super::OUTLINE_UI_SLOT;
use crate::editor::FlowchartEditor;
use crate::editor::state::{
    ChromeState, EditorMode, OUTLINE_SIDEBAR_SLOT, OutlineInteraction, OutlineSidebarState,
};

impl FlowchartEditor {
    pub(in crate::editor) fn is_outline_open(&self) -> bool {
        self.slots
            .get(&OUTLINE_SIDEBAR_SLOT)
            .is_some_and(OutlineSidebarState::is_open)
    }

    pub(in crate::editor) fn outline_interaction(&self) -> OutlineInteraction {
        self.slots
            .get(&OUTLINE_SIDEBAR_SLOT)
            .map_or_default(|s| s.interaction.clone())
    }

    pub(in crate::editor) fn outline_is_editing_text(&self) -> bool {
        self.slots
            .get(&OUTLINE_SIDEBAR_SLOT)
            .is_some_and(|s| s.interaction.is_editing_text())
    }

    pub(in crate::editor) fn outline_has_interaction(&self) -> bool {
        self.slots
            .get(&OUTLINE_SIDEBAR_SLOT)
            .is_some_and(|s| s.interaction.is_active())
    }

    pub(in crate::editor) fn toggle_outline_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_editing = self.outline_is_editing_text();
        self.slots
            .update(&OUTLINE_SIDEBAR_SLOT, OutlineSidebarState::toggle);
        if let Some(ui) = self.slots.get(&OUTLINE_UI_SLOT) {
            *ui.shown_step.borrow_mut() = None;
        }
        if was_editing {
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    pub(in crate::editor) fn open_outline_sidebar(&mut self, cx: &mut Context<Self>) {
        self.slots
            .update(&OUTLINE_SIDEBAR_SLOT, OutlineSidebarState::open);
        if let Some(ui) = self.slots.get(&OUTLINE_UI_SLOT) {
            *ui.shown_step.borrow_mut() = None;
        }
        cx.notify();
    }

    pub(in crate::editor) fn close_outline_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_editing = self.outline_is_editing_text();
        self.slots
            .update(&OUTLINE_SIDEBAR_SLOT, OutlineSidebarState::close);
        if was_editing {
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    pub(in crate::editor) fn cancel_outline_interaction(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_editing = self.outline_is_editing_text();
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        if was_editing {
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    /// Select a step from the outline sidebar and pan the canvas so it is visible.
    pub(super) fn outline_select_step(
        &mut self,
        step_id: &str,
        scroll_sidebar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.flow().steps.iter().any(|s| s.id == step_id) {
            return;
        }
        self.close_popovers();
        self.selected_lane = None;
        self.update_chrome(ChromeState::clear_aux_selections);
        self.selection = HashSet::from([step_id.to_owned()]);
        if !scroll_sidebar && let Some(ui) = self.slots.get(&OUTLINE_UI_SLOT) {
            *ui.shown_step.borrow_mut() = Some(step_id.to_owned());
        } else if scroll_sidebar && let Some(ui) = self.slots.get(&OUTLINE_UI_SLOT) {
            *ui.shown_step.borrow_mut() = None;
        }
        self.reveal_steps(&[step_id.to_owned()]);
        self.sync_inspector_inputs(window, cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(in crate::editor) fn update_outline_row_drag(
        &mut self,
        screen_pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        const DRAG_THRESHOLD_PX: f64 = 4.0;
        let EditorMode::DraggingOutlineRow {
            step_id,
            start_screen_y,
            target_step,
            moved,
        } = &mut self.mode
        else {
            return;
        };
        if !*moved && (f64::from(screen_pos.y) - *start_screen_y).abs() >= DRAG_THRESHOLD_PX {
            *moved = true;
        }
        if *moved {
            let next_target = self
                .slots
                .get(&OUTLINE_UI_SLOT)
                .and_then(|ui| ui.hit_swap_target(screen_pos, step_id));
            if *target_step != next_target {
                *target_step = next_target;
            }
            cx.notify();
        }
    }

    pub(in crate::editor) fn outline_swap_steps(
        &mut self,
        from_id: &str,
        to_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if from_id == to_id {
            return;
        }
        let a = from_id.to_owned();
        let b = to_id.to_owned();
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        self.apply_edit_and_sync(|flow| swap_steps(flow, &a, &b), window, cx);
        self.outline_select_step(&a, true, window, cx);
        self.set_status("Swapped steps.", false, cx);
    }

    pub(super) fn begin_outline_text_edit(
        &mut self,
        next_interaction: OutlineInteraction,
        initial_value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popovers();
        self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            state.interaction = next_interaction;
        });
        if let Some(input) = self.slots.get(&OUTLINE_UI_SLOT).map(|ui| ui.input.clone()) {
            input.update(cx, |state, cx| {
                state.set_value(initial_value, window, cx);
                state.focus(window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn commit_outline_text_edit(
        &mut self,
        raw_value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev = self
            .slots
            .get(&OUTLINE_SIDEBAR_SLOT)
            .map_or_default(|s| s.interaction.clone());
        if !prev.is_editing_text() {
            return;
        }
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        let trimmed = raw_value.trim().to_owned();
        match prev {
            OutlineInteraction::EditingNumber { step_id } => {
                self.apply_edit_and_sync(
                    |flow| update_step_number(flow, &step_id, trimmed.clone()),
                    window,
                    cx,
                );
            }
            OutlineInteraction::EditingActivity { step_id } => {
                if !trimmed.is_empty() {
                    self.apply_edit_and_sync(
                        |flow| update_step_text(flow, &step_id, trimmed.clone()),
                        window,
                        cx,
                    );
                }
            }
            OutlineInteraction::EditingDocument { step_id } => {
                let doc = (!trimmed.is_empty()).then_some(trimmed);
                self.apply_edit_and_sync(
                    |flow| set_document(flow, &step_id, doc.clone()),
                    window,
                    cx,
                );
            }
            OutlineInteraction::EditingBranchLabel { line_id } => {
                let label = (!trimmed.is_empty()).then_some(trimmed);
                self.apply_edit_and_sync(
                    |flow| set_label(flow, &line_id, label.clone()),
                    window,
                    cx,
                );
            }
            OutlineInteraction::None
            | OutlineInteraction::PickingRole { .. }
            | OutlineInteraction::PickingType { .. }
            | OutlineInteraction::AddingConnection { .. } => {}
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(super) fn toggle_outline_picker(
        &mut self,
        picker: OutlineInteraction,
        cx: &mut Context<Self>,
    ) {
        self.close_popovers();
        self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            if state.interaction == picker {
                state.interaction = OutlineInteraction::None;
            } else {
                state.interaction = picker;
            }
        });
        cx.notify();
    }

    pub(super) fn outline_set_role(
        &mut self,
        step_id: &str,
        lane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        let sid = step_id.to_owned();
        let lid = lane_id.to_owned();
        self.apply_edit_and_sync(|flow| move_step_to_lane(flow, &sid, &lid), window, cx);
        self.outline_select_step(&sid, false, window, cx);
    }

    pub(super) fn outline_set_kind(
        &mut self,
        step_id: &str,
        kind: StepKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        let sid = step_id.to_owned();
        self.apply_edit_and_sync(|flow| update_step_kind(flow, &sid, kind), window, cx);
    }

    pub(super) fn outline_set_branch_label_preset(
        &mut self,
        line_id: &str,
        label: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        let lid = line_id.to_owned();
        let lbl = label.map(ToOwned::to_owned);
        self.apply_edit_and_sync(|flow| set_label(flow, &lid, lbl.clone()), window, cx);
        self.focus_handle.focus(window, cx);
    }

    pub(super) fn outline_remove_line(
        &mut self,
        line_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        let ids = HashSet::from([line_id.to_owned()]);
        self.apply_edit_and_sync(|flow| remove_items(flow, &ids), window, cx);
    }

    pub(super) fn outline_add_connection(
        &mut self,
        from_step_id: &str,
        to_step_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        let (next, added) = add_line(self.flow(), End::auto(from_step_id), End::auto(to_step_id));
        if added.is_some() && self.history_mut().push(next) {
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            cx.notify();
        }
    }

    pub(super) fn outline_toggle_document_style(
        &mut self,
        step_id: &str,
        current: DocumentStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_style = match current {
            DocumentStyle::Single => DocumentStyle::Multiple,
            DocumentStyle::Multiple => DocumentStyle::Single,
        };
        let sid = step_id.to_owned();
        self.apply_edit_and_sync(
            |flow| set_document_style(flow, &sid, next_style),
            window,
            cx,
        );
    }

    pub(super) fn outline_remove_document(
        &mut self,
        step_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        let sid = step_id.to_owned();
        self.apply_edit_and_sync(|flow| set_document(flow, &sid, None), window, cx);
    }

    /// Insert a connected next step in the same lane at the next open column/slot,
    /// select it on canvas and sidebar, and open inline Activity editing.
    pub(super) fn outline_insert_next_step(
        &mut self,
        from_step_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flow = self.flow();
        let default_label = flow
            .steps
            .iter()
            .find(|s| s.id == from_step_id && s.kind == StepKind::Decision)
            .and_then(|_| {
                let has_yes = flow.lines.iter().any(|l| {
                    l.from.step == from_step_id
                        && l.label
                            .as_deref()
                            .is_some_and(|t| t.trim().eq_ignore_ascii_case("yes"))
                });
                let has_no = flow.lines.iter().any(|l| {
                    l.from.step == from_step_id
                        && l.label
                            .as_deref()
                            .is_some_and(|t| t.trim().eq_ignore_ascii_case("no"))
                });
                if !has_yes {
                    Some("Yes".to_owned())
                } else if !has_no {
                    Some("No".to_owned())
                } else {
                    None
                }
            });
        let (next, added) = chain_step(
            flow,
            from_step_id,
            Side::Right,
            StepKind::Process,
            default_label,
        );
        if let Some(new_id) = added
            && self.history_mut().push(next)
        {
            self.selected_lane = None;
            self.update_chrome(ChromeState::clear_aux_selections);
            self.selection = HashSet::from([new_id.clone()]);
            self.reconcile_after_flow_change(Some(window), cx);
            self.reveal_steps(std::slice::from_ref(&new_id));
            self.sync_inspector_inputs(window, cx);
            let default_text = self
                .flow()
                .steps
                .iter()
                .find(|s| s.id == new_id)
                .map_or_default(|s| s.text.clone());
            if let Some(ui) = self.slots.get(&OUTLINE_UI_SLOT) {
                *ui.shown_step.borrow_mut() = None;
            }
            self.begin_outline_text_edit(
                OutlineInteraction::EditingActivity { step_id: new_id },
                default_text,
                window,
                cx,
            );
        }
    }

    pub(super) fn outline_delete_step(
        &mut self,
        step_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.update(
            &OUTLINE_SIDEBAR_SLOT,
            OutlineSidebarState::clear_interaction,
        );
        let ids = HashSet::from([step_id.to_owned()]);
        self.apply_edit_and_sync(|flow| remove_items(flow, &ids), window, cx);
    }
}
