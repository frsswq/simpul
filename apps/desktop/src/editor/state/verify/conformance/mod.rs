//! Conformance trace recorders for `simpul-desktop` TLA+ specifications:
//! - `specs/DraftAutosave.tla`
//! - `specs/DocumentIo.tla`
//! - `specs/EditorStateMachine.tla`
//! - `specs/WorkbookSheets.tla`
//!
//! Each recorder executes real desktop state machines (`DraftAutosaveState`, `OpenFileState`,
//! `SaveFileState`, `DiscardPromptState`, `EditorMode`, `HoverState`, `reconcile_editor_state`,
//! and `Workbook` sheet transitions) and writes JSON Lines observations validated by
//! `everystate conform`.

mod doc_io;
mod editor;
mod sheets;

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufWriter, Write as _};
use std::path::Path;

use simpul_kernel::{Seq, Token};

use crate::editor::state::{DraftAutosaveEffect, DraftAutosaveEvent, DraftAutosaveState};

/// Emit conformance traces for all `simpul-desktop` TLA+ specs into `traces_dir`.
pub(super) fn write_desktop_traces(traces_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(traces_dir)
        .map_err(|e| format!("failed creating traces dir {}: {e}", traces_dir.display()))?;
    record_draft_autosave(&traces_dir.join("DraftAutosave.jsonl"))?;
    doc_io::record_document_io(&traces_dir.join("DocumentIo.jsonl"))?;
    editor::record_editor_state_machine(&traces_dir.join("EditorStateMachine.jsonl"))?;
    sheets::record_workbook_sheets(&traces_dir.join("WorkbookSheets.jsonl"))?;
    Ok(())
}

pub(super) struct JsonlTrace {
    writer: BufWriter<File>,
}

impl JsonlTrace {
    pub(super) fn create(path: &Path) -> Result<Self, String> {
        let file = File::create(path)
            .map_err(|e| format!("failed creating trace {}: {e}", path.display()))?;
        Ok(Self {
            writer: BufWriter::new(file),
        })
    }

    pub(super) fn init(&mut self, state_json: &str) -> Result<(), String> {
        writeln!(self.writer, "{{\"state\":{state_json}}}")
            .map_err(|e| format!("failed writing init observation: {e}"))
    }

    /// Record a step naming a constant-quantified TLA+ action (plus optional params JSON array).
    pub(super) fn action(
        &mut self,
        name: &str,
        params_json: Option<&str>,
        state_json: &str,
    ) -> Result<(), String> {
        if let Some(params) = params_json {
            writeln!(
                self.writer,
                "{{\"action\":\"{name}\",\"params\":{params},\"state\":{state_json}}}"
            )
        } else {
            writeln!(
                self.writer,
                "{{\"action\":\"{name}\",\"state\":{state_json}}}"
            )
        }
        .map_err(|e| format!("failed writing action '{name}': {e}"))
    }

    /// Record a step for a state-set-quantified TLA+ action (such as `\E p \in pending*`).
    ///
    /// Omits `"action"` so `everystate conform` matches the transition against `Next` while
    /// still checking every single variable and forbidding stuttering.
    pub(super) fn next_step(&mut self, label: &str, state_json: &str) -> Result<(), String> {
        writeln!(
            self.writer,
            "{{\"label\":\"{label}\",\"state\":{state_json}}}"
        )
        .map_err(|e| format!("failed writing step '{label}': {e}"))
    }

    pub(super) fn finish(mut self) -> Result<(), String> {
        self.writer
            .flush()
            .map_err(|e| format!("failed flushing trace: {e}"))
    }
}

pub(super) fn fmt_pairs(items: &[(Token, u64)]) -> String {
    let mut sorted: Vec<(u64, u64)> = items.iter().map(|(t, g)| (t.get(), *g)).collect();
    sorted.sort_unstable();
    let mut out = String::from("[");
    for (idx, (t, g)) in sorted.into_iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "[{t},{g}]");
    }
    out.push(']');
    out
}

