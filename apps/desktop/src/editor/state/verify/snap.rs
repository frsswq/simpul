//! Property checks for connector drop-target snapping (`hit_connector_drop_target`).

use flow_core::{
    End, GridSlot, Point, Side, StepKind, add_line, expand_step_row_span, layout_flow, new_flow,
    place_step, remove_items, set_document, update_step_kind,
};

use super::check;
use crate::canvas_geom::{ConnectorDropTarget, hit_connector_drop_target};
use crate::editor::state::{
    ChromeState, HeaderSelection, OutlineInteraction, OutlineSidebarState, OutlineVisibility,
};

/// Verify that aiming at any side perimeter band locks to that exact side (`StaticPort`),
/// aiming at the inner center selects Visio-style dynamic glue (`DynamicBody`), corners outside
/// a shape pick the nearest finite segment rather than an infinite edge line, and adjacent
/// shapes resolve to the closer port.
pub(super) fn prop_connector_drop_snapping() -> Result<(), String> {
    let flow = new_flow("Snap Check");
    let l0 = flow.lanes[0].id.clone();
    let l1 = flow.lanes[1].id.clone();
    let (flow, Some(src)) = place_step(&flow, StepKind::Process, GridSlot::new(&l0, 0, 0)) else {
        return Err("failed placing src".to_owned());
    };
    let (flow, Some(proc_id)) = place_step(&flow, StepKind::Process, GridSlot::new(&l0, 0, 1))
    else {
        return Err("failed placing process".to_owned());
    };
    let flow = set_document(&flow, &proc_id, Some("Form".to_owned()));
    let (flow, Some(dec_id)) = place_step(&flow, StepKind::Decision, GridSlot::new(&l0, 0, 2))
    else {
        return Err("failed placing decision".to_owned());
    };
    let (flow, Some(end_id)) = place_step(&flow, StepKind::End, GridSlot::new(&l1, 0, 0)) else {
        return Err("failed placing end pill".to_owned());
    };
    let (flow, Some(multi_id)) = place_step(&flow, StepKind::Process, GridSlot::new(&l0, 0, 3))
    else {
        return Err("failed placing multi-row step".to_owned());
    };
    let flow = expand_step_row_span(&flow, &multi_id, 1);
    let layout = layout_flow(&flow);

    // 1. Process box (120x80): all 4 edge bands (away from midpoint dot!) lock to that side,
    //    outer edge near corner picks the right finite segment, and inner center is DynamicBody.
    let pr = layout
        .step_rect(&proc_id)
        .ok_or_else(|| "missing proc rect".to_owned())?;
    for (label, pt, expected_side) in [
        (
            "top-off-center-inside",
            Point::new(pr.x + 25.0, pr.y + 5.0),
            Side::Top,
        ),
        (
            "top-outside",
            Point::new(pr.x + 30.0, pr.y - 8.0),
            Side::Top,
        ),
        (
            "bottom-near-doc",
            Point::new(pr.x + 85.0, pr.bottom() - 4.0),
            Side::Bottom,
        ),
        (
            "left-off-center",
            Point::new(pr.x + 6.0, pr.y + 20.0),
            Side::Left,
        ),
        (
            "right-off-center",
            Point::new(pr.right() - 6.0, pr.y + 25.0),
            Side::Right,
        ),
        (
            "outside-right-near-top-corner",
            Point::new(pr.right() + 6.0, pr.y + 2.0),
            Side::Right,
        ),
        (
            "outside-top-near-right-corner",
            Point::new(pr.right() - 2.0, pr.y - 6.0),
            Side::Top,
        ),
    ] {
        let got = hit_connector_drop_target(&flow, &layout, pt, &src, 1.0);
        check(
            got == Some(ConnectorDropTarget::StaticPort {
                step_id: proc_id.clone(),
                side: expected_side,
                anchor: None,
            }),
            format!("process {label}: expected StaticPort({expected_side:?}), got {got:?}"),
        )?;
    }
    let center_got = hit_connector_drop_target(&flow, &layout, pr.center(), &src, 1.0);
    check(
        center_got == Some(ConnectorDropTarget::DynamicBody { step_id: proc_id }),
        format!("process center: expected DynamicBody, got {center_got:?}"),
    )?;

    // 2. Decision diamond: outer vertices/edges snap to their quadrant side, center is DynamicBody,
    //    and empty bounding-box corner far outside the diagonal does not falsely snap.
    let dr = layout
        .step_rect(&dec_id)
        .ok_or_else(|| "missing decision rect".to_owned())?;
    for (label, pt, expected_side) in [
        (
            "top-inside",
            Point::new(dr.center().x, dr.y + 10.0),
            Side::Top,
        ),
        (
            "top-outside",
            Point::new(dr.center().x, dr.y - 8.0),
            Side::Top,
        ),
        (
            "bottom-inside",
            Point::new(dr.center().x, dr.bottom() - 10.0),
            Side::Bottom,
        ),
        (
            "left-inside",
            Point::new(dr.x + 12.0, dr.center().y),
            Side::Left,
        ),
        (
            "right-inside",
            Point::new(dr.right() - 12.0, dr.center().y),
            Side::Right,
        ),
    ] {
        let got = hit_connector_drop_target(&flow, &layout, pt, &src, 1.0);
        check(
            got == Some(ConnectorDropTarget::StaticPort {
                step_id: dec_id.clone(),
                side: expected_side,
                anchor: None,
            }),
            format!("decision {label}: expected StaticPort({expected_side:?}), got {got:?}"),
        )?;
    }
    let dec_center = hit_connector_drop_target(&flow, &layout, dr.center(), &src, 1.0);
    check(
        dec_center
            == Some(ConnectorDropTarget::DynamicBody {
                step_id: dec_id.clone(),
            }),
        format!("decision center: expected DynamicBody, got {dec_center:?}"),
    )?;
    let dec_empty_corner = hit_connector_drop_target(
        &flow,
        &layout,
        Point::new(dr.x + 2.0, dr.y + 2.0),
        &src,
        1.0,
    );
    check(
        dec_empty_corner.is_none(),
        format!("decision empty bbox corner should not snap, got {dec_empty_corner:?}"),
    )?;

    // 3. Start/End pill (80x30): keeps DynamicBody in the center while snapping all 4 edges.
    let er = layout
        .step_rect(&end_id)
        .ok_or_else(|| "missing end rect".to_owned())?;
    let end_center = hit_connector_drop_target(&flow, &layout, er.center(), &src, 1.0);
    check(
        end_center
            == Some(ConnectorDropTarget::DynamicBody {
                step_id: end_id.clone(),
            }),
        format!("end pill center: expected DynamicBody, got {end_center:?}"),
    )?;
    let end_top = hit_connector_drop_target(
        &flow,
        &layout,
        Point::new(er.x + 25.0, er.y + 2.0),
        &src,
        1.0,
    );
    check(
        end_top
            == Some(ConnectorDropTarget::StaticPort {
                step_id: end_id,
                side: Side::Top,
                anchor: None,
            }),
        format!("end pill top edge: expected StaticPort(Top), got {end_top:?}"),
    )?;

    // 4. Multi-row step: Top edge locks to Top, Left edge band locks to Left with fractional anchor.
    let mr = layout
        .step_rect(&multi_id)
        .ok_or_else(|| "missing multi rect".to_owned())?;
    let multi_top = hit_connector_drop_target(
        &flow,
        &layout,
        Point::new(mr.x + 15.0, mr.y + 5.0),
        &src,
        1.0,
    );
    check(
        multi_top
            == Some(ConnectorDropTarget::StaticPort {
                step_id: multi_id.clone(),
                side: Side::Top,
                anchor: None,
            }),
        format!("multi-row top: expected StaticPort(Top), got {multi_top:?}"),
    )?;
    let multi_left = hit_connector_drop_target(
        &flow,
        &layout,
        Point::new(mr.x + 8.0, mr.y + mr.height * 0.25),
        &src,
        1.0,
    );
    check(
        matches!(
            multi_left,
            Some(ConnectorDropTarget::StaticPort {
                ref step_id,
                side: Side::Left,
                anchor: Some(_),
            }) if *step_id == multi_id
        ),
        format!(
            "multi-row left upper edge: expected StaticPort(Left, Some(_)), got {multi_left:?}"
        ),
    )?;

    Ok(())
}

