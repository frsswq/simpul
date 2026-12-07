//! Decision label import and Decision row/lane spans (synthetic, non-confidential fixtures).

use std::collections::HashSet;

use flow_core::{
    GridSlot, StepKind, expand_step_row_span, extract_clipboard, new_flow, paste_clipboard,
    place_step, read_drawio, set_step_end_lane, update_step_kind,
};

use crate::check;

/// draw.io stores edge labels either as the edge value or as child `edgeLabel` vertices
/// (`parent` = edge id). Both forms must import as the line label.
pub(crate) fn prop_drawio_child_edge_labels() -> Result<(), String> {
    let xml = r#"<mxfile><diagram id="d" name="Labels"><mxGraphModel><root>
  <mxCell id="0"/>
  <mxCell id="1" parent="0"/>
  <mxCell id="lane_a" value="Team" style="swimlane;horizontal=0;startSize=40;" vertex="1" parent="1">
    <mxGeometry x="0" y="64" width="900" height="200" as="geometry"/>
  </mxCell>
  <mxCell id="q" value="Approved?" style="shape=mxgraph.flowchart.decision;" vertex="1" parent="lane_a">
    <mxGeometry x="100" y="60" width="100" height="80" as="geometry"/>
  </mxCell>
  <mxCell id="ok" value="Archive" style="whiteSpace=wrap;" vertex="1" parent="lane_a">
    <mxGeometry x="300" y="60" width="120" height="80" as="geometry"/>
  </mxCell>
  <mxCell id="fix" value="Revise" style="whiteSpace=wrap;" vertex="1" parent="lane_a">
    <mxGeometry x="500" y="60" width="120" height="80" as="geometry"/>
  </mxCell>
  <mxCell id="e_yes" style="edgeStyle=orthogonalEdgeStyle;" edge="1" parent="lane_a" source="q" target="ok">
    <mxGeometry relative="1" as="geometry"/>
  </mxCell>
  <mxCell id="e_yes_lbl" value="&lt;b&gt;Yes&lt;/b&gt;" style="edgeLabel;html=1;" vertex="1" connectable="0" parent="e_yes">
    <mxGeometry x="-0.9" relative="1" as="geometry"/>
  </mxCell>
  <mxCell id="e_no" value="No" style="edgeStyle=orthogonalEdgeStyle;" edge="1" parent="lane_a" source="q" target="fix">
    <mxGeometry relative="1" as="geometry"/>
  </mxCell>
  <mxCell id="e_no_lbl" value="ignored child" style="edgeLabel;html=1;" vertex="1" connectable="0" parent="e_no">
    <mxGeometry x="-0.9" relative="1" as="geometry"/>
  </mxCell>
</root></mxGraphModel></diagram></mxfile>"#;
    let flow = read_drawio(xml).map_err(|e| format!("edgeLabel fixture import failed: {e}"))?;
    flow.check_invariants()?;
    let label_to = |text: &str| -> Option<String> {
        let target = flow.steps.iter().find(|s| s.text == text)?;
        flow.lines
            .iter()
            .find(|l| l.to.step == target.id)
            .and_then(|l| l.label.clone())
    };
    check(
        label_to("Archive").as_deref() == Some("Yes"),
        format!(
            "child edgeLabel 'Yes' (HTML stripped) was not imported: {:?}",
            label_to("Archive")
        ),
    )?;
    check(
        label_to("Revise").as_deref() == Some("No"),
        format!(
            "edge value label should win over a child edgeLabel: {:?}",
            label_to("Revise")
        ),
    )?;
    check(
        !flow
            .steps
            .iter()
            .any(|s| s.text.contains("Yes") || s.text.contains("ignored")),
        "edgeLabel cells must not import as steps",
    )?;
    Ok(())
}

/// A Decision can span rows and lanes like Process: span edits grow it across lanes, switching a
/// spanned Process to Decision keeps the span, switching a spanned Decision to Start clears it,
/// and pasting a spanned Decision preserves its span while keeping invariants.
pub(crate) fn prop_decision_can_span() -> Result<(), String> {
    let base = new_flow("sop");
    let (lane0, lane1) = (base.lanes[0].id.clone(), base.lanes[1].id.clone());
    let (flow, Some(proc_id)) = place_step(&base, StepKind::Process, GridSlot::new(&lane0, 0, 0))
    else {
        return Err("failed to place process".to_owned());
    };
    let (flow, Some(dec_id)) = place_step(&flow, StepKind::Decision, GridSlot::new(&lane0, 0, 1))
    else {
        return Err("failed to place decision".to_owned());
    };
    let is_multi =
        |f: &flow_core::Flow, id: &str| f.steps.iter().any(|s| s.id == id && s.is_multi_row());

    let spanned_dec = set_step_end_lane(&flow, &dec_id, Some(&lane1));
    spanned_dec.check_invariants()?;
    check(
        is_multi(&spanned_dec, &dec_id),
        "set_step_end_lane must allow spanning a Decision across lanes",
    )?;
    let grown_dec = expand_step_row_span(&flow, &dec_id, 1);
    grown_dec.check_invariants()?;
    check(
        is_multi(&grown_dec, &dec_id),
        "expand_step_row_span must allow expanding a Decision across rows",
    )?;

    let spanned_proc = set_step_end_lane(&flow, &proc_id, Some(&lane1));
    spanned_proc.check_invariants()?;
    let switched = update_step_kind(&spanned_proc, &proc_id, StepKind::Decision);
    switched.check_invariants()?;
    check(
        is_multi(&switched, &proc_id),
        "switching a spanned Process to Decision must preserve the span",
    )?;
    let cleared = update_step_kind(&switched, &proc_id, StepKind::Start);
    cleared.check_invariants()?;
    check(
        !is_multi(&cleared, &proc_id),
        "switching a spanned Decision to Start must clear the span",
    )?;

    let ids: HashSet<String> = [dec_id.clone()].into_iter().collect();
    let clip = extract_clipboard(&spanned_dec, &ids).ok_or_else(|| "empty clipboard".to_owned())?;
    let (pasted, new_ids) = paste_clipboard(&spanned_dec, &clip, 1);
    pasted.check_invariants()?;
    check(
        !new_ids.is_empty() && new_ids.iter().all(|id| is_multi(&pasted, id)),
        "pasting a spanned Decision onto source lanes must preserve its span",
    )?;
    Ok(())
}