fn draft_state_json(
    doc_gen: u64,
    state: DraftAutosaveState,
    seq: Seq,
    pending_timers: &[(Token, u64)],
    pending_writes: &[(Token, u64)],
    stale_write_started: bool,
    stale_write_finished: bool,
) -> String {
    let (state_name, active_token, active_gen) = match state {
        DraftAutosaveState::Idle => ("idle", 0, 0),
        DraftAutosaveState::Debouncing { token, doc_gen } => ("debouncing", token.get(), doc_gen),
        DraftAutosaveState::Writing { token, doc_gen } => ("writing", token.get(), doc_gen),
        DraftAutosaveState::WritingDirty { token, doc_gen } => {
            ("writing_dirty", token.get(), doc_gen)
        }
    };
    let next_token = seq.current().map_or(0, Token::get);
    let timers = fmt_pairs(pending_timers);
    let writes = fmt_pairs(pending_writes);
    format!(
        "{{\"docGen\":{doc_gen},\"state\":\"{state_name}\",\"activeToken\":{active_token},\"activeGen\":{active_gen},\"nextToken\":{next_token},\"pendingTimers\":{timers},\"pendingWrites\":{writes},\"staleWriteStarted\":{stale_write_started},\"staleWriteFinished\":{stale_write_finished}}}"
    )
}

