//! Generative property checks for async document I/O and debounced draft-autosave state machines.

use std::path::PathBuf;

use simpul_kernel::{Seq, Token};

use super::{Rng, check};
use crate::editor::state::{
    DiscardEffect, DiscardEvent, DiscardIntent, DiscardPromptState, DraftAutosaveEffect,
    DraftAutosaveEvent, DraftAutosaveState, OpenEffect, OpenEvent, OpenFileState, SaveEffect,
    SaveEvent, SaveFileState,
};

/// Historical Bug H8 (`12d17ce`): stale async open completions must never overwrite newer docs.
pub(super) fn prop_open_file_fencing(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..200 {
        let mut state = OpenFileState::Idle;
        let mut seq = Seq::default();
        let mut doc_gen = 0u64;
        let mut latest_req: Option<Token> = None;
        let mut pending: Vec<(Token, u64)> = Vec::new();

        for step_idx in 0..40 {
            match rng.usize(5) {
                0 => {
                    doc_gen += 1;
                }
                1 => {
                    let effects = state.step(&mut seq, OpenEvent::Begin { doc_gen });
                    for eff in effects {
                        if let OpenEffect::PromptForPath(tok) = eff {
                            latest_req = Some(tok);
                            pending.push((tok, doc_gen));
                        }
                    }
                }
                2 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, captured_gen) = pending.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        OpenEvent::Loaded {
                            request_id: req,
                            current_doc_gen: doc_gen,
                        },
                    );
                    let accepted = effects
                        .into_iter()
                        .any(|e| matches!(e, OpenEffect::AcceptLoaded));
                    if accepted {
                        check(
                            Some(req) == latest_req && captured_gen == doc_gen,
                            format!(
                                "trial {trial} step {step_idx}: stale async open accepted (req={req:?}, latest={latest_req:?}, gen={captured_gen} vs {doc_gen})"
                            ),
                        )?;
                        doc_gen += 1;
                    }
                }
                3 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, _) = pending.swap_remove(idx);
                    let _ = state.step(&mut seq, OpenEvent::Cancelled { request_id: req });
                }
                _ if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, _) = pending.swap_remove(idx);
                    let _ = state.step(&mut seq, OpenEvent::Failed { request_id: req });
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Counterexample I-26 (`DocumentIo.tla`): stale async Save As (including Save-then-Proceed)
/// must never hijack `current_file` or fire a stale continuation.
pub(super) fn prop_save_file_fencing(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..200 {
        let mut state = SaveFileState::Idle;
        let mut seq = Seq::default();
        let mut doc_id = 1u64;
        let mut doc_gen = 0u64;
        let mut current_file_doc: Option<u64> = None;
        let mut latest_req: Option<Token> = None;
        let mut pending: Vec<(Token, u64, u64, Option<DiscardIntent>)> = Vec::new();

        for step_idx in 0..40 {
            match rng.usize(5) {
                0 => {
                    doc_gen += 1;
                }
                1 => {
                    doc_id += 1;
                    doc_gen += 1;
                    current_file_doc = None;
                }
                2 => {
                    let after_save = rng.bool().then_some(DiscardIntent::NewFlow);
                    let effects = state.step(
                        &mut seq,
                        SaveEvent::Begin {
                            doc_gen,
                            after_save: after_save.clone(),
                        },
                    );
                    for eff in effects {
                        if let SaveEffect::PromptForPath(tok) = eff {
                            latest_req = Some(tok);
                            pending.push((tok, doc_gen, doc_id, after_save.clone()));
                        }
                    }
                }
                3 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, captured_gen, captured_doc, captured_after) =
                        pending.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        SaveEvent::Saved {
                            request_id: req,
                            current_doc_gen: doc_gen,
                        },
                    );
                    for eff in effects {
                        if let SaveEffect::AttachCurrentFile { after_save } = eff {
                            check(
                                Some(req) == latest_req
                                    && captured_gen == doc_gen
                                    && captured_doc == doc_id
                                    && after_save == captured_after,
                                format!(
                                    "trial {trial} step {step_idx}: stale Save As hijacked current_file or after_save!"
                                ),
                            )?;
                            if after_save.is_some() {
                                doc_id += 1;
                                doc_gen += 1;
                                current_file_doc = None;
                            } else {
                                current_file_doc = Some(captured_doc);
                            }
                        }
                    }
                }
                _ if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, _, _, _) = pending.swap_remove(idx);
                    let _ = state.step(&mut seq, SaveEvent::Finished { request_id: req });
                }
                _ => {}
            }
            if let Some(owner) = current_file_doc {
                check(
                    owner == doc_id,
                    format!("trial {trial} step {step_idx}: current_file owner mismatch"),
                )?;
            }
        }
    }
    Ok(())
}

