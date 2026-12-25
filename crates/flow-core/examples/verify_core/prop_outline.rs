//! Property checks for deterministic start-to-finish outline projection (`project_flow_outline`)
//! and single-column lane movement (`move_step_to_lane`).

use std::collections::HashSet;

use flow_core::{
    AuditSeverity, End, GridSlot, MAX_LABEL_OFFSET_PX, Point, StepKind, Waypoint, add_line,
    audit_flow, estimate_line_label_box, expand_step_lane_span, label_overlaps_path,
    line_label_center_with_offset, load_flow_bytes, load_workbook_bytes, move_step_to_lane,
    new_flow, place_step, project_flow_outline, read_drawio, read_vsdx, sample_flow, set_label,
    set_line_label_offset, swap_steps, write_drawio, write_jalur_json, write_vsdx,
};

use crate::check;

pub(crate) fn verify_outline_and_lane_moves() -> Result<(), String> {
    verify_sample_flow_outline()?;
    verify_diamond_merge_and_disconnected()?;
    verify_move_step_to_lane()?;
    verify_swap_steps()?;
    verify_line_label_placement_and_roundtrip()?;
    verify_iso5807_audit_and_jalur_json()?;
    Ok(())
}

fn verify_sample_flow_outline() -> Result<(), String> {
    let flow = sample_flow();
    let outline = project_flow_outline(&flow);
    check(
        outline.disconnected.is_empty(),
        "sample flow should have no disconnected steps",
    )?;
    check(
        outline.steps.len() == flow.steps.len(),
        "sample flow outline must include every step exactly once",
    )?;

    let titles: Vec<&str> = outline
        .steps
        .iter()
        .filter_map(|row| flow.steps.iter().find(|s| s.id == row.step_id))
        .map(|s| s.text.as_str())
        .collect();
    check(
        titles
            == vec![
                "Start",
                "Prepare request",
                "Review request",
                "Complete?",
                "Approve request",
                "End",
            ],
        format!("unexpected sample outline order: {titles:?}"),
    )?;

    let decision_row = outline
        .steps
        .iter()
        .find(|row| {
            flow.steps
                .iter()
                .any(|s| s.id == row.step_id && s.kind == StepKind::Decision)
        })
        .ok_or_else(|| "missing decision row in sample outline".to_owned())?;
    check(
        decision_row.next.len() == 2,
        format!(
            "expected 2 outgoing edges on Decision, got {}",
            decision_row.next.len()
        ),
    )?;
    check(
        decision_row.next[0].label.as_deref() == Some("Yes") && !decision_row.next[0].is_loop,
        format!(
            "first branch should be forward Yes, got {:?}",
            decision_row.next[0]
        ),
    )?;
    check(
        decision_row.next[1].label.as_deref() == Some("No") && decision_row.next[1].is_loop,
        format!(
            "second branch should be loop No, got {:?}",
            decision_row.next[1]
        ),
    )?;
    Ok(())
}

