//! Async file open/save state machines and per-window chrome state.
//!
//! All async transitions here are fenced by monotonic [`Token`] values and `doc_gen`
//! matching `specs/DocumentIo.tla` and `specs/EditorStateMachine.tla`.

use std::collections::HashSet;
use std::path::PathBuf;

use flow_core::{DraftMeta, FlowClipboard, Point, Side};
use simpul_kernel::{Effects, Seq, Slot, Token};

/// Static typed slot for per-window UI chrome and panel visibility state.
pub(in crate::editor) static CHROME_SLOT: Slot<ChromeState> = Slot::new();

/// Static typed slot for the canvas right-click context menu.
pub(in crate::editor) static CONTEXT_MENU_SLOT: Slot<ContextMenuState> = Slot::new();

/// Static typed slot for the fuzzy command palette overlay.
pub(in crate::editor) static COMMAND_PALETTE_SLOT: Slot<CommandPaletteState> = Slot::new();

/// Static typed slot for the in-app flowchart clipboard.
pub(in crate::editor) static CLIPBOARD_SLOT: Slot<Option<FlowClipboard>> = Slot::new();

/// Static typed slot for persisted draft library metadata and active draft ID.
pub(in crate::editor) static DRAFT_SLOT: Slot<DraftLibraryState> = Slot::new();

/// Explicit page view mode for the bottom page strip (full canvas vs single split print page).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::editor) enum PageViewMode {
    #[default]
    All,
    Page(usize),
}

impl PageViewMode {
    /// Clamp `Page(idx)` when the flowchart shrinks to fewer pages, returning to `All` on 1 page.
    pub(in crate::editor) fn reconcile(&mut self, page_count: usize) {
        if page_count <= 1 {
            *self = Self::All;
        } else if let Self::Page(idx) = *self
            && idx >= page_count
        {
            *self = Self::Page(page_count - 1);
        }
    }
}

/// Selected header element when editing Title or Code formatting in the top ribbon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum HeaderSelection {
    Title,
    Code,
}

/// Horizontal spacing corridor on the canvas: leftmost margin, gap after `col`, or rightmost margin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum HorizontalGap {
    LeftMargin,
    Column(u16),
    RightMargin,
}

/// Highlighted gap corridor hovered on the canvas for direct drag-to-resize spacing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) enum HoveredGap {
    Horizontal(HorizontalGap),
    Row {
        lane_id: String,
        track: u16,
        is_lane_bottom: bool,
    },
}

/// Connection point under the idle pointer. It is the only glue point shown outside a connect drag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) struct HoveredPort {
    pub step_id: String,
    pub side: Side,
    pub anchor: Option<u16>,
}

/// Entity targeted by the canvas right-click context menu.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::editor) enum ContextMenuTarget {
    Step(String),
    StepDocument(String),
    Line(String),
    Lane {
        lane_id: String,
        index: usize,
    },
    Logo,
    /// Header title or code text.
    Header(HeaderSelection),
    PageBreak {
        col: u16,
    },
    SheetTab {
        index: usize,
    },
    Empty {
        world_pt: Point,
    },
}

/// Explicit state machine for the floating canvas right-click context menu.
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::editor) enum ContextMenuState {
    #[default]
    Closed,
    Open {
        screen_pos: Point,
        target: ContextMenuTarget,
    },
}

impl ContextMenuState {
    pub(in crate::editor) fn is_open(&self) -> bool {
        matches!(self, Self::Open { .. })
    }

    pub(in crate::editor) fn close(&mut self) {
        *self = Self::Closed;
    }

    /// Close the menu if its target entity was removed from the flow.
    pub(in crate::editor) fn reconcile(
        &mut self,
        valid_lanes: &HashSet<&str>,
        valid_steps: &HashSet<&str>,
        valid_lines: &HashSet<&str>,
    ) {
        let valid = match self {
            Self::Closed
            | Self::Open {
                target:
                    ContextMenuTarget::Empty { .. }
                    | ContextMenuTarget::Logo
                    | ContextMenuTarget::Header(_)
                    | ContextMenuTarget::PageBreak { .. }
                    | ContextMenuTarget::SheetTab { .. },
                ..
            } => true,
            Self::Open {
                target: ContextMenuTarget::Step(id) | ContextMenuTarget::StepDocument(id),
                ..
            } => valid_steps.contains(id.as_str()),
            Self::Open {
                target: ContextMenuTarget::Line(id),
                ..
            } => valid_lines.contains(id.as_str()),
            Self::Open {
                target: ContextMenuTarget::Lane { lane_id, .. },
                ..
            } => valid_lanes.contains(lane_id.as_str()),
        };
        if !valid {
            *self = Self::Closed;
        }
    }
}