/// `DiscardPromptState` prevents re-entrant GPUI prompts, fences async prompt answers by
/// `(Token, doc_gen)`, and arms `AllowClose` when closing cleanly or after confirmation.
pub(super) fn prop_discard_prompt_fencing(rng: &mut Rng) -> Result<(), String> {
    let intents = [
        DiscardIntent::NewFlow,
        DiscardIntent::OpenFlow,
        DiscardIntent::OpenPath(PathBuf::from("dropped.vsdx")),
        DiscardIntent::OpenDraft("draft-1".to_owned()),
        DiscardIntent::CreateNewDraft,
        DiscardIntent::CloseWindow,
    ];
    for trial in 0..200 {
        let mut state = DiscardPromptState::Idle;
        let mut seq = Seq::default();
        let mut doc_gen: u64 = 0;
        let mut pending: Vec<(Token, u64, DiscardIntent)> = Vec::new();
        let mut latest_req: Option<Token> = None;

        for step_idx in 0..40 {
            match rng.usize(5) {
                0 => {
                    let intent = intents[rng.usize(intents.len())].clone();
                    let is_dirty = rng.bool();
                    let was_prompting = matches!(state, DiscardPromptState::Prompting { .. });
                    let was_allow = state.allows_close();
                    let emitted: Vec<DiscardEffect> = state
                        .step(
                            &mut seq,
                            DiscardEvent::Request {
                                intent: intent.clone(),
                                doc_gen,
                                is_dirty,
                            },
                        )
                        .into_iter()
                        .collect();
                    if was_prompting || was_allow {
                        check(
                            emitted.is_empty(),
                            format!(
                                "trial {trial} step {step_idx}: re-entrant or post-close prompt emitted effect"
                            ),
                        )?;
                    } else if !is_dirty {
                        check(
                            emitted == [DiscardEffect::Proceed(intent.clone())],
                            "clean discard request did not proceed immediately",
                        )?;
                        check(
                            state.allows_close() == (intent == DiscardIntent::CloseWindow),
                            "clean CloseWindow did not arm AllowClose",
                        )?;
                        if intent == DiscardIntent::CloseWindow {
                            break;
                        }
                    } else {
                        check(emitted.len() == 1, "dirty request must emit ShowPrompt")?;
                        if let DiscardEffect::ShowPrompt {
                            request_id,
                            intent: shown,
                        } = emitted[0].clone()
                        {
                            check(shown == intent, "ShowPrompt intent mismatch")?;
                            if let Some(prev) = latest_req {
                                check(request_id > prev, "discard prompt tokens not monotonic")?;
                            }
                            latest_req = Some(request_id);
                            pending.push((request_id, doc_gen, intent));
                        } else {
                            return Err("dirty request emitted non-ShowPrompt effect".to_owned());
                        }
                    }
                }
                1 => {
                    doc_gen = doc_gen.wrapping_add(1);
                }
                2 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, cap_gen, intent) = pending.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        DiscardEvent::ConfirmDiscard {
                            request_id: req,
                            current_doc_gen: doc_gen,
                        },
                    );
                    for eff in effects {
                        check(
                            eff == DiscardEffect::Proceed(intent.clone())
                                && latest_req == Some(req)
                                && cap_gen == doc_gen,
                            format!(
                                "trial {trial} step {step_idx}: stale ConfirmDiscard proceeded"
                            ),
                        )?;
                    }
                    if state.allows_close() {
                        break;
                    }
                }
                3 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, cap_gen, intent) = pending.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        DiscardEvent::ConfirmSaveAndProceed {
                            request_id: req,
                            current_doc_gen: doc_gen,
                        },
                    );
                    for eff in effects {
                        check(
                            eff == DiscardEffect::SaveThenProceed(intent.clone())
                                && latest_req == Some(req)
                                && cap_gen == doc_gen,
                            format!(
                                "trial {trial} step {step_idx}: stale ConfirmSaveAndProceed fired"
                            ),
                        )?;
                    }
                }
                4 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, _, _) = pending.swap_remove(idx);
                    let effects = state.step(&mut seq, DiscardEvent::Cancel { request_id: req });
                    check(effects.is_empty(), "Cancel must emit no effects")?;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// `DraftAutosaveState` guarantees at most one write in flight, ignores stale timers/completions,
/// and coalesces edits arriving during an active write into one follow-up debounce.
pub(super) fn prop_draft_autosave_fencing(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..200 {
        let mut state = DraftAutosaveState::Idle;
        let mut seq = Seq::default();
        let mut doc_gen = 0u64;
        let mut timers: Vec<(Token, u64)> = Vec::new();
        let mut writes: Vec<(Token, u64)> = Vec::new();

        for step_idx in 0..45 {
            match rng.usize(4) {
                0 => {
                    doc_gen += 1;
                    let effects = state.step(&mut seq, DraftAutosaveEvent::MarkDirty { doc_gen });
                    for eff in effects {
                        if let DraftAutosaveEffect::ScheduleDebounce(tok) = eff {
                            timers.push((tok, doc_gen));
                        } else {
                            return Err("MarkDirty emitted unexpected PersistNow".to_owned());
                        }
                    }
                    check(
                        state.has_pending_work(),
                        format!("trial {trial} step {step_idx}: MarkDirty left autosave idle"),
                    )?;
                }
                1 if !timers.is_empty() => {
                    let idx = rng.usize(timers.len());
                    let (tok, cap_gen) = timers.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        DraftAutosaveEvent::DebounceExpired {
                            token: tok,
                            current_doc_gen: doc_gen,
                        },
                    );
                    for eff in effects {
                        if let DraftAutosaveEffect::PersistNow(wtok) = eff {
                            check(
                                cap_gen == doc_gen,
                                format!(
                                    "trial {trial} step {step_idx}: stale debounce started write"
                                ),
                            )?;
                            writes.push((wtok, doc_gen));
                        }
                    }
                }
                2 if !writes.is_empty() => {
                    let idx = rng.usize(writes.len());
                    let (tok, _) = writes.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        DraftAutosaveEvent::WriteFinished {
                            token: tok,
                            current_doc_gen: doc_gen,
                        },
                    );
                    for eff in effects {
                        if let DraftAutosaveEffect::ScheduleDebounce(ntok) = eff {
                            timers.push((ntok, doc_gen));
                        }
                    }
                }
                _ => {
                    doc_gen += 1;
                    let effects = state.step(&mut seq, DraftAutosaveEvent::Cancel);
                    check(effects.is_empty(), "Cancel must emit no effects")?;
                    check(
                        !state.has_pending_work(),
                        "Cancel must leave DraftAutosaveState idle",
                    )?;
                }
            }
        }
    }
    Ok(())
}
