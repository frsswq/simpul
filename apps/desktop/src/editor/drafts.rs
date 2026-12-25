//! Debounced background local draft persistence, startup restore, deduplication, and pruning.
//!
//! All timer and background-write transitions are driven by [`DraftAutosaveState`] so edits
//! never block the UI thread on synchronous `fsync` or full-directory JSON rescans.

use flow_core::{DraftMeta, DraftStore, MAX_DRAFTS};
use rune::Tx;
use simpul_kernel::Token;

use super::FlowchartEditor;
use super::state::{DRAFT_SLOT, DraftAutosaveEffect, DraftAutosaveEvent};

/// Debounce delay (seconds) before persisting edits to local autosave on a background thread.
const DRAFT_AUTOSAVE_DEBOUNCE_SECS: f64 = 0.800;

/// Completion message sent from a background draft-write thread back to the UI poll loop.
pub(super) struct DraftWriteReply {
    pub token: Token,
    pub saved: Option<DraftMeta>,
    pub pruned_ids: Vec<String>,
}

impl FlowchartEditor {
    fn resolve_or_allocate_draft_id(&mut self) -> String {
        let current_file = self.current_file.clone();
        self.slots.update(&DRAFT_SLOT, |state| {
            if let Some(ref existing) = state.active_draft_id {
                return existing.clone();
            }
            if let Some(ref path) = current_file
                && let Some(matched) = DraftStore::find_draft_id_for_path(&state.drafts, path)
            {
                state.active_draft_id = Some(matched.clone());
                return matched;
            }
            let next_id = DraftStore::next_draft_id(&state.drafts);
            state.active_draft_id = Some(next_id.clone());
            next_id
        })
    }

    /// Cancel any pending debounced draft write (called when switching documents).
    pub(super) fn cancel_draft_autosave(&mut self) {
        self.pending_draft_debounce = None;
        let _ = self
            .draft_autosave
            .step(&mut self.draft_autosave_seq, DraftAutosaveEvent::Cancel);
    }

    /// Schedule a debounced background draft save after an edit.
    pub(super) fn schedule_draft_autosave(&mut self, tx: Option<&mut Tx>) {
        if self.draft_store.is_none() {
            return;
        }
        let effects = self.draft_autosave.step(
            &mut self.draft_autosave_seq,
            DraftAutosaveEvent::MarkDirty {
                doc_gen: self.doc_gen,
            },
        );
        self.run_draft_autosave_effects(effects, tx);
    }

    pub(super) fn run_draft_autosave_effects(
        &mut self,
        effects: simpul_kernel::Effects<DraftAutosaveEffect>,
        mut tx: Option<&mut Tx>,
    ) {
        for effect in effects {
            match effect {
                DraftAutosaveEffect::ScheduleDebounce(token) => {
                    let now = tx.as_ref().map_or(self.last_clock, |t| t.clock());
                    let due = now + DRAFT_AUTOSAVE_DEBOUNCE_SECS;
                    self.pending_draft_debounce = Some((token, due));
                    if let Some(t) = tx.as_deref_mut() {
                        t.wake_at(due);
                    }
                }
                DraftAutosaveEffect::PersistNow(token) => {
                    self.spawn_background_draft_write(token);
                }
            }
        }
    }

    fn spawn_background_draft_write(&mut self, token: Token) {
        let Some(store) = self.draft_store.clone() else {
            return;
        };
        let draft_id = self.resolve_or_allocate_draft_id();
        let workbook = self.workbook();
        let file_path = self.current_file.clone();
        let now_secs = (self.wall_clock_secs)();
        let should_prune = self
            .slots
            .get(&DRAFT_SLOT)
            .is_some_and(|st| st.drafts.len() >= MAX_DRAFTS);
        let reply_tx = self.draft_reply_tx.clone();
        let waker = self.waker.clone();

        std::thread::spawn(move || {
            let saved = store
                .save_workbook_draft(&draft_id, &workbook, file_path.as_deref(), now_secs)
                .ok();
            let pruned_ids = if saved.is_some() && should_prune {
                store.prune_excess(MAX_DRAFTS).unwrap_or_default()
            } else {
                Vec::new()
            };
            let _ = reply_tx.send(DraftWriteReply {
                token,
                saved,
                pruned_ids,
            });
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Drain pending draft debounce timers and background write replies on each `poll`.
    pub(super) fn poll_draft_autosave(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some((token, due)) = self.pending_draft_debounce {
            if clock >= due {
                self.pending_draft_debounce = None;
                let effects = self.draft_autosave.step(
                    &mut self.draft_autosave_seq,
                    DraftAutosaveEvent::DebounceExpired {
                        token,
                        current_doc_gen: self.doc_gen,
                    },
                );
                self.run_draft_autosave_effects(effects, Some(tx));
                changed = true;
            } else {
                tx.wake_at(due);
            }
        }

        while let Ok(reply) = self.draft_reply_rx.try_recv() {
            if let Some(meta) = reply.saved {
                self.slots.update(&DRAFT_SLOT, |state| {
                    DraftStore::upsert_meta(&mut state.drafts, meta);
                    if !reply.pruned_ids.is_empty() {
                        state.drafts.retain(|d| !reply.pruned_ids.contains(&d.id));
                    }
                });
            }
            let next_effects = self.draft_autosave.step(
                &mut self.draft_autosave_seq,
                DraftAutosaveEvent::WriteFinished {
                    token: reply.token,
                    current_doc_gen: self.doc_gen,
                },
            );
            self.run_draft_autosave_effects(next_effects, Some(tx));
            changed = true;
        }
        changed
    }

    /// Synchronously persist the active draft when saving to disk or closing the window.
    pub(super) fn flush_active_draft_sync(&mut self) {
        self.cancel_draft_autosave();
        let Some(store) = self.draft_store.clone() else {
            return;
        };
        let draft_id = self.resolve_or_allocate_draft_id();
        let workbook = self.workbook();
        let now_secs = (self.wall_clock_secs)();
        if let Ok(meta) =
            store.save_workbook_draft(&draft_id, &workbook, self.current_file.as_deref(), now_secs)
        {
            self.slots.update(&DRAFT_SLOT, |state| {
                DraftStore::upsert_meta(&mut state.drafts, meta);
            });
        }
    }
}
