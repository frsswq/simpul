//! Debounced background local draft persistence, startup restore, deduplication, and pruning.
//!
//! All timer and background-write transitions are driven by [`DraftAutosaveState`] so edits
//! never block the UI thread on synchronous `fsync` or full-directory JSON rescans.

use std::path::PathBuf;
use std::time::Duration;

use flow_core::{DraftStore, MAX_DRAFTS, Workbook, new_flow};
use gpui::{Context, Window};
use simpul_kernel::Token;

use super::FlowchartEditor;
use super::state::{DRAFT_SLOT, DraftAutosaveEffect, DraftAutosaveEvent};

/// Debounce delay before persisting edits to the local Draft Library on a background thread.
const DRAFT_AUTOSAVE_DEBOUNCE_MS: u64 = 800;

impl FlowchartEditor {
    /// Resolve (or allocate) the active draft ID for the current document, reusing an existing
    /// draft associated with `self.current_file` so reopening a file does not spawn duplicates.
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
        let _ = self
            .draft_autosave
            .step(&mut self.draft_autosave_seq, DraftAutosaveEvent::Cancel);
    }

    /// Schedule a debounced background draft save after an edit.
    pub(super) fn schedule_draft_autosave(&mut self, cx: &mut Context<Self>) {
        if self.draft_store.is_none() {
            return;
        }
        let effects = self.draft_autosave.step(
            &mut self.draft_autosave_seq,
            DraftAutosaveEvent::MarkDirty {
                doc_gen: self.doc_gen,
            },
        );
        self.run_draft_autosave_effects(effects, cx);
    }

    fn run_draft_autosave_effects(
        &mut self,
        effects: simpul_kernel::Effects<DraftAutosaveEffect>,
        cx: &mut Context<Self>,
    ) {
        for effect in effects {
            match effect {
                DraftAutosaveEffect::ScheduleDebounce(token) => {
                    cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(DRAFT_AUTOSAVE_DEBOUNCE_MS))
                            .await;
                        let _ = weak.update(cx, |this, cx| {
                            let next_effects = this.draft_autosave.step(
                                &mut this.draft_autosave_seq,
                                DraftAutosaveEvent::DebounceExpired {
                                    token,
                                    current_doc_gen: this.doc_gen,
                                },
                            );
                            this.run_draft_autosave_effects(next_effects, cx);
                        });
                    })
                    .detach();
                }
                DraftAutosaveEffect::PersistNow(token) => {
                    self.spawn_background_draft_write(token, cx);
                }
            }
        }
    }

    fn spawn_background_draft_write(&mut self, token: Token, cx: &mut Context<Self>) {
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

        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let saved = store.save_workbook_draft(
                        &draft_id,
                        &workbook,
                        file_path.as_deref(),
                        now_secs,
                    );
                    let pruned = if saved.is_ok() && should_prune {
                        store.prune_excess(MAX_DRAFTS).unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    (saved, pruned)
                })
                .await;

            let _ = weak.update(cx, |this, cx| {
                if let (Ok(meta), pruned_ids) = result {
                    this.slots.update(&DRAFT_SLOT, |state| {
                        DraftStore::upsert_meta(&mut state.drafts, meta);
                        if !pruned_ids.is_empty() {
                            state.drafts.retain(|d| !pruned_ids.contains(&d.id));
                        }
                    });
                }
                let next_effects = this.draft_autosave.step(
                    &mut this.draft_autosave_seq,
                    DraftAutosaveEvent::WriteFinished {
                        token,
                        current_doc_gen: this.doc_gen,
                    },
                );
                this.run_draft_autosave_effects(next_effects, cx);
            });
        })
        .detach();
    }

    /// Synchronously persist the active draft when saving to disk or closing the window,
    /// updating in-memory metadata without rescanning the entire drafts folder.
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

    pub(super) fn execute_open_draft_by_id(
        &mut self,
        draft_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.draft_store.clone() else {
            return;
        };
        match store.load_draft(draft_id) {
            Ok(record) => {
                let title = record.meta.title.clone();
                let id = record.meta.id.clone();
                let path = record.meta.file_path.clone().map(PathBuf::from);
                self.cancel_draft_autosave();
                self.close_popovers();
                self.slots.update(&DRAFT_SLOT, |state| {
                    state.active_draft_id = Some(id);
                });
                self.replace_workbook(record.into_workbook(), path, Some(window), cx);
                self.needs_initial_fit = true;
                self.sync_inspector_inputs(window, cx);
                self.set_status(format!("Opened draft \"{title}\"."), false, cx);
            }
            Err(err) => {
                self.set_status(format!("Could not load draft: {err}"), true, cx);
            }
        }
    }

    pub(super) fn execute_create_new_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_draft_autosave();
        self.close_popovers();
        let next_id = self.slots.update(&DRAFT_SLOT, |state| {
            let id = DraftStore::next_draft_id(&state.drafts);
            state.active_draft_id = Some(id.clone());
            id
        });
        let fresh = Workbook::from_single_flow(new_flow("sop"), Some("Page-1".to_owned()));
        self.replace_workbook(fresh, None, Some(window), cx);
        self.needs_initial_fit = true;
        self.focus_handle.focus(window, cx);
        self.sync_inspector_inputs(window, cx);
        let now_secs = (self.wall_clock_secs)();
        let workbook = self.workbook();
        if let Some(ref store) = self.draft_store
            && let Ok(meta) = store.save_workbook_draft(&next_id, &workbook, None, now_secs)
        {
            self.slots.update(&DRAFT_SLOT, |state| {
                DraftStore::upsert_meta(&mut state.drafts, meta);
            });
        }
        self.set_status("Created a new flowchart.", false, cx);
    }
}