fn verify_diamond_merge_and_disconnected() -> Result<(), String> {
    let flow = new_flow("Diamond");
    let l0 = flow.lanes[0].id.clone();
    let l1 = flow.lanes[1].id.clone();

    let (flow, Some(start_id)) = place_step(&flow, StepKind::Start, GridSlot::new(&l0, 0, 0))
    else {
        return Err("failed placing Start".to_owned());
    };
    let (flow, Some(dec_id)) = place_step(&flow, StepKind::Decision, GridSlot::new(&l0, 0, 1))
    else {
        return Err("failed placing Decision".to_owned());
    };
    let (flow, Some(yes_id)) = place_step(&flow, StepKind::Process, GridSlot::new(&l0, 0, 2))
    else {
        return Err("failed placing Yes branch".to_owned());
    };
    let (flow, Some(no_id)) = place_step(&flow, StepKind::Process, GridSlot::new(&l1, 0, 2)) else {
        return Err("failed placing No branch".to_owned());
    };
    let (flow, Some(merge_id)) = place_step(&flow, StepKind::Process, GridSlot::new(&l0, 0, 3))
    else {
        return Err("failed placing Merge".to_owned());
    };
    let (flow, Some(end_id)) = place_step(&flow, StepKind::End, GridSlot::new(&l0, 0, 4)) else {
        return Err("failed placing End".to_owned());
    };
    let (flow, Some(orphan_late)) = place_step(&flow, StepKind::Process, GridSlot::new(&l1, 0, 4))
    else {
        return Err("failed placing late orphan".to_owned());
    };
    let (flow, Some(orphan_early)) = place_step(&flow, StepKind::Process, GridSlot::new(&l1, 0, 1))
    else {
        return Err("failed placing early orphan".to_owned());
    };

    let (flow, _) = add_line(&flow, End::auto(&start_id), End::auto(&dec_id));
    let (flow, Some(l_no)) = add_line(&flow, End::auto(&dec_id), End::auto(&no_id)) else {
        return Err("failed adding No edge".to_owned());
    };
    let flow = set_label(&flow, &l_no, Some("No".to_owned()));
    let (flow, Some(l_yes)) = add_line(&flow, End::auto(&dec_id), End::auto(&yes_id)) else {
        return Err("failed adding Yes edge".to_owned());
    };
    let flow = set_label(&flow, &l_yes, Some("Yes".to_owned()));
    let (flow, _) = add_line(&flow, End::auto(&yes_id), End::auto(&merge_id));
    let (flow, _) = add_line(&flow, End::auto(&no_id), End::auto(&merge_id));
    let (flow, _) = add_line(&flow, End::auto(&merge_id), End::auto(&end_id));

    let outline = project_flow_outline(&flow);
    check(
        outline.steps.first().map(|r| r.step_id.as_str()) == Some(start_id.as_str()),
        "Start must be first in outline",
    )?;
    check(
        outline.steps.last().map(|r| r.step_id.as_str()) == Some(end_id.as_str()),
        "End must be last in reachable outline",
    )?;

    // No branch merges into Merge without forming a cycle -> must NOT be tagged as loop.
    let no_row = outline
        .steps
        .iter()
        .find(|r| r.step_id == no_id)
        .ok_or_else(|| "missing No row".to_owned())?;
    check(
        no_row.next.len() == 1 && !no_row.next[0].is_loop,
        format!(
            "diamond merge edge must not be marked as loop: {:?}",
            no_row.next
        ),
    )?;

    // Disconnected steps appear in deterministic grid order (col, lane, track).
    let disc_ids: Vec<&str> = outline
        .disconnected
        .iter()
        .map(|r| r.step_id.as_str())
        .collect();
    check(
        disc_ids == vec![orphan_early.as_str(), orphan_late.as_str()],
        format!("unexpected disconnected order: {disc_ids:?}"),
    )?;

    // Every step appears exactly once across steps + disconnected.
    let mut seen: HashSet<&str> = HashSet::new();
    for r in outline.steps.iter().chain(outline.disconnected.iter()) {
        check(
            seen.insert(r.step_id.as_str()),
            format!("duplicate step in outline: {}", r.step_id),
        )?;
    }
    check(
        seen.len() == flow.steps.len(),
        "outline did not cover all steps",
    )?;
    Ok(())
}

fn verify_move_step_to_lane() -> Result<(), String> {
    let flow = new_flow("Move Lane");
    let l0 = flow.lanes[0].id.clone();
    let l1 = flow.lanes[1].id.clone();

    let (flow, Some(s1)) = place_step(&flow, StepKind::Process, GridSlot::new(&l0, 0, 1)) else {
        return Err("failed placing s1".to_owned());
    };
    let (flow, Some(blocker)) = place_step(&flow, StepKind::Process, GridSlot::new(&l1, 0, 1))
    else {
        return Err("failed placing blocker".to_owned());
    };
    let (flow, Some(unrelated)) = place_step(&flow, StepKind::Process, GridSlot::new(&l0, 0, 2))
    else {
        return Err("failed placing unrelated".to_owned());
    };

    // Target (l1, track 0, col 1) is occupied by blocker -> s1 moves to (l1, track 1, col 1)
    // without disturbing unrelated step's column.
    let moved = move_step_to_lane(&flow, &s1, &l1);
    moved.check_invariants()?;
    let s1_after = moved
        .steps
        .iter()
        .find(|s| s.id == s1)
        .ok_or_else(|| "missing s1 after move_step_to_lane".to_owned())?;
    let unrelated_after = moved
        .steps
        .iter()
        .find(|s| s.id == unrelated)
        .ok_or_else(|| "missing unrelated after move_step_to_lane".to_owned())?;
    let blocker_after = moved
        .steps
        .iter()
        .find(|s| s.id == blocker)
        .ok_or_else(|| "missing blocker after move_step_to_lane".to_owned())?;

    check(
        s1_after.lane == l1 && s1_after.col == 1 && s1_after.track == 1,
        format!(
            "expected s1 at ({l1}, track 1, col 1), got ({}, {}, {})",
            s1_after.lane, s1_after.track, s1_after.col
        ),
    )?;
    check(
        unrelated_after.col == 2 && blocker_after.col == 1 && blocker_after.track == 0,
        "move_step_to_lane disturbed unrelated steps",
    )?;

    // Multi-lane span collapses cleanly when changing Role from the sidebar.
    let spanned = expand_step_lane_span(&flow, &unrelated, 1);
    let collapsed = move_step_to_lane(&spanned, &unrelated, &l1);
    collapsed.check_invariants()?;
    let u_collapsed = collapsed
        .steps
        .iter()
        .find(|s| s.id == unrelated)
        .ok_or_else(|| "missing unrelated after span collapse".to_owned())?;
    check(
        u_collapsed.lane == l1 && u_collapsed.end_lane.is_none() && u_collapsed.col == 2,
        "multi-lane step did not collapse cleanly to target lane",
    )?;

    Ok(())
}

