//! Explicit finite state machines for strict-grid editor interaction, `AutoConnect` hover,
//! and async file open.
//!
//! All transitions here are pure and independent of GPUI so their invariants match
//! `specs/EditorStateMachine.tla` directly.

use std::collections::HashSet;

use flow_core::{End, Flow, GridSlot, Point, Side, StepKind};
use simpul_kernel::{Effects, Seq, Slot, Token};

/// Static typed slot for per-window UI chrome and panel visibility state.
pub(super) static CHROME_SLOT: Slot<ChromeState> = Slot::new();

/// Decoupled UI chrome state stored in `FlowchartEditor`'s [`simpul_kernel::StateSlots`].
#[derive(Debug, Clone)]
pub(super) struct ChromeState {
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
            show_grid: true,
            toolbar_menu: ToolbarMenu::Closed,
            shapes_pane: PaneVisibility::Collapsed,
            properties_pane: PaneVisibility::Collapsed,
            status: Some(StatusMessage {
                text: "Click any grid cell or press Enter, D, Y/N, Shift+Arrows, or C to build."
                    .to_owned(),
                is_error: false,
            }),
        }
    }
}

/// Target entity currently being edited inline on the canvas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum InlineEditTarget {
    Step(String),
    Lane(String),
    Line(String),
}

/// Mutually exclusive strict-grid editor interaction mode.
///
/// Freeform step resizing, lane height resizing, and manual bend dragging are eliminated
/// structurally in favor of deterministic grid slots and automatic corridor routing.
#[derive(Debug, Clone, Default)]
pub(super) enum EditorMode {
    #[default]
    Idle,
    InlineEditing {
        target: InlineEditTarget,
    },
    Panning {
        last_screen: Point,
    },
    /// Dragging one or more selected steps to a discrete target grid slot (swaps on single-step drop).
    MovingSteps {
        anchor_id: String,
        step_ids: HashSet<String>,
        start_slot: GridSlot,
        target_slot: GridSlot,
        moved: bool,
    },
    ReorderingLane {
        lane_id: String,
        start_world_y: f64,
        target_index: usize,
        moved: bool,
    },
    /// Pointer-dragging a new connector from a step's port to a target step.
    ConnectingLine {
        from_step: String,
        from_side: Option<Side>,
        cursor_world: Point,
    },
    /// Keyboard-initiated connect mode (`C`): click any target step to glue a connector.
    ConnectingFromStep {
        from_step: String,
    },
    ReconnectingLine {
        line_id: String,
        moving_from: bool,
        fixed_end: End,
        cursor_world: Point,
    },
    MarqueeSelect {
        start_world: Point,
        current_world: Point,
        additive: bool,
    },
    DraggingPaletteShape {
        kind: StepKind,
        start_screen: Point,
        target_slot: Option<GridSlot>,
        cursor_world: Option<Point>,
        dragged: bool,
    },
    DraggingPaletteLane {
        start_screen: Point,
        cursor_world: Option<Point>,
        insert_index: Option<usize>,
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

    pub(super) fn editing_target(&self) -> Option<&InlineEditTarget> {
        match self {
            Self::InlineEditing { target } => Some(target),
            _ => None,
        }
    }

    pub(super) fn editing_step_id(&self) -> Option<&str> {
        match self {
            Self::InlineEditing {
                target: InlineEditTarget::Step(step_id),
            } => Some(step_id.as_str()),
            _ => None,
        }
    }

    pub(super) fn editing_lane_id(&self) -> Option<&str> {
        match self {
            Self::InlineEditing {
                target: InlineEditTarget::Lane(lane_id),
            } => Some(lane_id.as_str()),
            _ => None,
        }
    }

    /// Take the active `InlineEditing` target and transition back to `Idle`.
    pub(super) fn take_inline_editing(&mut self) -> Option<InlineEditTarget> {
        if matches!(self, Self::InlineEditing { .. }) {
            let prev = std::mem::replace(self, Self::Idle);
            if let Self::InlineEditing { target } = prev {
                return Some(target);
            }
        }
        None
    }

    /// Reconcile the active mode against the current flow's valid lane, step, and line IDs.
    ///
    /// Returns `true` if the mode had to be reset to `Idle` because a referenced target
    /// no longer exists.
    pub(super) fn reconcile(
        &mut self,
        valid_lanes: &HashSet<&str>,
        valid_steps: &HashSet<&str>,
        valid_lines: &HashSet<&str>,
    ) -> bool {
        let still_valid = match self {
            Self::Idle
            | Self::Panning { .. }
            | Self::MarqueeSelect { .. }
            | Self::DraggingPaletteShape { .. }
            | Self::DraggingPaletteLane { .. }
            | Self::DraggingMinimap => true,
            Self::InlineEditing { target } => match target {
                InlineEditTarget::Step(step_id) => valid_steps.contains(step_id.as_str()),
                InlineEditTarget::Lane(lane_id) => valid_lanes.contains(lane_id.as_str()),
                InlineEditTarget::Line(line_id) => valid_lines.contains(line_id.as_str()),
            },
            Self::ReorderingLane { lane_id, .. } => valid_lanes.contains(lane_id.as_str()),
            Self::MovingSteps {
                anchor_id,
                step_ids,
                start_slot,
                target_slot,
                ..
            } => {
                valid_steps.contains(anchor_id.as_str())
                    && step_ids.iter().all(|id| valid_steps.contains(id.as_str()))
                    && valid_lanes.contains(start_slot.lane.as_str())
                    && valid_lanes.contains(target_slot.lane.as_str())
            }
            Self::ConnectingLine { from_step, .. } | Self::ConnectingFromStep { from_step } => {
                valid_steps.contains(from_step.as_str())
            }
            Self::ReconnectingLine {
                line_id, fixed_end, ..
            } => {
                valid_lines.contains(line_id.as_str())
                    && valid_steps.contains(fixed_end.step.as_str())
            }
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
/// Timers carry a monotonic non-zero [`Token`] rather than a wall-clock `Instant`
/// deadline, so stale timer completions are ignored structurally.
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
        token: Token,
    },
}

/// Input events for [`HoverState::step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HoverEvent {
    EnterStep(String),
    EnterArrow { step_id: String, side: Side },
    PointerLeft,
    GraceExpired(Token),
    Clear,
}

/// Effects emitted by [`HoverState::step`] for the UI host to carry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoverEffect {
    ScheduleGraceHide(Token),
    Redraw,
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

