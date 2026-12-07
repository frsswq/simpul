//! Editor state-machine invariant verification and central reconciliation against [`Flow`].

use std::collections::HashSet;

use flow_core::Flow;

use super::{EditorMode, HoverState, InlineEditTarget};

/// Verify the editor state-machine invariants modeled in `specs/EditorStateMachine.tla`.
pub(in crate::editor) fn check_editor_invariants(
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
        EditorMode::DraggingOutlineRow {
            step_id,
            target_step,
            ..
        } => {
            if !valid_steps.contains(step_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: outline drag step \"{step_id}\" missing from flow"
                ));
            }
            if let Some(id) = target_step.as_deref()
                && !valid_steps.contains(id)
            {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: outline swap target \"{id}\" missing from flow"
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
        EditorMode::DraggingLineSegment { line_id, .. }
        | EditorMode::DraggingLineLabel { line_id, .. } => {
            if !valid_lines.contains(line_id.as_str()) {
                return Err(format!(
                    "ModeTargetExistsInFlow violated: dragged line \"{line_id}\" missing from flow"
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
pub(in crate::editor) fn reconcile_editor_state(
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