fn verify_swap_steps() -> Result<(), String> {
    let flow = sample_flow();
    let prep = flow
        .steps
        .iter()
        .find(|s| s.text == "Prepare request")
        .ok_or_else(|| "missing Prepare request".to_owned())?;
    let rev = flow
        .steps
        .iter()
        .find(|s| s.text == "Review request")
        .ok_or_else(|| "missing Review request".to_owned())?;
    let prep_lane = prep.lane.clone();
    let rev_lane = rev.lane.clone();
    let prep_col = prep.col;
    let rev_col = rev.col;

    let swapped = swap_steps(&flow, &prep.id, &rev.id);
    swapped.check_invariants()?;

    // Roles (swimlanes) stay with each step while columns and execution order swap.
    let prep_after = swapped
        .steps
        .iter()
        .find(|s| s.id == prep.id)
        .ok_or_else(|| "missing prep after swap".to_owned())?;
    let rev_after = swapped
        .steps
        .iter()
        .find(|s| s.id == rev.id)
        .ok_or_else(|| "missing rev after swap".to_owned())?;
    check(
        prep_after.lane == prep_lane && prep_after.col == rev_col,
        "Prepare request should keep its lane and move to Review request's column",
    )?;
    check(
        rev_after.lane == rev_lane && rev_after.col == prep_col,
        "Review request should keep its lane and move to Prepare request's column",
    )?;
    check(
        rev_after.number == "1" && prep_after.number == "2",
        format!(
            "numbered steps should swap numbers, got rev={}, prep={}",
            rev_after.number, prep_after.number
        ),
    )?;

    let outline = project_flow_outline(&swapped);
    let titles: Vec<&str> = outline
        .steps
        .iter()
        .filter_map(|r| swapped.steps.iter().find(|s| s.id == r.step_id))
        .map(|s| s.text.as_str())
        .collect();
    check(
        titles
            == vec![
                "Start",
                "Review request",
                "Prepare request",
                "Complete?",
                "Approve request",
                "End",
            ],
        format!("unexpected swapped outline order: {titles:?}"),
    )?;
    Ok(())
}

