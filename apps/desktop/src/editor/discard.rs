//! Unsaved-changes confirmation prompts for `New`, `Open`, and window close.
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
    /// Returns `true` immediately when the document has no unsaved edits (or after the user
    /// confirmed closing); otherwise opens an unsaved-changes prompt and blocks immediate close.
    pub(crate) fn handle_window_should_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.discard_state.allows_close() || !self.is_dirty() {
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
        let (message, detail) = match intent {
            DiscardIntent::NewFlow => (
                "Start a new flowchart without saving?",
                if has_file {
                    "Your current file has unsaved changes."
                } else {
                    "Your edits are kept in the Draft Library, but have not been saved to a file yet."
                },
            ),
            DiscardIntent::OpenFlow => (
                "Open another flowchart without saving?",
                if has_file {
                    "Your current file has unsaved changes."
                } else {
                    "Your edits are kept in the Draft Library, but have not been saved to a file yet."
                },
            ),
            DiscardIntent::CloseWindow => (
                "Close Simpul without saving?",
                if has_file {
                    "Your current file has unsaved changes."
                } else {
                    "Your edits are kept in the Draft Library, but have not been saved to a file yet."
                },
            ),
        };

        let rx = if has_file {
            window.prompt(
                PromptLevel::Warning,
                message,
                Some(detail),
                &["Save", "Discard Changes", "Cancel"],
                cx,
            )
        } else {
            window.prompt(
                PromptLevel::Warning,
                message,
                Some(detail),
                &["Discard Changes", "Cancel"],
                cx,
            )
        };

        cx.spawn_in(window, async move |weak, cx| {
            let answer = rx.await.ok();
            let _ = weak.update_in(cx, |this, window, cx| {
                let event = match (has_file, answer) {
                    (true, Some(0)) => DiscardEvent::ConfirmSaveAndProceed {
                        request_id,
                        current_doc_gen: this.doc_gen,
                    },
                    (true, Some(1)) | (false, Some(0)) => DiscardEvent::ConfirmDiscard {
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
        if !self.save_to_current_file_sync(cx) {
            return;
        }
        if intent == DiscardIntent::CloseWindow {
            self.discard_state.mark_allow_close();
        }
        self.execute_discard_intent(intent, window, cx);
    }

    fn execute_discard_intent(
        &mut self,
        intent: DiscardIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            DiscardIntent::NewFlow => self.execute_new_flow(window, cx),
            DiscardIntent::OpenFlow => self.begin_open_flow(cx),
            DiscardIntent::CloseWindow => window.remove_window(),
        }
    }
}
