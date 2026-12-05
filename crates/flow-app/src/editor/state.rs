//! Explicit finite state machines for editor interaction, `AutoConnect` hover, and async file open.
//!
//! All transitions here are pure and independent of GPUI so their invariants match
//! `specs/EditorStateMachine.tla` directly.

use std::collections::{HashMap, HashSet};

use flow_core::{End, Flow, Point, Rect, Side, StepKind};

use crate::canvas_geom::ResizeHandle;

/// Mutually exclusive editor interaction mode.
///
/// Putting `InlineEditing` inside the same enum as pointer interactions prevents
/// simultaneous inline text editing and canvas dragging, and removes separate boolean
/// flags such as `cancelling_inline`.
#[derive(Debug, Clone, Default)]
pub(super) enum EditorMode {
    #[default]
    Idle,
    InlineEditing {
        step_id: String,
    },
    Panning {
        last_screen: Point,
    },
    DraggingSteps {
        start_world: Point,
        initial_positions: HashMap<String, Point>,
        live_positions: HashMap<String, Point>,
        moved: bool,
    },
    ResizingStep {
        step_id: String,
        handle: ResizeHandle,
        start_rect: Rect,
        live_rect: Rect,
    },
    ConnectingLine {
        from: End,
        cursor_world: Point,
    },
    ReconnectingLine {
        line_id: String,
        moving_from: bool,
        fixed_end: End,
        cursor_world: Point,
    },
    DraggingBend {
        line_id: String,
        segment: usize,
        vertical: bool,
        base_path: Vec<Point>,
        live_path: Vec<Point>,
    },
    MarqueeSelect {
        start_world: Point,
        current_world: Point,
        additive: bool,
    },
    DraggingPaletteShape {
        kind: StepKind,
        start_screen: Point,
        cursor_world: Option<Point>,
        dragged: bool,
    },
    DraggingMinimap,
}

impl EditorMode {
    pub(super) fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub(super) fn is_editing(&self) -> bool {
        matches!(self, Self::InlineEditing { .. })
    }

    pub(super) fn editing_step_id(&self) -> Option<&str> {
        match self {
            Self::InlineEditing { step_id } => Some(step_id.as_str()),
            _ => None,
        }
    }

    /// Take the active `InlineEditing` target and transition back to `Idle`.
    pub(super) fn take_inline_editing(&mut self) -> Option<String> {
        if matches!(self, Self::InlineEditing { .. }) {
            let prev = std::mem::replace(self, Self::Idle);
            if let Self::InlineEditing { step_id } = prev {
                return Some(step_id);
            }
        }
        None
    }

    /// Reconcile the active mode against the current flow's valid step and line IDs.
    ///
    /// Returns `true` if the mode had to be reset to `Idle` because a referenced target
    /// no longer exists.
    pub(super) fn reconcile(
        &mut self,
        valid_steps: &HashSet<&str>,
        valid_lines: &HashSet<&str>,
    ) -> bool {
        let still_valid = match self {
            Self::Idle
            | Self::Panning { .. }
            | Self::MarqueeSelect { .. }
            | Self::DraggingPaletteShape { .. }
            | Self::DraggingMinimap => true,
            Self::InlineEditing { step_id } | Self::ResizingStep { step_id, .. } => {
                valid_steps.contains(step_id.as_str())
            }
            Self::DraggingSteps {
                initial_positions, ..
            } => initial_positions
                .keys()
                .all(|id| valid_steps.contains(id.as_str())),
            Self::ConnectingLine { from, .. } => valid_steps.contains(from.step.as_str()),
            Self::ReconnectingLine {
                line_id, fixed_end, ..
            } => {
                valid_lines.contains(line_id.as_str())
                    && valid_steps.contains(fixed_end.step.as_str())
            }
            Self::DraggingBend { line_id, .. } => valid_lines.contains(line_id.as_str()),
        };

        if still_valid {
            false
        } else {
            *self = Self::Idle;
            true
        }
    }
}

/// Explicit `AutoConnect` hover and grace-period state machine.
///
/// Timers carry a monotonic token rather than a wall-clock `Instant` deadline, so stale
/// timer completions are ignored structurally.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum HoverState {
    #[default]
    Hidden,
    OnStep {
        step_id: String,
    },
    OnArrow {
        step_id: String,
        side: Side,
    },
    GraceHiding {
        step_id: String,
        side: Option<Side>,
        token: u64,
    },
}

impl HoverState {
    pub(super) fn step_id(&self) -> Option<&str> {
        match self {
            Self::Hidden => None,
            Self::OnStep { step_id }
            | Self::OnArrow { step_id, .. }
            | Self::GraceHiding { step_id, .. } => Some(step_id.as_str()),
        }
    }