fn verify_line_label_placement_and_roundtrip() -> Result<(), String> {
    let (w, h) = estimate_line_label_box("Yes", 10.0, false);

    // 1. Horizontal first segment places label cleanly above the line without overlapping it.
    let horiz = [Point::new(100.0, 200.0), Point::new(220.0, 200.0)];
    let h_center = line_label_center_with_offset(&horiz, w, h, None)
        .ok_or_else(|| "missing horiz label center".to_owned())?;
    check(
        h_center.y < 200.0 - h / 2.0,
        format!(
            "horizontal label should sit above line, got y={}",
            h_center.y
        ),
    )?;
    check(
        !label_overlaps_path(&horiz, h_center, w, h),
        "default horizontal label should not overlap connector path",
    )?;

    // Dragging the label down onto the horizontal stroke triggers overlap knockout detection.
    let on_line = line_label_center_with_offset(&horiz, w, h, Some(Waypoint::new(0, 11)))
        .ok_or_else(|| "missing offset label center".to_owned())?;
    check(
        label_overlaps_path(&horiz, on_line, w, h),
        "label dragged onto horizontal stroke should report overlap",
    )?;

    // 2. Vertical first segment places label cleanly to the right without overlapping it.
    let vert = [Point::new(200.0, 100.0), Point::new(200.0, 220.0)];
    let v_center = line_label_center_with_offset(&vert, w, h, None)
        .ok_or_else(|| "missing vert label center".to_owned())?;
    check(
        v_center.x > 200.0 + w / 2.0,
        format!(
            "vertical label should sit right of line, got x={}",
            v_center.x
        ),
    )?;
    check(
        !label_overlaps_path(&vert, v_center, w, h),
        "default vertical label should not overlap connector path",
    )?;

    // 3. set_line_label_offset clamping, zero normalization, clear-on-empty-label, and round-trip.
    let flow = sample_flow();
    let labeled_id = flow
        .lines
        .iter()
        .find(|l| l.label.as_deref() == Some("Yes"))
        .map(|l| l.id.clone())
        .ok_or_else(|| "missing Yes connector in sample flow".to_owned())?;

    let clamped = set_line_label_offset(&flow, &labeled_id, Some(Waypoint::new(999, -999)));
    let clamped_off = clamped
        .lines
        .iter()
        .find(|l| l.id == labeled_id)
        .and_then(|l| l.label_offset);
    check(
        clamped_off == Some(Waypoint::new(MAX_LABEL_OFFSET_PX, -MAX_LABEL_OFFSET_PX)),
        format!("expected clamped offset, got {clamped_off:?}"),
    )?;

    let zeroed = set_line_label_offset(&clamped, &labeled_id, Some(Waypoint::new(0, 0)));
    check(
        zeroed
            .lines
            .iter()
            .find(|l| l.id == labeled_id)
            .and_then(|l| l.label_offset)
            .is_none(),
        "(0, 0) label offset must normalize to None",
    )?;

    let moved = set_line_label_offset(&flow, &labeled_id, Some(Waypoint::new(14, -22)));
    let cleared = set_label(&moved, &labeled_id, None);
    check(
        cleared
            .lines
            .iter()
            .find(|l| l.id == labeled_id)
            .and_then(|l| l.label_offset)
            .is_none(),
        "clearing connector label text must clear custom label_offset",
    )?;

    // Round-trip through .drawio (including labelBackgroundColor=none and <mxPoint as="offset"/>).
    let drawio_xml = write_drawio(&moved);
    check(
        drawio_xml.contains("labelBackgroundColor=none;")
            && drawio_xml.contains("simpulLabelOffset=14,-22;")
            && drawio_xml.contains(r#"as="offset""#),
        "draw.io export must emit transparent beside-line background, offset point, and simpulLabelOffset",
    )?;
    let from_drawio = read_drawio(&drawio_xml)
        .map_err(|e| format!("read_drawio failed after label offset export: {e}"))?;
    let drawio_off = from_drawio
        .lines
        .iter()
        .find(|l| l.id == labeled_id)
        .and_then(|l| l.label_offset);
    check(
        drawio_off == Some(Waypoint::new(14, -22)),
        format!("draw.io round-trip lost label_offset: {drawio_off:?}"),
    )?;

    // Round-trip through .vsdx.
    let vsdx_bytes = write_vsdx(&moved).map_err(|e| format!("write_vsdx failed: {e}"))?;
    let from_vsdx =
        read_vsdx(&vsdx_bytes).map_err(|e| format!("read_vsdx failed after label offset: {e}"))?;
    let vsdx_off = from_vsdx
        .lines
        .iter()
        .find(|l| l.id == labeled_id)
        .and_then(|l| l.label_offset);
    check(
        vsdx_off == Some(Waypoint::new(14, -22)),
        format!("vsdx round-trip lost label_offset: {vsdx_off:?}"),
    )?;
    Ok(())
}

fn verify_iso5807_audit_and_jalur_json() -> Result<(), String> {
    let sample = sample_flow();
    let sample_audit = audit_flow(&sample);
    check(
        sample_audit.is_clean(),
        format!(
            "sample_flow should pass ISO 5807 audit cleanly, got {:?}",
            sample_audit.diagnostics
        ),
    )?;

    // Build a deliberately flawed flow: unlabeled Decision with 1 exit + dead-end + unreachable step.
    let f = new_flow("Audit");
    let l0 = f.lanes[0].id.clone();
    let l1 = f.lanes[1].id.clone();
    let (f, Some(s_start)) = place_step(&f, StepKind::Start, GridSlot::new(&l0, 0, 0)) else {
        return Err("failed placing audit Start".to_owned());
    };
    let (f, Some(s_dec)) = place_step(&f, StepKind::Decision, GridSlot::new(&l0, 0, 1)) else {
        return Err("failed placing audit Decision".to_owned());
    };
    let (f, Some(s_dead)) = place_step(&f, StepKind::Process, GridSlot::new(&l0, 0, 2)) else {
        return Err("failed placing audit dead-end".to_owned());
    };
    let (f, Some(s_orphan)) = place_step(&f, StepKind::Process, GridSlot::new(&l1, 0, 1)) else {
        return Err("failed placing audit orphan".to_owned());
    };
    let (f, Some(_)) = place_step(&f, StepKind::End, GridSlot::new(&l0, 0, 3)) else {
        return Err("failed placing audit End".to_owned());
    };
    let (f, _) = add_line(&f, End::auto(&s_start), End::auto(&s_dec));
    let (f, _) = add_line(&f, End::auto(&s_dec), End::auto(&s_dead));

    let audit = audit_flow(&f);
    check(
        audit.error_count() >= 3 && audit.warning_count() >= 2,
        format!(
            "expected >=3 errors and >=2 warnings on flawed flow, got err={} warn={} ({:?})",
            audit.error_count(),
            audit.warning_count(),
            audit.diagnostics
        ),
    )?;
    check(
        audit.diagnostics.iter().any(|d| {
            d.severity == AuditSeverity::Error && d.step_id.as_deref() == Some(s_dec.as_str())
        }),
        "expected Decision error diagnostic tied to decision step_id",
    )?;
    check(
        audit.diagnostics.iter().any(|d| {
            d.severity == AuditSeverity::Warning && d.step_id.as_deref() == Some(s_orphan.as_str())
        }),
        "expected unreachable warning tied to orphan step_id",
    )?;

    // Round-trip sample_flow through jalur DiagramSpec JSON.
    let jalur_json =
        write_jalur_json(&sample).map_err(|e| format!("write_jalur_json failed: {e}"))?;
    let reloaded = load_flow_bytes(jalur_json.as_bytes())
        .map_err(|e| format!("load_flow_bytes(jalur JSON) failed: {e}"))?;
    reloaded
        .check_invariants()
        .map_err(|e| format!("reloaded jalur flow invariant failed: {e}"))?;
    check(
        reloaded.lanes.len() == sample.lanes.len()
            && reloaded.steps.len() == sample.steps.len()
            && reloaded.lines.len() == sample.lines.len(),
        format!(
            "jalur round-trip count mismatch: lanes {} vs {}, steps {} vs {}, lines {} vs {}",
            reloaded.lanes.len(),
            sample.lanes.len(),
            reloaded.steps.len(),
            sample.steps.len(),
            reloaded.lines.len(),
            sample.lines.len()
        ),
    )?;
    check(
        audit_flow(&reloaded).is_clean(),
        format!(
            "reloaded sample jalur flow should still pass ISO 5807 audit, got {:?}",
            audit_flow(&reloaded).diagnostics
        ),
    )?;

    // Verify workbook loader + unpinned col assignment from a jalur DiagramSpec JSON sample.
    let unpinned_json = r#"{
        "title": "Expense Approval SOP",
        "direction": "Horizontal",
        "metadata": { "document_id": "SOP-FIN-01" },
        "lanes": [
            { "id": "req", "title": "Requester" },
            { "id": "fin", "title": "Finance" }
        ],
        "nodes": [
            { "id": "start", "lane": 0, "kind": "Start", "label": "Start" },
            { "id": "submit", "lane": 0, "kind": "Process", "label": "Submit Claim" },
            { "id": "approve", "lane": 1, "kind": "Decision", "label": "Approved?" },
            { "id": "pay", "lane": 1, "kind": "Document", "label": "Pay" },
            { "id": "end", "lane": 1, "kind": "End", "label": "End" }
        ],
        "edges": [
            { "id": "e1", "from": 0, "to": 1, "label": "" },
            { "id": "e2", "from": 1, "to": 2, "label": "" },
            { "id": "e3", "from": 2, "to": 3, "label": "Yes" },
            { "id": "e4", "from": 2, "to": 1, "label": "No" },
            { "id": "e5", "from": 3, "to": 4, "label": "" }
        ]
    }"#;
    let wb = load_workbook_bytes(unpinned_json.as_bytes())
        .map_err(|e| format!("load_workbook_bytes(unpinned jalur JSON) failed: {e}"))?;
    let active = wb
        .active_flow()
        .ok_or_else(|| "jalur workbook missing active sheet".to_owned())?;
    check(
        active.fields.get("code").map(String::as_str) == Some("SOP-FIN-01")
            && active.steps.len() == 5
            && active.lines.len() == 5
            && audit_flow(active).is_clean(),
        format!(
            "unpinned jalur JSON import mismatch: code={:?}, steps={}, lines={}, audit={:?}",
            active.fields.get("code"),
            active.steps.len(),
            active.lines.len(),
            audit_flow(active).diagnostics
        ),
    )?;
    Ok(())
}