    /// Pure transition for `AutoConnect` hover and grace-delay timers.
    pub(super) fn step(&mut self, seq: &mut Seq, event: HoverEvent) -> Effects<HoverEffect> {
        match event {
            HoverEvent::EnterStep(step_id) => {
                let next = Self::OnStep { step_id };
                if *self == next {
                    Effects::none()
                } else {
                    *self = next;
                    Effects::one(HoverEffect::Redraw)
                }
            }
            HoverEvent::EnterArrow { step_id, side } => {
                let next = Self::OnArrow { step_id, side };
                if *self == next {
                    Effects::none()
                } else {
                    *self = next;
                    Effects::one(HoverEffect::Redraw)
                }
            }
            HoverEvent::PointerLeft => match self {
                Self::OnStep { step_id } => {
                    let token = seq.issue();
                    let step_id = std::mem::take(step_id);
                    *self = Self::GraceHiding {
                        step_id,
                        side: None,
                        token,
                    };
                    Effects::one(HoverEffect::ScheduleGraceHide(token))
                }
                Self::OnArrow { step_id, side } => {
                    let token = seq.issue();
                    let step_id = std::mem::take(step_id);
                    let side = *side;
                    *self = Self::GraceHiding {
                        step_id,
                        side: Some(side),
                        token,
                    };
                    Effects::one(HoverEffect::ScheduleGraceHide(token))
                }
                Self::Hidden | Self::GraceHiding { .. } => Effects::none(),
            },
            HoverEvent::GraceExpired(token) => {
                if matches!(self, Self::GraceHiding { token: active, .. } if *active == token) {
                    *self = Self::Hidden;
                    Effects::one(HoverEffect::Redraw)
                } else {
                    Effects::none()
                }
            }
            HoverEvent::Clear => {
                if matches!(self, Self::Hidden) {
                    Effects::none()
                } else {
                    *self = Self::Hidden;
                    Effects::one(HoverEffect::Redraw)
                }
            }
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
        request_id: Token,
        doc_gen: u64,
    },
}

/// Input events for [`OpenFileState::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenEvent {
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
pub(super) enum OpenEffect {
    PromptForPath(Token),
    AcceptLoaded,
    NotifyStaleDoc,
    SurfaceFailure,
}

impl OpenFileState {
    /// Pure transition for async file-open requests fenced by monotonic [`Token`]s.
    pub(super) fn step(&mut self, seq: &mut Seq, event: OpenEvent) -> Effects<OpenEffect> {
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

#[derive(Debug, Clone)]
pub(super) struct StatusMessage {
    pub text: String,
    pub is_error: bool,
}

/// Explicit state of the top toolbar dropdown menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ToolbarMenu {
    #[default]
    Closed,
    Export,
}

impl ToolbarMenu {
    pub(super) fn toggle_export(&mut self) {
        *self = match *self {
            Self::Closed => Self::Export,
            Self::Export => Self::Closed,
        };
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
    selected_lane: Option<&str>,
    cursor_slot: Option<&GridSlot>,
    mode: &EditorMode,
    hover: &HoverState,
) -> Result<(), String> {
    let valid_lanes: HashSet<&str> = flow.lanes.iter().map(|l| l.id.as_str()).collect();
    let valid_steps: HashSet<&str> = flow.steps.iter().map(|s| s.id.as_str()).collect();
    let valid_lines: HashSet<&str> = flow.lines.iter().map(|l| l.id.as_str()).collect();

    if let Some(lane_id) = selected_lane {
        if !valid_lanes.contains(lane_id) {
            return Err(format!(
                "SelectionExistsInFlow violated: selected lane \"{lane_id}\" missing from flow"
            ));
        }
        if !selection.is_empty() {
            return Err(
                "SelectionExistsInFlow violated: lane selection and item selection must be mutually exclusive"
                    .to_owned(),
            );
        }
    }

    if let Some(slot) = cursor_slot
        && !valid_lanes.contains(slot.lane.as_str())
    {
        return Err(format!(
            "CursorSlotValidLane violated: cursor lane \"{}\" missing from flow",
            slot.lane
        ));
    }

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
        | EditorMode::DraggingPaletteLane { .. }
        | EditorMode::DraggingMinimap => {}
        EditorMode::InlineEditing { target } => match target {
            InlineEditTarget::Step(step_id) => {
                if !valid_steps.contains(step_id.as_str()) {
                    return Err(format!(
                        "ModeTargetExistsInFlow violated: step \"{step_id}\" missing from flow"
                    ));
                }
            }
            InlineEditTarget::Lane(lane_id) => {
                if !valid_lanes.contains(lane_id.as_str()) {
                    return Err(format!(
                        "ModeTargetExistsInFlow violated: lane \"{lane_id}\" missing from flow"
                    ));
                }
            }
            InlineEditTarget::Line(line_id) => {
                if !valid_lines.contains(line_id.as_str()) {
                    return Err(format!(
                        "ModeTargetExistsInFlow violated: line \"{line_id}\" missing from flow"
                    ));
                }
            }
        },
        EditorMode::ReorderingLane { lane_id, .. } => {
            if !valid_lanes.contains(lane_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: lane \"{lane_id}\" missing from flow"
                ));
            }
        }
        EditorMode::MovingSteps {
            anchor_id,
            step_ids,
            start_slot,
            target_slot,
            ..
        } => {
            if !valid_steps.contains(anchor_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: anchor step \"{anchor_id}\" missing from flow"
                ));
            }
            for id in step_ids {
                if !valid_steps.contains(id.as_str()) {
                    return Err(format!(
                        "ModeTargetExistsInFlow violated: moved step \"{id}\" missing from flow"
                    ));
                }
            }
            if !valid_lanes.contains(start_slot.lane.as_str())
                || !valid_lanes.contains(target_slot.lane.as_str())
            {
                return Err(
                    "ModeTargetExistsInFlow violated: moving step slot references missing lane"
                        .to_owned(),
                );
            }
        }
        EditorMode::ConnectingLine { from_step, .. }
        | EditorMode::ConnectingFromStep { from_step } => {
            if !valid_steps.contains(from_step.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: source step \"{from_step}\" missing from flow"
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
    }

    if let Some(step_id) = hover.step_id()
        && !valid_steps.contains(step_id)
    {
        return Err(format!(
            "HoverTargetExistsInFlow violated: hovered step \"{step_id}\" missing from flow"
        ));
    }
    if let HoverState::GraceHiding { token, .. } = hover
        && token.get() == 0
    {
        return Err("HoverConsistency violated: GraceHiding token must be > 0".to_owned());
    }

    Ok(())
}