fn record_draft_autosave(path: &Path) -> Result<(), String> {
    let mut trace = JsonlTrace::create(path)?;
    let mut doc_gen = 0u64;
    let mut state = DraftAutosaveState::Idle;
    let mut seq = Seq::default();
    let mut pending_timers: Vec<(Token, u64)> = Vec::new();
    let mut pending_writes: Vec<(Token, u64)> = Vec::new();
    let mut stale_write_started = false;
    let stale_write_finished = false;

    trace.init(&draft_state_json(
        doc_gen,
        state,
        seq,
        &pending_timers,
        &pending_writes,
        stale_write_started,
        stale_write_finished,
    ))?;

    let mark_dirty = |trace: &mut JsonlTrace,
                      doc_gen: &mut u64,
                      state: &mut DraftAutosaveState,
                      seq: &mut Seq,
                      pending_timers: &mut Vec<(Token, u64)>,
                      pending_writes: &[(Token, u64)],
                      stale_started: bool|
     -> Result<(), String> {
        *doc_gen += 1;
        let effects = state.step(seq, DraftAutosaveEvent::MarkDirty { doc_gen: *doc_gen });
        for eff in effects {
            if let DraftAutosaveEffect::ScheduleDebounce(tok) = eff {
                pending_timers.push((tok, *doc_gen));
            }
        }
        trace.action(
            "EditAndMarkDirty",
            None,
            &draft_state_json(
                *doc_gen,
                *state,
                *seq,
                pending_timers,
                pending_writes,
                stale_started,
                stale_write_finished,
            ),
        )
    };

    let fire_timer = |trace: &mut JsonlTrace,
                      idx: usize,
                      doc_gen: u64,
                      state: &mut DraftAutosaveState,
                      seq: &mut Seq,
                      pending_timers: &mut Vec<(Token, u64)>,
                      pending_writes: &mut Vec<(Token, u64)>,
                      stale_started: &mut bool|
     -> Result<(), String> {
        let (tok, cap_gen) = pending_timers.remove(idx);
        let effects = state.step(
            seq,
            DraftAutosaveEvent::DebounceExpired {
                token: tok,
                current_doc_gen: doc_gen,
            },
        );
        for eff in effects {
            if let DraftAutosaveEffect::PersistNow(wtok) = eff {
                if cap_gen < doc_gen {
                    *stale_started = true;
                }
                pending_writes.push((wtok, cap_gen));
            }
        }
        trace.next_step(
            "DebounceExpires",
            &draft_state_json(
                doc_gen,
                *state,
                *seq,
                pending_timers,
                pending_writes,
                *stale_started,
                stale_write_finished,
            ),
        )
    };

    let finish_write = |trace: &mut JsonlTrace,
                        idx: usize,
                        doc_gen: u64,
                        state: &mut DraftAutosaveState,
                        seq: &mut Seq,
                        pending_timers: &mut Vec<(Token, u64)>,
                        pending_writes: &mut Vec<(Token, u64)>,
                        stale_started: bool|
     -> Result<(), String> {
        let (tok, _) = pending_writes.remove(idx);
        let effects = state.step(
            seq,
            DraftAutosaveEvent::WriteFinished {
                token: tok,
                current_doc_gen: doc_gen,
            },
        );
        for eff in effects {
            if let DraftAutosaveEffect::ScheduleDebounce(ntok) = eff {
                pending_timers.push((ntok, doc_gen));
            }
        }
        trace.next_step(
            "WriteFinishes",
            &draft_state_json(
                doc_gen,
                *state,
                *seq,
                pending_timers,
                pending_writes,
                stale_started,
                stale_write_finished,
            ),
        )
    };

    let cancel = |trace: &mut JsonlTrace,
                  doc_gen: &mut u64,
                  state: &mut DraftAutosaveState,
                  seq: &mut Seq,
                  pending_timers: &[(Token, u64)],
                  pending_writes: &[(Token, u64)],
                  stale_started: bool|
     -> Result<(), String> {
        *doc_gen += 1;
        let _ = state.step(seq, DraftAutosaveEvent::Cancel);
        trace.action(
            "CancelAutosave",
            None,
            &draft_state_json(
                *doc_gen,
                *state,
                *seq,
                pending_timers,
                pending_writes,
                stale_started,
                stale_write_finished,
            ),
        )
    };

    // 1. Rapid edits coalesce in Debouncing; stale timer fires and is ignored; active timer starts Writing.
    mark_dirty(
        &mut trace,
        &mut doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &pending_writes,
        stale_write_started,
    )?;
    mark_dirty(
        &mut trace,
        &mut doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &pending_writes,
        stale_write_started,
    )?;
    // Fire stale timer (index 0) -> ignored.
    fire_timer(
        &mut trace,
        0,
        doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &mut pending_writes,
        &mut stale_write_started,
    )?;
    // Fire active timer (index 0) -> Writing.
    fire_timer(
        &mut trace,
        0,
        doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &mut pending_writes,
        &mut stale_write_started,
    )?;

    // 2. Edits arrive while Writing -> WritingDirty -> WriteFinishes schedules follow-up debounce.
    mark_dirty(
        &mut trace,
        &mut doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &pending_writes,
        stale_write_started,
    )?;
    mark_dirty(
        &mut trace,
        &mut doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &pending_writes,
        stale_write_started,
    )?;
    finish_write(
        &mut trace,
        0,
        doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &mut pending_writes,
        stale_write_started,
    )?;

    // 3. Follow-up debounce starts a clean write and finishes back to Idle.
    fire_timer(
        &mut trace,
        0,
        doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &mut pending_writes,
        &mut stale_write_started,
    )?;
    finish_write(
        &mut trace,
        0,
        doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &mut pending_writes,
        stale_write_started,
    )?;

    // 4. CancelAutosave from Debouncing and from Writing; stale timer/write completions ignored.
    mark_dirty(
        &mut trace,
        &mut doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &pending_writes,
        stale_write_started,
    )?;
    cancel(
        &mut trace,
        &mut doc_gen,
        &mut state,
        &mut seq,
        &pending_timers,
        &pending_writes,
        stale_write_started,
    )?;
    fire_timer(
        &mut trace,
        0,
        doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &mut pending_writes,
        &mut stale_write_started,
    )?;

    mark_dirty(
        &mut trace,
        &mut doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &pending_writes,
        stale_write_started,
    )?;
    fire_timer(
        &mut trace,
        0,
        doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &mut pending_writes,
        &mut stale_write_started,
    )?;
    cancel(
        &mut trace,
        &mut doc_gen,
        &mut state,
        &mut seq,
        &pending_timers,
        &pending_writes,
        stale_write_started,
    )?;
    finish_write(
        &mut trace,
        0,
        doc_gen,
        &mut state,
        &mut seq,
        &mut pending_timers,
        &mut pending_writes,
        stale_write_started,
    )?;

    trace.finish()
}
