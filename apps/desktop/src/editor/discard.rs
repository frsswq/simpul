//! Unsaved-changes confirmation prompts for `New`, `Open`, dropped files, and window close.
//!
//! All transitions flow through [`DiscardPromptState`] so stale answers cannot discard edits
//! made while the prompt was open, and the modal card works identically on every OS and headlessly.

use rune::{CloseResponse, Cursor, El, QuitResponse, Tx, col, el, row};
use simpul_kernel::Token;

use super::FlowchartEditor;
use super::state::{DiscardEffect, DiscardEvent, DiscardIntent};
use crate::theme::{
    BORDER, CARD, DESTRUCTIVE, FOREGROUND, HOVER, MUTED_FOREGROUND, OVERLAY_BACKDROP, PRIMARY,
    PRIMARY_FOREGROUND, PRIMARY_HOVER, RADIUS_MD, RADIUS_SM, SPACE_2, SPACE_3, TYPE_CONTROL,
    TYPE_LABEL, WEIGHT_MEDIUM, WEIGHT_SEMIBOLD, rgb, rgba, shadow_popover, typeset, typeset_with,
};

#[derive(Debug, Clone)]
pub(super) struct ActiveDiscardPrompt {
    pub request_id: Token,
    pub message: &'static str,
    pub detail: &'static str,
    pub save_label: &'static str,
}

impl FlowchartEditor {
    /// Window-close hook registered via `App::on_close_request`.
    pub(crate) fn handle_close_request(&mut self, tx: &mut Tx) -> CloseResponse {
        if self.discard_state.allows_close() || !self.is_dirty() {
            if self.draft_autosave.has_pending_work() {
                self.flush_active_draft_sync();
            }
            return CloseResponse::Close;
        }
        self.request_discard_or_proceed(DiscardIntent::CloseWindow, tx);
        CloseResponse::Defer
    }

    /// App-quit hook registered via `App::on_quit_request`.
    pub(crate) fn handle_quit_request(&mut self, tx: &mut Tx) -> QuitResponse {
        if self.discard_state.allows_close() || !self.is_dirty() {
            if self.draft_autosave.has_pending_work() {
                self.flush_active_draft_sync();
            }
            return QuitResponse::Quit;
        }
        self.request_discard_or_proceed(DiscardIntent::CloseWindow, tx);
        QuitResponse::Defer
    }

    pub(super) fn request_discard_or_proceed(&mut self, intent: DiscardIntent, tx: &mut Tx) {
        let is_dirty = self.is_dirty();
        let effects = self.discard_state.step(
            &mut self.discard_seq,
            DiscardEvent::Request {
                intent,
                doc_gen: self.doc_gen,
                is_dirty,
            },
        );
        self.run_discard_effects(effects, tx);
    }

    fn run_discard_effects(&mut self, effects: simpul_kernel::Effects<DiscardEffect>, tx: &mut Tx) {
        for effect in effects {
            match effect {
                DiscardEffect::Proceed(confirmed) => {
                    self.active_discard_prompt = None;
                    self.execute_discard_intent(confirmed, tx);
                }
                DiscardEffect::ShowPrompt { request_id, intent } => {
                    let has_file = self.current_file.is_some();
                    let detail = if has_file {
                        "Your current file has unsaved changes."
                    } else {
                        "Your edits are kept in local autosave, but have not been saved to a file yet."
                    };
                    let message = match intent {
                        DiscardIntent::NewFlow => "Start a new flowchart without saving?",
                        DiscardIntent::OpenFlow | DiscardIntent::OpenPath(_) => {
                            "Open another flowchart without saving?"
                        }
                        DiscardIntent::CloseWindow => "Close Simpul without saving?",
                    };
                    let save_label = if has_file { "Save" } else { "Save As..." };
                    self.active_discard_prompt = Some(ActiveDiscardPrompt {
                        request_id,
                        message,
                        detail,
                        save_label,
                    });
                }
                DiscardEffect::SaveThenProceed(confirmed) => {
                    self.active_discard_prompt = None;
                    self.save_then_execute_discard_intent(confirmed, tx);
                }
            }
        }
    }

