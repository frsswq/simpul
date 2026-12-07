//! Explicit finite state machines for strict-grid editor interaction, `AutoConnect` hover,
//! and async file open/save.
//!
//! All transitions here are pure and independent of GPUI so their invariants match
//! `specs/EditorStateMachine.tla` and `specs/DocumentIo.tla` directly.

mod draft_machine;
mod io_machine;
mod outline_machine;
mod ui_layout;
mod verify;

use std::collections::HashSet;

use flow_core::{End, Flow, GridSlot, Point, Side, StepKind, Waypoint};
use simpul_kernel::{Effects, Seq, Token};

pub(super) use self::draft_machine::{DraftAutosaveEffect, DraftAutosaveEvent, DraftAutosaveState};
pub(super) use self::io_machine::{
    CHROME_SLOT, CLIPBOARD_SLOT, COMMAND_PALETTE_SLOT, CONTEXT_MENU_SLOT, ChromeState,
    CommandPaletteState, ContextMenuState, ContextMenuTarget, DRAFT_SLOT, DiscardEffect,
    DiscardEvent, DiscardIntent, DiscardPromptState, DraftLibraryState, HeaderSelection,
    HorizontalGap, HoveredGap, HoveredPort, OpenEffect, OpenEvent, OpenFileState, PageViewMode,
    SaveEffect, SaveEvent, SaveFileState, StatusMessage, ToolbarMenu,
};
pub(super) use self::outline_machine::{
    OUTLINE_SIDEBAR_SLOT, OutlineInteraction, OutlineSidebarState, OutlineVisibility,
};
pub(super) use self::ui_layout::{
    ContextMenuVertical, SHEET_TAB_DRAG_THRESHOLD_PX, compute_context_menu_placement,
    compute_inline_editor_dimensions, compute_inline_editor_font_size, sheet_tab_drop_target_index,
    sheet_tab_edge_scroll_delta, sheet_tab_insert_index_at, should_show_sheet_tab_tooltips,
};
pub use self::verify::{verify_desktop_state_machines, verify_desktop_state_machines_with_traces};
use crate::canvas_geom::GridDropTarget;

