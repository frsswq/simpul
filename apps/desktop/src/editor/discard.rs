//! Unsaved-changes confirmation prompts for `New`, `Open`, dropped files, draft switches,
//! and window close.
//!
//! All transitions flow through [`DiscardPromptState`] so prompts never re-enter GPUI and
//! stale answers cannot discard edits made while the prompt was open.

use gpui::{Context, PromptLevel, Window};
use simpul_kernel::Token;

use super::FlowchartEditor;
use super::state::{DiscardEffect, DiscardEvent, DiscardIntent};

impl FlowchartEditor {
    /// Window-close hook registered via `Window::on_window_should_close`.
    ///
    /// Flushes any pending debounced draft before allowing close when clean (or after
    /// confirmation); otherwise opens an unsaved-changes prompt and blocks immediate close.
    pub(crate) fn handle_window_should_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.discard_state.allows_close() || !self.is_dirty() {
            if self.draft_autosave.has_pending_work() {
                self.flush_active_draft_sync();
            }
            return true;
        }
        self.request_discard_or_proceed(DiscardIntent::CloseWindow, window, cx);
        false
    }

    pub(super) fn request_discard_or_proceed(
        &mut self,
        intent: DiscardIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_dirty = self.is_dirty();
        let effects = self.discard_state.step(
            &mut self.discard_seq,
            DiscardEvent::Request {
                intent,
                doc_gen: self.doc_gen,
                is_dirty,
            },
        );
        for effect in effects {
            match effect {
                DiscardEffect::Proceed(confirmed) => {
                    self.execute_discard_intent(confirmed, window, cx);
                }
                DiscardEffect::ShowPrompt { request_id, intent } => {
                    self.spawn_discard_prompt(request_id, intent, window, cx);
                }
                DiscardEffect::SaveThenProceed(confirmed) => {
                    self.save_then_execute_discard_intent(confirmed, window, cx);
                }
            }
        }
    }

    fn spawn_discard_prompt(
        &mut self,
        request_id: Token,
        intent: DiscardIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_file = self.current_file.is_some();
        let detail = if has_file {
            "Your current file has unsaved changes."
        } else {
            "Your edits are kept in the Draft Library, but have not been saved to a file yet."
        };
        let message = match intent {
            DiscardIntent::NewFlow | DiscardIntent::CreateNewDraft => {
                "Start a new flowchart without saving?"
            }
            DiscardIntent::OpenFlow | DiscardIntent::OpenPath(_) => {
                "Open another flowchart without saving?"
            }
            DiscardIntent::OpenDraft(_) => "Switch to another draft without saving?",
            DiscardIntent::CloseWindow => "Close Simpul without saving?",
        };
        let save_label = if has_file { "Save" } else { "Save As..." };

        let rx = window.prompt(
            PromptLevel::Warning,
            message,
            Some(detail),
            &[save_label, "Discard Changes", "Cancel"],
            cx,
        );

        cx.spawn_in(window, async move |weak, cx| {
            let answer = rx.await.ok();
            let _ = weak.update_in(cx, |this, window, cx| {
                let event = match answer {
                    Some(0) => DiscardEvent::ConfirmSaveAndProceed {
                        request_id,
                        current_doc_gen: this.doc_gen,
                    },
                    Some(1) => DiscardEvent::ConfirmDiscard {
                        request_id,
                        current_doc_gen: this.doc_gen,
                    },
                    _ => DiscardEvent::Cancel { request_id },
                };
                let effects = this.discard_state.step(&mut this.discard_seq, event);
                for effect in effects {
                    match effect {
                        DiscardEffect::Proceed(confirmed) => {
                            this.execute_discard_intent(confirmed, window, cx);
                        }
                        DiscardEffect::SaveThenProceed(confirmed) => {
                            this.save_then_execute_discard_intent(confirmed, window, cx);
                        }
                        DiscardEffect::ShowPrompt { .. } => {}
                    }
                }
            });
        })
        .detach();
    }

    fn save_then_execute_discard_intent(
        &mut self,
        intent: DiscardIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_file.is_none() {
            self.prompt_save_as_then(Some(intent), window, cx);
            return;
        }
        if !self.save_to_current_file_sync(cx) {
            return;
        }
        if intent == DiscardIntent::CloseWindow {
            self.discard_state.mark_allow_close();
        }
        self.execute_discard_intent(intent, window, cx);
    }

    pub(super) fn execute_discard_intent(
        &mut self,
        intent: DiscardIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            DiscardIntent::NewFlow => self.execute_new_flow(window, cx),
            DiscardIntent::OpenFlow => self.begin_open_flow(cx),
            DiscardIntent::OpenPath(path) => self.execute_open_path(path, window, cx),
            DiscardIntent::OpenDraft(id) => self.execute_open_draft_by_id(&id, window, cx),
            DiscardIntent::CreateNewDraft => self.execute_create_new_draft(window, cx),
            DiscardIntent::CloseWindow => {
                if self.draft_autosave.has_pending_work() {
                    self.flush_active_draft_sync();
                }
                window.remove_window();
            }
        }
    }
}