/// Explicit state machine for the `CommandRegistry`-backed command palette overlay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::editor) enum CommandPaletteState {
    #[default]
    Closed,
    Open {
        selected_index: usize,
    },
}

impl CommandPaletteState {
    pub(in crate::editor) const fn is_open(self) -> bool {
        matches!(self, Self::Open { .. })
    }
}

/// Cached local draft library state stored in `StateSlots`.
#[derive(Debug, Clone, Default)]
pub(in crate::editor) struct DraftLibraryState {
    pub active_draft_id: Option<String>,
    pub drafts: Vec<DraftMeta>,
}

/// Decoupled UI chrome state stored in `FlowchartEditor`'s [`simpul_kernel::StateSlots`].
#[derive(Debug, Clone, Default)]
pub(in crate::editor) struct ChromeState {
    pub show_minimap: bool,
    pub show_grid: bool,
    pub toolbar_menu: ToolbarMenu,
    pub page_view: PageViewMode,
    pub selected_header: Option<HeaderSelection>,
    pub selected_document: Option<String>,
    pub hovered_gap: Option<HoveredGap>,
    pub hovered_logo: bool,
    pub hovered_port: Option<HoveredPort>,
    /// World point of the last idle pointer position over the canvas (paste target).
    pub pointer_world: Option<Point>,
    pub status: Option<StatusMessage>,
}

impl ChromeState {
    /// Clear auxiliary canvas selections (header fields and attached document callouts).
    pub(in crate::editor) fn clear_aux_selections(&mut self) {
        self.selected_header = None;
        self.selected_document = None;
    }

    /// Clear `selected_document` if the owning step no longer carries a document callout
    /// or if another selection target became active.
    pub(in crate::editor) fn reconcile_document_selection(
        &mut self,
        flow: &flow_core::Flow,
        has_other_selection: bool,
    ) {
        if has_other_selection || self.selected_header.is_some() {
            self.selected_document = None;
            return;
        }
        if let Some(step_id) = self.selected_document.as_deref() {
            let valid = flow
                .steps
                .iter()
                .any(|s| s.id == step_id && s.kind.allows_document() && s.document.is_some());
            if !valid {
                self.selected_document = None;
            }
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
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::editor) enum SaveFileState {
    #[default]
    Idle,
    Pending {
        request_id: Token,
        doc_gen: u64,
        after_save: Option<DiscardIntent>,
    },
}

/// Input events for [`SaveFileState::step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) enum SaveEvent {
    Begin {
        doc_gen: u64,
        after_save: Option<DiscardIntent>,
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) enum SaveEffect {
    PromptForPath(Token),
    AttachCurrentFile { after_save: Option<DiscardIntent> },
}

impl SaveFileState {
    pub(in crate::editor) fn step(
        &mut self,
        seq: &mut Seq,
        event: SaveEvent,
    ) -> Effects<SaveEffect> {
        match event {
            SaveEvent::Begin {
                doc_gen,
                after_save,
            } => {
                let request_id = seq.issue();
                *self = Self::Pending {
                    request_id,
                    doc_gen,
                    after_save,
                };
                Effects::one(SaveEffect::PromptForPath(request_id))
            }
            SaveEvent::Saved {
                request_id,
                current_doc_gen,
            } => match std::mem::take(self) {
                Self::Pending {
                    request_id: active_id,
                    doc_gen: expected_gen,
                    after_save,
                } if active_id == request_id => {
                    if expected_gen == current_doc_gen {
                        Effects::one(SaveEffect::AttachCurrentFile { after_save })
                    } else {
                        Effects::none()
                    }
                }
                other => {
                    *self = other;
                    Effects::none()
                }
            },
            SaveEvent::Finished { request_id } => {
                if matches!(self, Self::Pending { request_id: active_id, .. } if *active_id == request_id)
                {
                    *self = Self::Idle;
                }
                Effects::none()
            }
        }
    }
}

/// Destructive document transition that requires confirmation when unsaved edits exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) enum DiscardIntent {
    NewFlow,
    OpenFlow,
    OpenPath(PathBuf),
    CloseWindow,
}

/// Explicit state machine preventing re-entrant desktop confirmation prompts and fencing
/// async prompt answers by monotonic [`Token`] and `doc_gen` (`specs/DocumentIo.tla`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::editor) enum DiscardPromptState {
    #[default]
    Idle,
    Prompting {
        request_id: Token,
        doc_gen: u64,
        intent: DiscardIntent,
    },
    /// Armed right before programmatic window close so `on_window_should_close` allows closing.
    AllowClose,
}