    pub(super) fn answer_discard_prompt(&mut self, choice: usize, tx: &mut Tx) {
        let Some(prompt) = self.active_discard_prompt.take() else {
            return;
        };
        let event = match choice {
            0 => DiscardEvent::ConfirmSaveAndProceed {
                request_id: prompt.request_id,
                current_doc_gen: self.doc_gen,
            },
            1 => DiscardEvent::ConfirmDiscard {
                request_id: prompt.request_id,
                current_doc_gen: self.doc_gen,
            },
            _ => DiscardEvent::Cancel {
                request_id: prompt.request_id,
            },
        };
        let effects = self.discard_state.step(&mut self.discard_seq, event);
        self.run_discard_effects(effects, tx);
    }

    fn save_then_execute_discard_intent(&mut self, intent: DiscardIntent, tx: &mut Tx) {
        if self.current_file.is_none() {
            self.prompt_save_as_then(Some(intent), tx);
            return;
        }
        if !self.save_to_current_file_sync(tx) {
            return;
        }
        if intent == DiscardIntent::CloseWindow {
            self.discard_state.mark_allow_close();
        }
        self.execute_discard_intent(intent, tx);
    }

    pub(super) fn execute_discard_intent(&mut self, intent: DiscardIntent, tx: &mut Tx) {
        match intent {
            DiscardIntent::NewFlow => self.execute_new_flow(tx),
            DiscardIntent::OpenFlow => self.begin_open_flow(tx),
            DiscardIntent::OpenPath(path) => self.execute_open_path(path, tx),
            DiscardIntent::CloseWindow => {
                if self.draft_autosave.has_pending_work() {
                    self.flush_active_draft_sync();
                }
                tx.quit();
            }
        }
    }

    /// Render the cross-platform unsaved-changes confirmation dialog card when open.
    pub(super) fn render_discard_modal(&self) -> Option<El> {
        let prompt = self.active_discard_prompt.as_ref()?;
        let save_btn = el()
            .key("discard-save")
            .h(30.0)
            .px(SPACE_3)
            .center()
            .radius(RADIUS_SM)
            .fill(rgb(PRIMARY))
            .hover(rgb(PRIMARY_HOVER))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut FlowchartEditor, tx: &mut Tx| s.answer_discard_prompt(0, tx))
            .child(typeset_with(
                TYPE_CONTROL,
                WEIGHT_MEDIUM,
                PRIMARY_FOREGROUND,
                prompt.save_label,
            ));
        let discard_btn = el()
            .key("discard-confirm")
            .h(30.0)
            .px(SPACE_3)
            .center()
            .radius(RADIUS_SM)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .hover(rgb(HOVER))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut FlowchartEditor, tx: &mut Tx| s.answer_discard_prompt(1, tx))
            .child(typeset_with(
                TYPE_CONTROL,
                WEIGHT_MEDIUM,
                DESTRUCTIVE,
                "Discard Changes",
            ));
        let cancel_btn = el()
            .key("discard-cancel")
            .h(30.0)
            .px(SPACE_3)
            .center()
            .radius(RADIUS_SM)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .hover(rgb(HOVER))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut FlowchartEditor, tx: &mut Tx| s.answer_discard_prompt(2, tx))
            .child(typeset_with(
                TYPE_CONTROL,
                WEIGHT_MEDIUM,
                FOREGROUND,
                "Cancel",
            ));

        let card = col()
            .key("discard-dialog-card")
            .w(420.0)
            .padding(18.0)
            .gap(SPACE_2)
            .radius(RADIUS_MD)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .box_shadow(shadow_popover())
            .child(typeset_with(TYPE_CONTROL, WEIGHT_SEMIBOLD, FOREGROUND, prompt.message).wrap())
            .child(
                typeset(TYPE_LABEL, prompt.detail)
                    .color(rgb(MUTED_FOREGROUND))
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .pt(SPACE_2)
                    .gap(SPACE_2)
                    .justify_end()
                    .items_center()
                    .child(cancel_btn)
                    .child(discard_btn)
                    .child(save_btn),
            );

        Some(
            col()
                .key("discard-modal-backdrop")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .fill(rgba(OVERLAY_BACKDROP))
                .hit()
                .on_background_press(|s: &mut FlowchartEditor, tx: &mut Tx| {
                    s.answer_discard_prompt(2, tx);
                })
                .child(card),
        )
    }
}
