//! Pure debounced background draft-autosave state machine fenced by monotonic [`Token`]s.
//!
//! Ensures edits never block the UI thread on synchronous disk writes or directory scans,
//! coalesces rapid edits into one background save, and ignores stale timer/write completions.

use simpul_kernel::{Effects, Seq, Token};

/// Explicit lifecycle state for background draft persistence (`specs/DocumentIo.tla`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::editor) enum DraftAutosaveState {
    #[default]
    Idle,
    /// Waiting for the debounce timer to fire before spawning a background write.
    Debouncing { token: Token, doc_gen: u64 },
    /// One background disk write is in flight for `doc_gen`.
    Writing { token: Token, doc_gen: u64 },
    /// A write is in flight, and newer edits arrived that require one follow-up debounce.
    WritingDirty { token: Token, doc_gen: u64 },
}

/// Input events for [`DraftAutosaveState::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum DraftAutosaveEvent {
    MarkDirty { doc_gen: u64 },
    DebounceExpired { token: Token, current_doc_gen: u64 },
    WriteFinished { token: Token, current_doc_gen: u64 },
    Cancel,
}

/// Effects emitted by [`DraftAutosaveState::step`] for the UI host to carry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum DraftAutosaveEffect {
    ScheduleDebounce(Token),
    PersistNow(Token),
}

impl DraftAutosaveState {
    /// Returns `true` when unsaved draft edits have not finished persisting to disk.
    pub(in crate::editor) const fn has_pending_work(self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub(in crate::editor) fn step(
        &mut self,
        seq: &mut Seq,
        event: DraftAutosaveEvent,
    ) -> Effects<DraftAutosaveEffect> {
        match event {
            DraftAutosaveEvent::MarkDirty { doc_gen } => match *self {
                Self::Idle | Self::Debouncing { .. } => {
                    let token = seq.issue();
                    *self = Self::Debouncing { token, doc_gen };
                    Effects::one(DraftAutosaveEffect::ScheduleDebounce(token))
                }
                Self::Writing {
                    token,
                    doc_gen: active_gen,
                }
                | Self::WritingDirty {
                    token,
                    doc_gen: active_gen,
                } => {
                    *self = Self::WritingDirty {
                        token,
                        doc_gen: active_gen,
                    };
                    Effects::none()
                }
            },
            DraftAutosaveEvent::DebounceExpired {
                token,
                current_doc_gen,
            } => match *self {
                Self::Debouncing {
                    token: active,
                    doc_gen,
                } if active == token => {
                    if doc_gen == current_doc_gen {
                        let write_token = seq.issue();
                        *self = Self::Writing {
                            token: write_token,
                            doc_gen,
                        };
                        Effects::one(DraftAutosaveEffect::PersistNow(write_token))
                    } else {
                        *self = Self::Idle;
                        Effects::none()
                    }
                }
                Self::Idle
                | Self::Debouncing { .. }
                | Self::Writing { .. }
                | Self::WritingDirty { .. } => Effects::none(),
            },
            DraftAutosaveEvent::WriteFinished {
                token,
                current_doc_gen,
            } => match *self {
                Self::Writing { token: active, .. } if active == token => {
                    *self = Self::Idle;
                    Effects::none()
                }
                Self::WritingDirty { token: active, .. } if active == token => {
                    let next_token = seq.issue();
                    *self = Self::Debouncing {
                        token: next_token,
                        doc_gen: current_doc_gen,
                    };
                    Effects::one(DraftAutosaveEffect::ScheduleDebounce(next_token))
                }
                Self::Idle
                | Self::Debouncing { .. }
                | Self::Writing { .. }
                | Self::WritingDirty { .. } => Effects::none(),
            },
            DraftAutosaveEvent::Cancel => {
                *self = Self::Idle;
                Effects::none()
            }
        }
    }
}