/// Input events for [`DiscardPromptState::step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) enum DiscardEvent {
    Request {
        intent: DiscardIntent,
        doc_gen: u64,
        is_dirty: bool,
    },
    ConfirmDiscard {
        request_id: Token,
        current_doc_gen: u64,
    },
    ConfirmSaveAndProceed {
        request_id: Token,
        current_doc_gen: u64,
    },
    Cancel {
        request_id: Token,
    },
}

/// Effects emitted by [`DiscardPromptState::step`] for the UI host to carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) enum DiscardEffect {
    ShowPrompt {
        request_id: Token,
        intent: DiscardIntent,
    },
    Proceed(DiscardIntent),
    SaveThenProceed(DiscardIntent),
}

impl DiscardPromptState {
    pub(in crate::editor) const fn allows_close(&self) -> bool {
        matches!(self, Self::AllowClose)
    }

    pub(in crate::editor) fn mark_allow_close(&mut self) {
        *self = Self::AllowClose;
    }

    pub(in crate::editor) fn step(
        &mut self,
        seq: &mut Seq,
        event: DiscardEvent,
    ) -> Effects<DiscardEffect> {
        match event {
            DiscardEvent::Request {
                intent,
                doc_gen,
                is_dirty,
            } => match self {
                Self::Idle if !is_dirty => {
                    if intent == DiscardIntent::CloseWindow {
                        *self = Self::AllowClose;
                    }
                    Effects::one(DiscardEffect::Proceed(intent))
                }
                Self::Idle => {
                    let request_id = seq.issue();
                    *self = Self::Prompting {
                        request_id,
                        doc_gen,
                        intent: intent.clone(),
                    };
                    Effects::one(DiscardEffect::ShowPrompt { request_id, intent })
                }
                Self::Prompting { .. } | Self::AllowClose => Effects::none(),
            },
            DiscardEvent::ConfirmDiscard {
                request_id,
                current_doc_gen,
            } => match std::mem::take(self) {
                Self::Prompting {
                    request_id: active_id,
                    doc_gen: expected_gen,
                    intent,
                } if active_id == request_id => {
                    if expected_gen == current_doc_gen {
                        *self = if intent == DiscardIntent::CloseWindow {
                            Self::AllowClose
                        } else {
                            Self::Idle
                        };
                        Effects::one(DiscardEffect::Proceed(intent))
                    } else {
                        *self = Self::Idle;
                        Effects::none()
                    }
                }
                other => {
                    *self = other;
                    Effects::none()
                }
            },
            DiscardEvent::ConfirmSaveAndProceed {
                request_id,
                current_doc_gen,
            } => match std::mem::take(self) {
                Self::Prompting {
                    request_id: active_id,
                    doc_gen: expected_gen,
                    intent,
                } if active_id == request_id => {
                    *self = Self::Idle;
                    if expected_gen == current_doc_gen {
                        Effects::one(DiscardEffect::SaveThenProceed(intent))
                    } else {
                        Effects::none()
                    }
                }
                other => {
                    *self = other;
                    Effects::none()
                }
            },
            DiscardEvent::Cancel { request_id } => {
                if matches!(
                    self,
                    Self::Prompting {
                        request_id: active_id,
                        ..
                    } if *active_id == request_id
                ) {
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

/// Explicit state of the top ribbon dropdown popovers (mutually exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::editor) enum ToolbarMenu {
    #[default]
    Closed,
    Export,
    FontFamily,
    FontSize,
    ConnectorPorts,
}

impl ToolbarMenu {
    pub(in crate::editor) fn toggle(&mut self, target: Self) {
        *self = if *self == target {
            Self::Closed
        } else {
            target
        };
    }

    pub(in crate::editor) fn toggle_export(&mut self) {
        self.toggle(Self::Export);
    }
}