    pub(super) fn arrow(&self) -> Option<(&str, Side)> {
        match self {
            Self::OnArrow { step_id, side }
            | Self::GraceHiding {
                step_id,
                side: Some(side),
                ..
            } => Some((step_id.as_str(), *side)),
            Self::Hidden | Self::OnStep { .. } | Self::GraceHiding { side: None, .. } => None,
        }
    }

    /// Transition to hovering directly over `step_id`. Returns `true` if the visible hover changed.
    pub(super) fn enter_step(&mut self, step_id: String) -> bool {
        let next = Self::OnStep { step_id };
        if *self == next {
            false
        } else {
            *self = next;
            true
        }
    }

    /// Transition to hovering an `AutoConnect` arrow or its 4-shape menu.
    pub(super) fn enter_arrow(&mut self, step_id: String, side: Side) -> bool {
        let next = Self::OnArrow { step_id, side };
        if *self == next {
            false
        } else {
            *self = next;
            true
        }
    }

    /// Pointer left the hovered step and its arrows: start grace hiding if not already waiting.
    ///
    /// Returns `Some(token)` when a new grace timer must be scheduled.
    pub(super) fn begin_grace_hide(&mut self, next_token: &mut u64) -> Option<u64> {
        match self {
            Self::OnStep { step_id } => {
                *next_token = next_token.wrapping_add(1);
                let token = *next_token;
                let step_id = std::mem::take(step_id);
                *self = Self::GraceHiding {
                    step_id,
                    side: None,
                    token,
                };
                Some(token)
            }
            Self::OnArrow { step_id, side } => {
                *next_token = next_token.wrapping_add(1);
                let token = *next_token;
                let step_id = std::mem::take(step_id);
                let side = *side;
                *self = Self::GraceHiding {
                    step_id,
                    side: Some(side),
                    token,
                };
                Some(token)
            }
            Self::Hidden | Self::GraceHiding { .. } => None,
        }
    }

    /// Handle completion of a grace-hide timer. Ignores stale tokens.
    pub(super) fn finish_grace_hide(&mut self, token: u64) -> bool {
        if matches!(self, Self::GraceHiding { token: active, .. } if *active == token) {
            *self = Self::Hidden;
            true
        } else {
            false
        }
    }

    pub(super) fn clear(&mut self) -> bool {
        if matches!(self, Self::Hidden) {
            false
        } else {
            *self = Self::Hidden;
            true
        }
    }

    /// Clear hover if the referenced step no longer exists in the flow.
    pub(super) fn reconcile(&mut self, valid_steps: &HashSet<&str>) -> bool {
        if let Some(id) = self.step_id()
            && !valid_steps.contains(id)
        {
            *self = Self::Hidden;
            return true;
        }
        false
    }
}

/// Async file-open state machine that guards against stale completions overwriting newer edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum OpenFileState {
    #[default]
    Idle,
    Pending {
        request_id: u64,
        doc_gen: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenCompletion {
    Accept,
    StaleDocChanged,
    Superseded,
}

impl OpenFileState {
    /// Start a new async open request bound to the current `doc_gen`.
    pub(super) fn begin(&mut self, next_request_id: &mut u64, doc_gen: u64) -> u64 {
        *next_request_id = next_request_id.wrapping_add(1);
        let request_id = *next_request_id;
        *self = Self::Pending {
            request_id,
            doc_gen,
        };
        request_id
    }

    /// Evaluate whether an async open result for `request_id` may replace the current document.
    pub(super) fn resolve_loaded(
        &mut self,
        request_id: u64,
        current_doc_gen: u64,
    ) -> OpenCompletion {
        match *self {
            Self::Pending {
                request_id: active_id,
                doc_gen: expected_gen,
            } if active_id == request_id => {
                *self = Self::Idle;
                if expected_gen == current_doc_gen {
                    OpenCompletion::Accept
                } else {
                    OpenCompletion::StaleDocChanged
                }
            }
            Self::Idle | Self::Pending { .. } => OpenCompletion::Superseded,
        }
    }

    /// Mark an open request finished when the dialog was cancelled or failed.
    ///
    /// Returns `true` if this request was the active one.
    pub(super) fn finish_if_current(&mut self, request_id: u64) -> bool {
        if matches!(*self, Self::Pending { request_id: active_id, .. } if active_id == request_id) {
            *self = Self::Idle;
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct StatusMessage {
    pub text: String,
    pub is_error: bool,
}

/// Active Visio-style ribbon tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum RibbonTab {
    #[default]
    Home,
    Insert,
    Design,
    View,
}

impl RibbonTab {
    pub(super) const ALL: [Self; 4] = [Self::Home, Self::Insert, Self::Design, Self::View];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Insert => "Insert",
            Self::Design => "Design",
            Self::View => "View",
        }
    }
}

/// Explicit visibility state for collapsible Visio side panes (Shapes / Properties).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaneVisibility {
    Expanded,
    Collapsed,
}