/// Target entity currently being edited inline on the canvas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum InlineEditTarget {
    Step(String),
    StepDocument(String),
    Lane(String),
    Line(String),
    HeaderField(String),
    HorizontalGap(HorizontalGap),
    SheetTab(usize),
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
    /// Dragging one or more selected steps to a spatial grid drop target (cell, new column, or new row).
    MovingSteps {
        anchor_id: String,
        step_ids: HashSet<String>,
        start_slot: GridSlot,
        target: GridDropTarget,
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
        from_anchor: Option<u16>,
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
    /// Dragging a segment midpoint handle of a selected connector to adjust its orthogonal bends.
    DraggingLineSegment {
        line_id: String,
        seg_idx: usize,
        horizontal: bool,
        initial_path: Vec<Point>,
        from_side: Side,
        to_side: Side,
        preview_via: Vec<Waypoint>,
        moved: bool,
    },
    MarqueeSelect {
        start_world: Point,
        current_world: Point,
        additive: bool,
    },
    DraggingPaletteShape {
        kind: StepKind,
        start_screen: Point,
        target: Option<GridDropTarget>,
        cursor_world: Option<Point>,
        dragged: bool,
    },
    DraggingPaletteLane {
        start_screen: Point,
        cursor_world: Option<Point>,
        insert_index: Option<usize>,
        dragged: bool,
    },
    /// Dragging a Document callout from the left stencil rail onto a Process/Decision/Subprocess step.
    DraggingPaletteDocument {
        start_screen: Point,
        target_step: Option<String>,
        cursor_world: Option<Point>,
        dragged: bool,
    },
    /// Dragging a horizontal margin or per-column gap corridor to adjust spacing.
    ResizingColumnGap {
        target: HorizontalGap,
        start_world_x: f64,
        initial_gap: u16,
        current_gap: u16,
        moved: bool,
    },
    /// Dragging a vertical row corridor or swimlane bottom edge to adjust per-row/lane spacing.
    ResizingRowGap {
        lane_id: String,
        track: u16,
        start_world_y: f64,
        initial_gap: u16,
        current_gap: u16,
        is_lane_bottom: bool,
        moved: bool,
    },
    /// Dragging a step's top or bottom vertical span grip to stretch/shrink across contiguous rows.
    ResizingStepSpan {
        step_id: String,
        dragging_bottom: bool,
        start_lane: String,
        start_track: u16,
        end_lane: String,
        end_track: u16,
        moved: bool,
    },
    DraggingMinimap,
    /// Dragging the status-bar zoom slider thumb to set viewport zoom smoothly.
    DraggingZoomSlider {
        track_left: f64,
        track_width: f64,
    },
    /// Dragging a vertical dashed multi-page cut line to snap it to another column boundary.
    DraggingPageBreak {
        original_col: u16,
        target_col: u16,
    },
    /// Dragging a sheet tab horizontally across the bottom tab strip to reorder it.
    DraggingSheetTab {
        from_index: usize,
        start_screen_x: f64,
        insert_index: Option<usize>,
        moved: bool,
    },
    /// Dragging the left divider edge of the right outline sidebar to resize its width.
    ResizingOutlineSidebar {
        start_screen_x: f64,
        initial_width: f32,
    },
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

    pub(super) fn editing_document_step_id(&self) -> Option<&str> {
        match self {
            Self::InlineEditing {
                target: InlineEditTarget::StepDocument(step_id),
            } => Some(step_id.as_str()),
            _ => None,
        }
    }

    pub(super) fn editing_sheet_tab(&self) -> Option<usize> {
        match self {
            Self::InlineEditing {
                target: InlineEditTarget::SheetTab(idx),
            } => Some(*idx),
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

    pub(super) fn editing_field(&self) -> Option<&str> {
        match self {
            Self::InlineEditing {
                target: InlineEditTarget::HeaderField(key),
            } => Some(key.as_str()),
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
        flow: &Flow,
        valid_lanes: &HashSet<&str>,
        valid_steps: &HashSet<&str>,
        valid_lines: &HashSet<&str>,
    ) -> bool {
        let still_valid = match self {
            Self::Idle
            | Self::Panning { .. }
            | Self::MarqueeSelect { .. }
            | Self::DraggingPaletteLane { .. }
            | Self::DraggingMinimap
            | Self::DraggingZoomSlider { .. }
            | Self::DraggingPageBreak { .. }
            | Self::DraggingSheetTab { .. }
            | Self::ResizingOutlineSidebar { .. }
            | Self::ResizingColumnGap { .. } => true,
            Self::DraggingPaletteDocument { target_step, .. } => {
                if target_step
                    .as_deref()
                    .is_some_and(|id| !valid_steps.contains(id))
                {
                    *target_step = None;
                }
                true
            }
            Self::ResizingRowGap { lane_id, .. } | Self::ReorderingLane { lane_id, .. } => {
                valid_lanes.contains(lane_id.as_str())
            }
            Self::ResizingStepSpan {
                step_id,
                start_lane,
                end_lane,
                ..
            } => {
                valid_steps.contains(step_id.as_str())
                    && valid_lanes.contains(start_lane.as_str())
                    && valid_lanes.contains(end_lane.as_str())
            }
            Self::DraggingPaletteShape { target, .. } => {
                if target
                    .as_ref()
                    .is_some_and(|t| !valid_lanes.contains(t.lane_id()))
                {
                    *target = None;
                }
                true
            }
            Self::InlineEditing { target } => match target {
                InlineEditTarget::Step(step_id) => valid_steps.contains(step_id.as_str()),
                InlineEditTarget::StepDocument(step_id) => flow
                    .steps
                    .iter()
                    .any(|s| s.id == *step_id && s.kind.allows_document()),
                InlineEditTarget::Lane(lane_id) => valid_lanes.contains(lane_id.as_str()),
                InlineEditTarget::Line(line_id) => valid_lines.contains(line_id.as_str()),
                InlineEditTarget::HeaderField(_)
                | InlineEditTarget::HorizontalGap(_)
                | InlineEditTarget::SheetTab(_) => true,
            },
            Self::MovingSteps {
                anchor_id,
                step_ids,
                start_slot,
                target,
                ..
            } => {
                !step_ids.is_empty()
                    && step_ids.contains(anchor_id.as_str())
                    && valid_steps.contains(anchor_id.as_str())
                    && step_ids.iter().all(|id| valid_steps.contains(id.as_str()))
                    && valid_lanes.contains(start_slot.lane.as_str())
                    && valid_lanes.contains(target.lane_id())
            }
            Self::ConnectingLine { from_step, .. } | Self::ConnectingFromStep { from_step } => {
                valid_steps.contains(from_step.as_str())
            }
            Self::ReconnectingLine {
                line_id,
                moving_from,
                fixed_end,
                ..
            } => {
                valid_lines.contains(line_id.as_str())
                    && valid_steps.contains(fixed_end.step.as_str())
                    && flow.lines.iter().any(|l| {
                        l.id == *line_id
                            && if *moving_from {
                                l.to.step == fixed_end.step
                            } else {
                                l.from.step == fixed_end.step
                            }
                    })
            }
            Self::DraggingLineSegment { line_id, .. } => valid_lines.contains(line_id.as_str()),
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

/// Verify the editor state-machine invariants modeled in `specs/EditorStateMachine.tla`.
pub(super) fn check_editor_invariants(
    flow: &Flow,
    selection: &HashSet<String>,
    selected_lane: Option<&str>,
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
        | EditorMode::DraggingPaletteLane { .. }
        | EditorMode::DraggingMinimap
        | EditorMode::DraggingZoomSlider { .. }
        | EditorMode::DraggingPageBreak { .. }
        | EditorMode::DraggingSheetTab { .. }
        | EditorMode::ResizingOutlineSidebar { .. }
        | EditorMode::ResizingColumnGap { .. } => {}
        EditorMode::DraggingPaletteDocument { target_step, .. } => {
            if let Some(id) = target_step.as_deref()
                && !valid_steps.contains(id)
            {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: palette document target step \"{id}\" missing from flow"
                ));
            }
        }
        EditorMode::ResizingRowGap { lane_id, .. } => {
            if !valid_lanes.contains(lane_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: resized row gap lane \"{lane_id}\" missing from flow"
                ));
            }
        }
        EditorMode::ResizingStepSpan {
            step_id,
            start_lane,
            end_lane,
            ..
        } => {
            if !valid_steps.contains(step_id.as_str())
                || !valid_lanes.contains(start_lane.as_str())
                || !valid_lanes.contains(end_lane.as_str())
            {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: resized step span \"{step_id}\" references missing step or lane"
                ));
            }
        }
        EditorMode::DraggingPaletteShape { target, .. } => {
            if let Some(drop_target) = target
                && !valid_lanes.contains(drop_target.lane_id())
            {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: palette drop target references missing lane \"{}\"",
                    drop_target.lane_id()
                ));
            }
        }
        EditorMode::InlineEditing { target } => match target {
            InlineEditTarget::Step(step_id) => {
                if !valid_steps.contains(step_id.as_str()) {
                    return Err(format!(
                        "ModeTargetExistsInFlow violated: step \"{step_id}\" missing from flow"
                    ));
                }
            }
            InlineEditTarget::StepDocument(step_id) => {
                if !flow
                    .steps
                    .iter()
                    .any(|s| s.id == *step_id && s.kind.allows_document())
                {
                    return Err(format!(
                        "ModeTargetExistsInFlow violated: document step \"{step_id}\" missing or terminal in flow"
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
            InlineEditTarget::HeaderField(_)
            | InlineEditTarget::HorizontalGap(_)
            | InlineEditTarget::SheetTab(_) => {}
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
            target,
            ..
        } => {
            if step_ids.is_empty() || !step_ids.contains(anchor_id.as_str()) {
                return Err(format!(
                    "MovingStepsValidAnchor violated: anchor \"{anchor_id}\" not in non-empty moved step set"
                ));
            }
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
                || !valid_lanes.contains(target.lane_id())
            {
                return Err(
                    "ModeTargetExistsInFlow violated: moving step target references missing lane"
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
            line_id,
            moving_from,
            fixed_end,
            ..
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
            let endpoint_matches = flow.lines.iter().any(|l| {
                l.id == *line_id
                    && if *moving_from {
                        l.to.step == fixed_end.step
                    } else {
                        l.from.step == fixed_end.step
                    }
            });
            if !endpoint_matches {
                return Err(format!(
                    "ReconnectingLineValidEndpoint violated: fixed step \"{}\" is not the matching endpoint of line \"{line_id}\"",
                    fixed_end.step
                ));
            }
        }
        EditorMode::DraggingLineSegment { line_id, .. } => {
            if !valid_lines.contains(line_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: dragged segment line \"{line_id}\" missing from flow"
                ));
            }
        }
    }

    if (mode.is_editing() || matches!(mode, EditorMode::ConnectingFromStep { .. }))
        && *hover != HoverState::Hidden
    {
        return Err(
            "HoverHiddenDuringExclusiveModes violated: hover must be hidden during inline editing or keyboard connect"
                .to_owned(),
        );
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

/// Reconcile selection, lane selection, editor mode, and hover state against `Flow`.
///
/// Returns `true` if `InlineEditing` was cancelled because its target was removed.
pub(super) fn reconcile_editor_state(
    flow: &Flow,
    selection: &mut HashSet<String>,
    selected_lane: &mut Option<String>,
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
    let was_editing = mode.is_editing();
    let mode_reset = mode.reconcile(flow, &valid_lanes, &valid_steps, &valid_lines);
    hover.reconcile(&valid_steps);

    debug_assert!(
        check_editor_invariants(flow, selection, selected_lane.as_deref(), mode, hover).is_ok(),
        "Editor state invariant violated after reconcile: {:?}",
        check_editor_invariants(flow, selection, selected_lane.as_deref(), mode, hover)
    );

    was_editing && mode_reset
}