/// Reconcile selection, lane selection, grid cursor, editor mode, and hover state against `Flow`.
///
/// Returns `true` if `InlineEditing` was cancelled because its target was removed.
pub(super) fn reconcile_editor_state(
    flow: &Flow,
    selection: &mut HashSet<String>,
    selected_lane: &mut Option<String>,
    cursor_slot: &mut Option<GridSlot>,
    mode: &mut EditorMode,
    hover: &mut HoverState,
) -> bool {
    let valid_lanes: HashSet<&str> = flow.lanes.iter().map(|l| l.id.as_str()).collect();
    let valid_steps: HashSet<&str> = flow.steps.iter().map(|s| s.id.as_str()).collect();
    let valid_lines: HashSet<&str> = flow.lines.iter().map(|l| l.id.as_str()).collect();

    selection.retain(|id| valid_steps.contains(id.as_str()) || valid_lines.contains(id.as_str()));
    if let Some(lane_id) = selected_lane.as_deref()
        && (!valid_lanes.contains(lane_id) || !selection.is_empty())
    {
        *selected_lane = None;
    }
    if let Some(slot) = cursor_slot.as_ref()
        && !valid_lanes.contains(slot.lane.as_str())
    {
        *cursor_slot = None;
    }
    let was_editing = mode.is_editing();
    let mode_reset = mode.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    hover.reconcile(&valid_steps);

    debug_assert!(
        check_editor_invariants(
            flow,
            selection,
            selected_lane.as_deref(),
            cursor_slot.as_ref(),
            mode,
            hover,
        )
        .is_ok(),
        "Editor state invariant violated after reconcile: {:?}",
        check_editor_invariants(
            flow,
            selection,
            selected_lane.as_deref(),
            cursor_slot.as_ref(),
            mode,
            hover,
        )
    );

    was_editing && mode_reset
}
