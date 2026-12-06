//! Async file open/save state machines and per-window chrome state.
//!
//! All async transitions here are fenced by monotonic [`Token`] values and `doc_gen`
//! matching `specs/DocumentIo.tla` and `specs/EditorStateMachine.tla`.

use simpul_kernel::{Effects, Seq, Slot, Token};

/// Static typed slot for per-window UI chrome and panel visibility state.
pub(in crate::editor) static CHROME_SLOT: Slot<ChromeState> = Slot::new();

/// Decoupled UI chrome state stored in `FlowchartEditor`'s [`simpul_kernel::StateSlots`].
#[derive(Debug, Clone)]
pub(in crate::editor) struct ChromeState {
    pub show_minimap: bool,
    pub show_grid: bool,
    pub toolbar_menu: ToolbarMenu,
    pub shapes_pane: PaneVisibility,
    pub properties_pane: PaneVisibility,
    pub status: Option<StatusMessage>,
}

impl Default for ChromeState {
    fn default() -> Self {
        Self {
            show_minimap: false,
            show_grid: false,
            toolbar_menu: ToolbarMenu::Closed,
            shapes_pane: PaneVisibility::Collapsed,
            properties_pane: PaneVisibility::Collapsed,
            status: Some(StatusMessage {
                text: "Drag shapes to insert columns or rows, or hover any shape for AutoConnect."
                    .to_owned(),
                is_error: false,
            }),
        }
    }
}

/// Async file-open state machine that guards against stale completions overwriting newer edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::editor) enum OpenFileState {
    #[default]
    Idle,
    Pending {
        request_id: Token,
        doc_gen: u64,
    },
}

/// Input events for [`OpenFileState::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum OpenEvent {
    Begin {
        doc_gen: u64,
    },
    Loaded {
        request_id: Token,
        current_doc_gen: u64,
    },
    Cancelled {
        request_id: Token,
    },
    Failed {
        request_id: Token,
    },
}

/// Effects emitted by [`OpenFileState::step`] for the UI host to carry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum OpenEffect {
    PromptForPath(Token),
    AcceptLoaded,
    NotifyStaleDoc,
    SurfaceFailure,
}

impl OpenFileState {
    /// Pure transition for async file-open requests fenced by monotonic [`Token`]s.
    pub(in crate::editor) fn step(
        &mut self,
        seq: &mut Seq,
        event: OpenEvent,
    ) -> Effects<OpenEffect> {
        match event {
            OpenEvent::Begin { doc_gen } => {
                let request_id = seq.issue();
                *self = Self::Pending {
                    request_id,
                    doc_gen,
                };
                Effects::one(OpenEffect::PromptForPath(request_id))
            }
            OpenEvent::Loaded {
                request_id,
                current_doc_gen,
            } => match *self {
                Self::Pending {
                    request_id: active_id,
                    doc_gen: expected_gen,
                } if active_id == request_id => {
                    *self = Self::Idle;
                    if expected_gen == current_doc_gen {
                        Effects::one(OpenEffect::AcceptLoaded)
                    } else {
                        Effects::one(OpenEffect::NotifyStaleDoc)
                    }
                }
                Self::Idle | Self::Pending { .. } => Effects::none(),
            },
            OpenEvent::Cancelled { request_id } => {
                if matches!(*self, Self::Pending { request_id: active_id, .. } if active_id == request_id)
                {
                    *self = Self::Idle;
                }
                Effects::none()
            }
            OpenEvent::Failed { request_id } => {
                if matches!(*self, Self::Pending { request_id: active_id, .. } if active_id == request_id)
                {
                    *self = Self::Idle;
                    Effects::one(OpenEffect::SurfaceFailure)
                } else {
                    Effects::none()
                }
            }
        }
    }
}

/// Async Save As state machine fenced by `(Token, doc_gen)` so a stale Save As completion
/// never attaches an old document's path to a newer document (`specs/DocumentIo.tla`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::editor) enum SaveFileState {
    #[default]
    Idle,
    Pending {
        request_id: Token,
        doc_gen: u64,
    },
}

/// Input events for [`SaveFileState::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum SaveEvent {
    Begin {
        doc_gen: u64,
    },
    Saved {
        request_id: Token,
        current_doc_gen: u64,
    },
    Finished {
        request_id: Token,
    },
}

/// Effects emitted by [`SaveFileState::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum SaveEffect {
    PromptForPath(Token),
    AttachCurrentFile,
}

impl SaveFileState {
    pub(in crate::editor) fn step(
        &mut self,
        seq: &mut Seq,
        event: SaveEvent,
    ) -> Effects<SaveEffect> {
        match event {
            SaveEvent::Begin { doc_gen } => {
                let request_id = seq.issue();
                *self = Self::Pending {
                    request_id,
                    doc_gen,
                };
                Effects::one(SaveEffect::PromptForPath(request_id))
            }
            SaveEvent::Saved {
                request_id,
                current_doc_gen,
            } => match *self {
                Self::Pending {
                    request_id: active_id,
                    doc_gen: expected_gen,
                } if active_id == request_id => {
                    *self = Self::Idle;
                    if expected_gen == current_doc_gen {
                        Effects::one(SaveEffect::AttachCurrentFile)
                    } else {
                        Effects::none()
                    }
                }
                Self::Idle | Self::Pending { .. } => Effects::none(),
            },
            SaveEvent::Finished { request_id } => {
                if matches!(*self, Self::Pending { request_id: active_id, .. } if active_id == request_id)
                {
                    *self = Self::Idle;
                }
                Effects::none()
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(in crate::editor) struct StatusMessage {
    pub text: String,
    pub is_error: bool,
}

/// Explicit state of the top toolbar dropdown menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::editor) enum ToolbarMenu {
    #[default]
    Closed,
    Export,
}

impl ToolbarMenu {
    pub(in crate::editor) fn toggle_export(&mut self) {
        *self = match *self {
            Self::Closed => Self::Export,
            Self::Export => Self::Closed,
        };
    }
}

/// Explicit visibility state for collapsible Visio side panes (Shapes / Properties).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum PaneVisibility {
    Expanded,
    Collapsed,
}

impl PaneVisibility {
    pub(in crate::editor) const fn is_expanded(self) -> bool {
        matches!(self, Self::Expanded)
    }

    pub(in crate::editor) fn toggle(&mut self) {
        *self = match *self {
            Self::Expanded => Self::Collapsed,
            Self::Collapsed => Self::Expanded,
        };
    }
}