/// Verify Visio-style attached Document selection stays valid across document deletion,
/// terminal kind conversion, and mutually exclusive header/item/lane selections.
pub(super) fn prop_document_selection_reconcile() -> Result<(), String> {
    let flow = new_flow("Doc Sel Check");
    let lane = flow.lanes[0].id.clone();
    let (flow, Some(step_id)) = place_step(&flow, StepKind::Process, GridSlot::new(&lane, 0, 0))
    else {
        return Err("failed placing process for document selection check".to_owned());
    };
    let with_doc = set_document(&flow, &step_id, Some("Spec".to_owned()));

    let mut chrome = ChromeState {
        selected_document: Some(step_id.clone()),
        ..ChromeState::default()
    };
    chrome.reconcile_document_selection(&with_doc, false);
    check(
        chrome.selected_document.as_deref() == Some(step_id.as_str()),
        "valid selected document was cleared unexpectedly",
    )?;

    // Deleting the attached document must clear selected_document while keeping the step.
    let without_doc = set_document(&with_doc, &step_id, None);
    chrome.reconcile_document_selection(&without_doc, false);
    check(
        chrome.selected_document.is_none() && without_doc.steps.iter().any(|s| s.id == step_id),
        "removing document must clear selected_document and preserve parent step",
    )?;

    // Converting step to terminal shape clears document and selected_document.
    chrome.selected_document = Some(step_id.clone());
    let as_terminal = update_step_kind(&with_doc, &step_id, StepKind::End);
    chrome.reconcile_document_selection(&as_terminal, false);
    check(
        chrome.selected_document.is_none(),
        "converting owning step to End must clear selected_document",
    )?;

    // Coexisting item/lane or header selection must clear selected_document.
    chrome.selected_document = Some(step_id.clone());
    chrome.reconcile_document_selection(&with_doc, true);
    check(
        chrome.selected_document.is_none(),
        "other active selection must clear selected_document",
    )?;

    chrome.selected_document = Some(step_id);
    chrome.selected_header = Some(HeaderSelection::Title);
    chrome.reconcile_document_selection(&with_doc, false);
    check(
        chrome.selected_document.is_none(),
        "selected header must clear selected_document",
    )?;

    Ok(())
}