impl PaneVisibility {
    pub(super) const fn is_expanded(self) -> bool {
        matches!(self, Self::Expanded)
    }

    pub(super) fn toggle(&mut self) {
        *self = match *self {
            Self::Expanded => Self::Collapsed,
            Self::Collapsed => Self::Expanded,
        };
    }
}

/// Verify the editor state-machine invariants modeled in `specs/EditorStateMachine.tla`.
pub(super) fn check_editor_invariants(
    flow: &Flow,
    selection: &HashSet<String>,
    mode: &EditorMode,
    hover: &HoverState,
) -> Result<(), String> {
    let valid_steps: HashSet<&str> = flow.steps.iter().map(|s| s.id.as_str()).collect();
    let valid_lines: HashSet<&str> = flow.lines.iter().map(|l| l.id.as_str()).collect();

    for id in selection {
        if !valid_steps.contains(id.as_str()) && !valid_lines.contains(id.as_str()) {
            return Err(format!(
                "SelectionExistsInFlow violated: selected id \"{id}\" missing from flow"
            ));
        }
    }

    match mode {
        EditorMode::Idle
        | EditorMode::Panning { .. }
        | EditorMode::MarqueeSelect { .. }
        | EditorMode::DraggingPaletteShape { .. }
        | EditorMode::DraggingMinimap => {}
        EditorMode::InlineEditing { step_id } | EditorMode::ResizingStep { step_id, .. } => {
            if !valid_steps.contains(step_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: step \"{step_id}\" missing from flow"
                ));
            }
        }
        EditorMode::DraggingSteps {
            initial_positions, ..
        } => {
            for id in initial_positions.keys() {
                if !valid_steps.contains(id.as_str()) {
                    return Err(format!(
                        "ModeTargetExistsInFlow violated: dragged step \"{id}\" missing from flow"
                    ));
                }
            }
        }
        EditorMode::ConnectingLine { from, .. } => {
            if !valid_steps.contains(from.step.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: source step \"{}\" missing from flow",
                    from.step
                ));
            }
        }
        EditorMode::ReconnectingLine {
            line_id, fixed_end, ..
        } => {
            if !valid_lines.contains(line_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: reconnecting line \"{line_id}\" missing from flow"
                ));
            }
            if !valid_steps.contains(fixed_end.step.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: fixed step \"{}\" missing from flow",
                    fixed_end.step
                ));
            }
        }
        EditorMode::DraggingBend { line_id, .. } => {
            if !valid_lines.contains(line_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: bend line \"{line_id}\" missing from flow"
                ));
            }
        }
    }

    if let Some(step_id) = hover.step_id()
        && !valid_steps.contains(step_id)
    {
        return Err(format!(
            "HoverTargetExistsInFlow violated: hovered step \"{step_id}\" missing from flow"
        ));
    }
    if let HoverState::GraceHiding { token, .. } = hover
        && *token == 0
    {
        return Err("HoverConsistency violated: GraceHiding token must be > 0".to_owned());
    }

    Ok(())
}

/// Reconcile selection, editor mode, and hover state against the current `Flow`.
///
/// Returns `true` if `InlineEditing` was cancelled because its step was removed.
pub(super) fn reconcile_editor_state(
    flow: &Flow,
    selection: &mut HashSet<String>,
    mode: &mut EditorMode,
    hover: &mut HoverState,
) -> bool {
    let valid_steps: HashSet<&str> = flow.steps.iter().map(|s| s.id.as_str()).collect();
    let valid_lines: HashSet<&str> = flow.lines.iter().map(|l| l.id.as_str()).collect();

    selection.retain(|id| valid_steps.contains(id.as_str()) || valid_lines.contains(id.as_str()));
    let was_editing = mode.is_editing();
    let mode_reset = mode.reconcile(&valid_steps, &valid_lines);
    hover.reconcile(&valid_steps);

    debug_assert!(
        check_editor_invariants(flow, selection, mode, hover).is_ok(),
        "Editor state invariant violated after reconcile: {:?}",
        check_editor_invariants(flow, selection, mode, hover)
    );

    was_editing && mode_reset
}
