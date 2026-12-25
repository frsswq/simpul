//! Interactive two-way sync actions for the right outline sidebar.

use std::collections::HashSet;

use flow_core::{
    Side, StepKind, chain_step, move_step_to_lane, remove_items, set_document, swap_steps,
    update_step_kind, update_step_number, update_step_text,
};
use rune::Tx;

use crate::editor::FlowchartEditor;
use crate::editor::state::{
    ChromeState, OUTLINE_SIDEBAR_SLOT, OutlineInteraction, OutlineSidebarState,
};

impl FlowchartEditor {
    pub(in crate::editor) fn init_outline_sidebar(&mut self) {
        self.slots
            .insert(&OUTLINE_SIDEBAR_SLOT, OutlineSidebarState::default());
    }

    pub(in crate::editor) fn is_outline_open(&self) -> bool {
        self.slots
            .get(&OUTLINE_SIDEBAR_SLOT)
            .is_some_and(OutlineSidebarState::is_open)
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

    pub(in crate::editor) fn toggle_outline_sidebar(&mut self) {
        self.slots
            .update(&OUTLINE_SIDEBAR_SLOT, OutlineSidebarState::toggle);
    }

    pub(in crate::editor) fn open_outline_sidebar(&mut self) {
        self.slots
            .update(&OUTLINE_SIDEBAR_SLOT, OutlineSidebarState::open);
    }

    pub(in crate::editor) fn close_outline_sidebar(&mut self) {
        self.slots
            .update(&OUTLINE_SIDEBAR_SLOT, OutlineSidebarState::close);
    }

    pub(in crate::editor) fn cancel_outline_interaction(&mut self) {
        self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            state.clear_interaction();
        });
    }

    pub(in crate::editor) fn outline_select_step(&mut self, step_id: &str) {
        self.selected_lane = None;
        self.update_chrome(ChromeState::clear_aux_selections);
        self.selection = HashSet::from([step_id.to_owned()]);
        self.sync_inspector_inputs();
    }

    pub(super) fn outline_select_diagnostic(
        &mut self,
        step_id: Option<&str>,
        line_id: Option<&str>,
    ) {
        if let Some(lid) = line_id {
            self.selected_lane = None;
            self.update_chrome(ChromeState::clear_aux_selections);
            self.selection = HashSet::from([lid.to_owned()]);
            self.sync_inspector_inputs();
        } else if let Some(sid) = step_id {
            self.outline_select_step(sid);
        }
    }

    pub(super) fn outline_begin_edit_activity(&mut self, step_id: &str, tx: &mut Tx) {
        let Some(text) = self
            .flow()
            .steps
            .iter()
            .find(|s| s.id == step_id)
            .map(|s| s.text.clone())
        else {
            return;
        };
        self.outline_select_step(step_id);
        self.outline_input = rune::TextEdit::new(text);
        self.outline_input.set_single_line(true);
        let len = self.outline_input.text.len();
        self.outline_input.set_selection(0, len);
        self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            state.interaction = OutlineInteraction::EditingActivity {
                step_id: step_id.to_owned(),
            };
        });
        tx.focus("outline-inline-input", false);
    }

    pub(super) fn outline_begin_edit_document(&mut self, step_id: &str, tx: &mut Tx) {
        let Some(doc) = self
            .flow()
            .steps
            .iter()
            .find(|s| s.id == step_id && s.kind.allows_document())
            .map(|s| s.document.clone().unwrap_or_default())
        else {
            return;
        };
        self.outline_select_step(step_id);
        self.outline_input = rune::TextEdit::new(doc);
        self.outline_input.set_single_line(true);
        let len = self.outline_input.text.len();
        self.outline_input.set_selection(0, len);
        self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            state.interaction = OutlineInteraction::EditingDocument {
                step_id: step_id.to_owned(),
            };
        });
        tx.focus("outline-inline-input", false);
    }

    pub(super) fn commit_outline_text_edit(&mut self, value: String, tx: &mut Tx) {
        let interaction = self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            std::mem::replace(&mut state.interaction, OutlineInteraction::None)
        });
        match interaction {
            OutlineInteraction::EditingActivity { step_id } => {
                self.apply_edit_and_sync(
                    |f| update_step_text(f, &step_id, value.clone()),
                    Some(tx),
                );
            }
            OutlineInteraction::EditingDocument { step_id } => {
                let doc = (!value.trim().is_empty()).then_some(value);
                self.apply_edit_and_sync(|f| set_document(f, &step_id, doc.clone()), Some(tx));
            }
            OutlineInteraction::EditingNumber { step_id } => {
                self.apply_edit_and_sync(
                    |f| update_step_number(f, &step_id, value.trim().to_owned()),
                    Some(tx),
                );
            }
            _ => {}
        }
        tx.blur();
    }

    pub(super) fn outline_toggle_kind_picker(&mut self, step_id: &str) {
        self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            if matches!(
                &state.interaction,
                OutlineInteraction::PickingType { step_id: id } if id == step_id
            ) {
                state.interaction = OutlineInteraction::None;
            } else {
                state.interaction = OutlineInteraction::PickingType {
                    step_id: step_id.to_owned(),
                };
            }
        });
    }

    pub(super) fn outline_toggle_lane_picker(&mut self, step_id: &str) {
        self.slots.update(&OUTLINE_SIDEBAR_SLOT, |state| {
            if matches!(
                &state.interaction,
                OutlineInteraction::PickingRole { step_id: id } if id == step_id
            ) {
                state.interaction = OutlineInteraction::None;
            } else {
                state.interaction = OutlineInteraction::PickingRole {
                    step_id: step_id.to_owned(),
                };
            }
        });
    }

    pub(super) fn outline_set_step_kind(&mut self, step_id: &str, kind: StepKind, tx: &mut Tx) {
        self.cancel_outline_interaction();
        let sid = step_id.to_owned();
        self.apply_edit_and_sync(|f| update_step_kind(f, &sid, kind), Some(tx));
    }

    pub(super) fn outline_set_step_lane(&mut self, step_id: &str, lane_id: &str, tx: &mut Tx) {
        self.cancel_outline_interaction();
        let sid = step_id.to_owned();
        let lid = lane_id.to_owned();
        self.apply_edit_and_sync(|f| move_step_to_lane(f, &sid, &lid), Some(tx));
    }

    pub(super) fn outline_add_next_step(&mut self, from_id: &str, tx: &mut Tx) {
        let (next, added) = chain_step(self.flow(), from_id, Side::Right, StepKind::Process, None);
        if let Some(new_id) = added
            && self.history_mut().push(next)
        {
            self.selection = HashSet::from([new_id.clone()]);
            self.reconcile_after_flow_change(Some(tx));
            self.sync_inspector_inputs();
            self.outline_begin_edit_activity(&new_id, tx);
        }
    }

    pub(super) fn outline_delete_step(&mut self, step_id: &str, tx: &mut Tx) {
        let ids = HashSet::from([step_id.to_owned()]);
        self.apply_edit_and_sync(|f| remove_items(f, &ids), Some(tx));
    }

    pub(in crate::editor) fn outline_swap_steps(&mut self, a: &str, b: &str, tx: &mut Tx) {
        let sa = a.to_owned();
        let sb = b.to_owned();
        self.apply_edit_and_sync(|f| swap_steps(f, &sa, &sb), Some(tx));
    }

    #[allow(clippy::unused_self)]
    pub(in crate::editor) fn outline_hit_swap_target(
        &self,
        _win: [f32; 2],
        _exclude_step_id: &str,
    ) -> Option<String> {
        None
    }
}