/// Verify right outline sidebar state transitions, width clamping, and flow reconciliation.
pub(super) fn prop_outline_sidebar_state() -> Result<(), String> {
    let mut state = OutlineSidebarState::default();
    check(
        state.visibility == OutlineVisibility::Closed && !state.is_open(),
        "outline sidebar should default to Closed",
    )?;

    state.set_width(50.0);
    check(state.width >= 280.0, "outline width must clamp to minimum")?;
    state.set_width(2000.0);
    check(state.width <= 600.0, "outline width must clamp to maximum")?;
    let clamped = state.width;
    state.set_width(f32::NAN);
    check(
        (state.width - clamped).abs() < f32::EPSILON,
        "NaN width must be ignored",
    )?;

    let flow = new_flow("Outline State");
    let lane = flow.lanes[0].id.clone();
    let (flow, Some(s1)) = place_step(&flow, StepKind::Process, GridSlot::new(&lane, 0, 0)) else {
        return Err("failed placing s1 for outline state check".to_owned());
    };
    let (flow, Some(s2)) = place_step(&flow, StepKind::Process, GridSlot::new(&lane, 0, 1)) else {
        return Err("failed placing s2 for outline state check".to_owned());
    };
    let (flow, Some(l1)) = add_line(&flow, End::auto(&s1), End::auto(&s2)) else {
        return Err("failed adding l1 for outline state check".to_owned());
    };

    state.toggle();
    check(state.is_open(), "toggle should open outline sidebar")?;
    state.interaction = OutlineInteraction::EditingDocument {
        step_id: s1.clone(),
    };
    state.reconcile(&flow);
    check(
        state.interaction.is_editing_text(),
        "valid EditingDocument interaction should survive reconcile",
    )?;

    // Converting step to terminal clears EditingDocument and EditingNumber.
    let as_end = update_step_kind(&flow, &s1, StepKind::End);
    state.reconcile(&as_end);
    check(
        state.interaction == OutlineInteraction::None,
        "converting step to End must clear EditingDocument",
    )?;

    // Removing a line clears EditingBranchLabel.
    state.interaction = OutlineInteraction::EditingBranchLabel {
        line_id: l1.clone(),
    };
    let without_line = remove_items(&flow, &std::collections::HashSet::from([l1]));
    state.reconcile(&without_line);
    check(
        state.interaction == OutlineInteraction::None,
        "deleting connector must clear EditingBranchLabel",
    )?;

    // Closing the sidebar clears active interaction.
    state.interaction = OutlineInteraction::PickingRole { step_id: s2 };
    state.toggle();
    check(
        !state.is_open() && state.interaction == OutlineInteraction::None,
        "closing outline sidebar must clear active interaction",
    )?;

    Ok(())
}
