//! Live CLI verification for strict-grid `flow-core` exports, routing, crossing hops,
//! grid layout edits, legacy quantization, undo history coalescing, and SVG logo parsing.

mod artifacts;
mod conformance;
mod conformance_multilane;
mod perf_budget;
mod prop_decision;
mod prop_export;
mod prop_features;
mod prop_hardening;
mod prop_layout;
mod prop_opc;
mod prop_outline;
mod prop_regressions;
mod prop_span;
mod properties;
mod soak;
mod workbook;

use std::collections::HashSet;
use std::env;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use flow_core::{
    DocumentStyle, End, GridSlot, History, Lane, OccupiedSegment, Point, RawPlacedStep, Rect, Side,
    StepKind, TextStyle, add_lane, add_line, chain_step, chain_step_same_lane, compact_grid,
    connect_toward, delete_column, document_box_rect, insert_column, insert_lane_at, layout_flow,
    line_hops, load_flow_bytes, load_workbook_bytes, move_step_to_new_column,
    move_step_to_new_track, move_step_to_slot, move_steps_by_delta, new_flow, path_through,
    place_step, place_step_in_new_column, place_step_in_new_track, quantize_steps_to_grid,
    reconnect_line, remove_items, remove_lane, renumber, reorder_lane, reset_line_sides,
    route_orthogonal_avoiding, sample_flow, set_document, set_document_style, set_line_sides,
    shows_number, simplify, step_at_slot, step_visual_bottom_rect, svg_path_with_hops,
    toggle_step_number, update_step_kind, update_step_text, write_drawio, write_pdf, write_png,
    write_svg, write_vsdx,
};

pub(crate) fn check(cond: bool, msg: impl Into<String>) -> Result<(), String> {
    if cond { Ok(()) } else { Err(msg.into()) }
}

pub(crate) fn is_orthogonal(points: &[Point]) -> bool {
    points.len() >= 2
        && points
            .windows(2)
            .all(|pair| (pair[0].x - pair[1].x).abs() < 0.5 || (pair[0].y - pair[1].y).abs() < 0.5)
}

fn segment_intersects_rect(a: Point, b: Point, rect: Rect) -> bool {
    let min_x = a.x.min(b.x);
    let max_x = a.x.max(b.x);
    let min_y = a.y.min(b.y);
    let max_y = a.y.max(b.y);
    if (a.y - b.y).abs() < 0.5 {
        a.y > rect.y + 1.0
            && a.y < rect.bottom() - 1.0
            && max_x > rect.x + 1.0
            && min_x < rect.right() - 1.0
    } else if (a.x - b.x).abs() < 0.5 {
        a.x > rect.x + 1.0
            && a.x < rect.right() - 1.0
            && max_y > rect.y + 1.0
            && min_y < rect.bottom() - 1.0
    } else {
        true
    }
}

fn verify_routing_and_hops() -> Result<(), String> {
    let blocker = Rect::new(250.0, 110.0, 120.0, 80.0);
    let avoided = route_orthogonal_avoiding(
        Point::new(100.0, 150.0),
        Side::Right,
        Point::new(500.0, 150.0),
        Side::Left,
        &[blocker],
        &[],
    );
    check(
        is_orthogonal(&avoided),
        "obstacle-avoiding path is not orthogonal",
    )?;
    for pair in avoided.windows(2) {
        check(
            !segment_intersects_rect(pair[0], pair[1], blocker),
            format!(
                "routed segment {:?}->{:?} intersected blocker",
                pair[0], pair[1]
            ),
        )?;
    }

    let occupied = vec![OccupiedSegment {
        a: Point::new(300.0, 100.0),
        b: Point::new(300.0, 260.0),
        horizontal: false,
    }];
    let separated = route_orthogonal_avoiding(
        Point::new(180.0, 120.0),
        Side::Right,
        Point::new(420.0, 240.0),
        Side::Left,
        &[],
        &occupied,
    );
    check(
        is_orthogonal(&separated),
        "track-separated path is not orthogonal",
    )?;
    let shares_occupied = separated
        .windows(2)
        .any(|pair| (pair[0].x - pair[1].x).abs() < 0.5 && (pair[0].x - 300.0).abs() < 1.0);
    check(
        !shares_occupied,
        "router did not separate parallel track from occupied vertical channel",
    )?;

    for bends in [
        vec![Point::new(260.0, 200.0)],
        vec![Point::new(260.0, 200.0), Point::new(340.0, 200.0)],
    ] {
        let bent = path_through(
            Point::new(100.0, 120.0),
            Side::Right,
            &bends,
            Point::new(440.0, 260.0),
            Side::Left,
        );
        check(
            is_orthogonal(&bent),
            format!("path_through not orthogonal for bends {bends:?}: {bent:?}"),
        )?;
    }

    let simplified = simplify(&[
        Point::new(0.0, 0.0),
        Point::new(50.0, 0.0),
        Point::new(100.0, 0.0),
        Point::new(100.0, 50.0),
    ]);
    check(
        simplified.len() == 3,
        format!("simplify expected 3 points, got {}", simplified.len()),
    )?;

    let crossing_paths = vec![
        vec![Point::new(100.0, 200.0), Point::new(300.0, 200.0)],
        vec![Point::new(200.0, 100.0), Point::new(200.0, 300.0)],
    ];
    let hops = line_hops(&crossing_paths);
    check(
        hops[0].is_empty() && hops[1].len() == 1,
        format!("unexpected crossing hops: {hops:?}"),
    )?;
    check(
        hops[1][0].at.distance(Point::new(200.0, 200.0)) < 0.5,
        "hop position did not match crossing intersection",
    )?;
    let svg = svg_path_with_hops(&crossing_paths[1], &hops[1]);
    check(
        svg.contains(" A4 4 "),
        format!("svg_path_with_hops did not emit arc command: {svg}"),
    )?;

    let touching_paths = vec![
        vec![Point::new(100.0, 200.0), Point::new(200.0, 200.0)],
        vec![Point::new(200.0, 200.0), Point::new(200.0, 300.0)],
    ];
    let touch_hops = line_hops(&touching_paths);
    check(
        touch_hops[0].is_empty() && touch_hops[1].is_empty(),
        "endpoint touch falsely created a crossing hop",
    )?;

    Ok(())
}

fn verify_edits_and_history() -> Result<(), String> {
    let base = new_flow("sop");
    base.check_invariants()?;
    let lane0 = base.lanes[0].id.clone();
    let lane1 = base.lanes[1].id.clone();

    let (flow, s1_opt) = place_step(&base, StepKind::Start, GridSlot::new(&lane0, 0, 0));
    let s1 = s1_opt.ok_or_else(|| "place_step failed on empty slot".to_owned())?;
    flow.check_invariants()?;

    // Reject duplicate slot placement.
    let (_, dup_opt) = place_step(&flow, StepKind::Process, GridSlot::new(&lane0, 0, 0));
    check(
        dup_opt.is_none(),
        "place_step allowed placing onto an occupied slot",
    )?;

    let (flow, s2_opt) = place_step(&flow, StepKind::Process, GridSlot::new(&lane0, 0, 1));
    let s2 = s2_opt.ok_or_else(|| "second place_step failed".to_owned())?;
    flow.check_invariants()?;

    // Verify swap when moving onto an occupied slot.
    let swapped = move_step_to_slot(&flow, &s1, GridSlot::new(&lane0, 0, 1));
    swapped.check_invariants()?;
    check(
        step_at_slot(&swapped, &GridSlot::new(&lane0, 0, 1)).is_some_and(|s| s.id == s1)
            && step_at_slot(&swapped, &GridSlot::new(&lane0, 0, 0)).is_some_and(|s| s.id == s2),
        "move_step_to_slot did not swap occupied slots",
    )?;

    // Verify direct spatial column & same-lane track placement/move/chaining edits.
    let (with_new_col, nc_opt) = place_step_in_new_column(&flow, StepKind::Process, &lane0, 0, 1);
    let nc_id = nc_opt.ok_or_else(|| "place_step_in_new_column failed".to_owned())?;
    with_new_col.check_invariants()?;
    check(
        step_at_slot(&with_new_col, &GridSlot::new(&lane0, 0, 1)).is_some_and(|s| s.id == nc_id)
            && step_at_slot(&with_new_col, &GridSlot::new(&lane0, 0, 2))
                .is_some_and(|s| s.id == s2),
        "place_step_in_new_column did not insert at col 1 and shift s2 to col 2",
    )?;
    let (with_top_track, tt_opt) =
        place_step_in_new_track(&with_new_col, StepKind::Decision, &lane0, 0, 1);
    let tt_id = tt_opt.ok_or_else(|| "place_step_in_new_track failed".to_owned())?;
    with_top_track.check_invariants()?;
    check(
        step_at_slot(&with_top_track, &GridSlot::new(&lane0, 0, 1)).is_some_and(|s| s.id == tt_id)
            && step_at_slot(&with_top_track, &GridSlot::new(&lane0, 1, 1))
                .is_some_and(|s| s.id == nc_id),
        "place_step_in_new_track did not open track 0 and shift existing steps down",
    )?;
    let moved_col = move_step_to_new_column(&flow, &s1, &lane0, 0, 2);
    moved_col.check_invariants()?;
    check(
        step_at_slot(&moved_col, &GridSlot::new(&lane0, 0, 0)).is_some_and(|s| s.id == s2)
            && step_at_slot(&moved_col, &GridSlot::new(&lane0, 0, 1)).is_some_and(|s| s.id == s1),
        "move_step_to_new_column did not move step and auto-collapse vacated column",
    )?;
    let moved_track = move_step_to_new_track(&flow, &s2, &lane0, 1, 0);
    moved_track.check_invariants()?;
    check(
        step_at_slot(&moved_track, &GridSlot::new(&lane0, 0, 0)).is_some_and(|s| s.id == s1)
            && step_at_slot(&moved_track, &GridSlot::new(&lane0, 1, 0)).is_some_and(|s| s.id == s2),
        "move_step_to_new_track did not move step to new bottom row in same lane",
    )?;
    let (same_lane_below, sl_below_opt) =
        chain_step_same_lane(&flow, &s1, true, StepKind::Process, Some("Alt".to_owned()));
    let sl_below = sl_below_opt.ok_or_else(|| "chain_step_same_lane below failed".to_owned())?;
    same_lane_below.check_invariants()?;
    check(
        step_at_slot(&same_lane_below, &GridSlot::new(&lane0, 1, 0))
            .is_some_and(|s| s.id == sl_below)
            && same_lane_below
                .lines
                .iter()
                .any(|l| l.from.step == s1 && l.to.step == sl_below),
        "chain_step_same_lane(below=true) did not create connected step on track 1 of same lane",
    )?;
    let (same_lane_above, sl_above_opt) =
        chain_step_same_lane(&flow, &s1, false, StepKind::Process, None);
    let sl_above = sl_above_opt.ok_or_else(|| "chain_step_same_lane above failed".to_owned())?;
    same_lane_above.check_invariants()?;
    check(
        step_at_slot(&same_lane_above, &GridSlot::new(&lane0, 0, 0))
            .is_some_and(|s| s.id == sl_above)
            && step_at_slot(&same_lane_above, &GridSlot::new(&lane0, 1, 0))
                .is_some_and(|s| s.id == s1),
        "chain_step_same_lane(below=false) did not open track 0 above source step in same lane",
    )?;

    // Verify ripple-insert when chaining right into an occupied column.
    let (chained1, s3_opt) = chain_step(&flow, &s2, Side::Right, StepKind::Process, None);
    let s3 = s3_opt.ok_or_else(|| "chain_step right failed".to_owned())?;
    chained1.check_invariants()?;
    let (chained2, s4_opt) = chain_step(&chained1, &s2, Side::Right, StepKind::Process, None);
    let s4 = s4_opt.ok_or_else(|| "ripple chain_step right failed".to_owned())?;
    chained2.check_invariants()?;
    let s3_after = chained2
        .steps
        .iter()
        .find(|s| s.id == s3)
        .ok_or_else(|| "missing s3 after ripple".to_owned())?;
    let s4_after = chained2
        .steps
        .iter()
        .find(|s| s.id == s4)
        .ok_or_else(|| "missing s4 after ripple".to_owned())?;
    check(
        s4_after.col == 2 && s3_after.col == 3,
        format!(
            "ripple chain_step expected s4 at col 2 and s3 shifted to col 3, got {} and {}",
            s4_after.col, s3_after.col
        ),
    )?;

    // Verify insert_column, delete_column, and compact_grid.
    let inserted_col = insert_column(&chained2, 1);
    inserted_col.check_invariants()?;
    let compacted = compact_grid(&inserted_col);
    compacted.check_invariants()?;
    check(
        compacted.steps.iter().map(|s| s.col).max() == Some(3),
        "compact_grid did not remove empty inserted column",
    )?;
    let deleted_col = delete_column(&compacted, 3);
    deleted_col.check_invariants()?;
    check(
        !deleted_col.steps.iter().any(|s| s.id == s3),
        "delete_column did not remove step in deleted column",
    )?;

    // Verify multi-step delta move.
    let batch_ids = HashSet::from([s2.clone(), s4.clone()]);
    let shifted_batch = move_steps_by_delta(&deleted_col, &batch_ids, 1, 0);
    shifted_batch.check_invariants()?;
    check(
        shifted_batch
            .steps
            .iter()
            .filter(|s| batch_ids.contains(&s.id))
            .all(|s| s.lane == lane1),
        "move_steps_by_delta did not shift selected batch to next lane",
    )?;

    // Verify grid connect_toward and self-loop rejection.
    let (conn_flow, conn_line) = connect_toward(&chained2, &s1, Side::Right);
    conn_flow.check_invariants()?;
    check(
        conn_line.is_some(),
        "connect_toward did not connect to right neighbor",
    )?;
    let (_, self_loop) = add_line(&conn_flow, End::auto(&s2), End::auto(&s2));
    check(self_loop.is_none(), "add_line allowed self-loop")?;

    // Verify optional port-side overrides and reset.
    let first_line_id = conn_flow
        .lines
        .first()
        .map(|l| l.id.clone())
        .ok_or_else(|| "expected at least one line".to_owned())?;
    let overridden = set_line_sides(
        &conn_flow,
        &first_line_id,
        Some(Side::Bottom),
        Some(Side::Top),
    );
    overridden.check_invariants()?;
    let reset = reset_line_sides(&overridden, &first_line_id);
    reset.check_invariants()?;
    check(
        reset
            .lines
            .iter()
            .find(|l| l.id == first_line_id)
            .is_some_and(|l| l.from.side.is_none() && l.to.side.is_none()),
        "reset_line_sides did not clear port overrides",
    )?;

    let reconnected = reconnect_line(&overridden, &first_line_id, End::auto(&s1), End::auto(&s1));
    reconnected.check_invariants()?;

    // Verify lane operations (insert, reorder, remove).
    let with_lane = add_lane(&overridden, "Extra Lane");
    with_lane.check_invariants()?;
    let (inserted_flow, inserted_id) = insert_lane_at(&with_lane, 1, "Inserted Middle");
    inserted_flow.check_invariants()?;
    check(
        inserted_flow.lanes.get(1).map(|l| l.id.as_str()) == Some(inserted_id.as_str()),
        "insert_lane_at did not insert at requested index",
    )?;
    let reordered_direct = reorder_lane(&inserted_flow, &inserted_id, 0);
    reordered_direct.check_invariants()?;
    check(
        reordered_direct.lanes.first().map(|l| l.id.as_str()) == Some(inserted_id.as_str()),
        "reorder_lane did not move lane to index 0",
    )?;

    // Verify automatic dynamic port resolution when target moves straight below source.
    let dyn_base = new_flow("sop");
    let dl0 = dyn_base.lanes[0].id.clone();
    let dl1 = dyn_base.lanes[1].id.clone();
    let (f_a, id_a_opt) = place_step(&dyn_base, StepKind::Start, GridSlot::new(&dl0, 0, 0));
    let id_a = id_a_opt.ok_or_else(|| "dyn place_step a failed".to_owned())?;
    let (f_b, id_b_opt) = place_step(&f_a, StepKind::Process, GridSlot::new(&dl0, 0, 1));
    let id_b = id_b_opt.ok_or_else(|| "dyn place_step b failed".to_owned())?;
    let (f_c, line_ab) = add_line(&f_b, End::auto(&id_a), End::auto(&id_b));
    check(line_ab.is_some(), "expected dynamic port line")?;
    let dyn_flow = move_step_to_slot(&f_c, &id_b, GridSlot::new(&dl1, 0, 0));
    dyn_flow.check_invariants()?;
    let dyn_layout = layout_flow(&dyn_flow);
    let &(from_s, to_s) = dyn_layout
        .resolved_ends
        .first()
        .ok_or_else(|| "missing resolved end".to_owned())?;
    check(
        from_s == Side::Bottom && to_s == Side::Top,
        format!(
            "expected automatic Bottom -> Top when target is in same col below source, got {from_s:?} -> {to_s:?}"
        ),
    )?;

    // Verify document policy, lane auto-fit for document callout, and stacked multi-document style.
    let no_doc_start = set_document(&dyn_flow, &id_a, Some("Should Not Attach".to_owned()));
    check(
        no_doc_start
            .steps
            .iter()
            .find(|s| s.id == id_a)
            .is_some_and(|s| s.document.is_none()),
        "Start shape unexpectedly accepted a document callout",
    )?;
    let with_doc_proc = set_document(&dyn_flow, &id_b, Some("Spec Sheet".to_owned()));
    let with_multi_doc = set_document_style(&with_doc_proc, &id_b, DocumentStyle::Multiple);
    with_multi_doc.check_invariants()?;
    let doc_layout = layout_flow(&with_multi_doc);
    let doc_rect = doc_layout
        .step_rect(&id_b)
        .ok_or_else(|| "missing doc step rect".to_owned())?;
    let doc_lane = doc_layout
        .frame
        .lanes
        .iter()
        .find(|l| l.id == dl1)
        .ok_or_else(|| "missing doc lane".to_owned())?;
    check(
        document_box_rect(doc_rect, Some("Spec Sheet")).bottom() <= doc_lane.rect.bottom(),
        "auto-computed lane height did not fit attached document callout",
    )?;

    // Verify Decision defaults to unnumbered and supports optional numbering toggle.
    let (dec_flow, dec_opt) = place_step(&dyn_flow, StepKind::Decision, GridSlot::new(&dl1, 0, 2));
    let dec_id = dec_opt.ok_or_else(|| "missing decision step".to_owned())?;
    let dec_default = dec_flow
        .steps
        .iter()
        .find(|s| s.id == dec_id)
        .ok_or_else(|| "missing decision step".to_owned())?;
    check(
        !shows_number(dec_default),
        "new Decision shape should start unnumbered by default",
    )?;
    let dec_renumbered = renumber(&dec_flow);
    check(
        dec_renumbered
            .steps
            .iter()
            .find(|s| s.id == dec_id)
            .is_some_and(|s| !shows_number(s)),
        "renumber should keep unnumbered Decision unnumbered",
    )?;
    let dec_on = toggle_step_number(&dec_flow, &dec_id);
    check(
        dec_on
            .steps
            .iter()
            .find(|s| s.id == dec_id)
            .is_some_and(shows_number),
        "toggle_step_number ON did not enable Decision numbering",
    )?;
    let dec_off = toggle_step_number(&dec_on, &dec_id);
    check(
        dec_off
            .steps
            .iter()
            .find(|s| s.id == dec_id)
            .is_some_and(|s| !shows_number(s)),
        "toggle_step_number OFF did not disable Decision numbering",
    )?;

    let switched_to_end = update_step_kind(&with_multi_doc, &id_b, StepKind::End);
    switched_to_end.check_invariants()?;
    check(
        switched_to_end
            .steps
            .iter()
            .find(|s| s.id == id_b)
            .is_some_and(|s| {
                s.document.is_none()
                    && s.document_style == DocumentStyle::Single
                    && s.number.is_empty()
            }),
        "Switching Process to End did not clear document, document_style, and number",
    )?;

    // Verify freeform pixel-placed steps quantize cleanly onto the strict grid.
    let q_lanes = vec![
        Lane {
            id: "l0".to_owned(),
            name: "A".to_owned(),
            style: TextStyle::default(),
        },
        Lane {
            id: "l1".to_owned(),
            name: "B".to_owned(),
            style: TextStyle::default(),
        },
    ];
    let quantized = quantize_steps_to_grid(
        &q_lanes,
        vec![
            RawPlacedStep {
                id: "s1".to_owned(),
                number: String::new(),
                kind: StepKind::Start,
                text: "Start".to_owned(),
                lane: "l0".to_owned(),
                end_lane: None,
                center_x: 200.0,
                center_y: 115.0,
                document: None,
                document_style: DocumentStyle::Single,
                explicit_col: None,
                explicit_track: None,
                explicit_end_track: None,
                style: TextStyle::default(),
            },
            RawPlacedStep {
                id: "s2".to_owned(),
                number: "1".to_owned(),
                kind: StepKind::Process,
                text: "Work".to_owned(),
                lane: "l0".to_owned(),
                end_lane: None,
                center_x: 400.0,
                center_y: 130.0,
                document: None,
                document_style: DocumentStyle::Single,
                explicit_col: None,
                explicit_track: None,
                explicit_end_track: None,
                style: TextStyle::default(),
            },
            RawPlacedStep {
                id: "s3".to_owned(),
                number: "2".to_owned(),
                kind: StepKind::Process,
                text: "Parallel".to_owned(),
                lane: "l0".to_owned(),
                end_lane: None,
                center_x: 410.0,
                center_y: 240.0,
                document: None,
                document_style: DocumentStyle::Single,
                explicit_col: None,
                explicit_track: None,
                explicit_end_track: None,
                style: TextStyle::default(),
            },
        ],
    );
    check(
        quantized.len() == 3
            && quantized[1].col == quantized[2].col
            && quantized[1].track != quantized[2].track,
        "quantizer did not cluster aligned steps into same column with distinct tracks",
    )?;

    // Verify lossless .vsdx and .drawio round-trip via load_flow_bytes.
    let sample = sample_flow();
    let sample_layout = layout_flow(&sample);
    for step in &sample.steps {
        let rect = sample_layout
            .step_rect(&step.id)
            .ok_or_else(|| format!("missing rect for step {}", step.id))?;
        let lane = sample_layout
            .frame
            .lanes
            .iter()
            .find(|l| l.id == step.lane)
            .ok_or_else(|| format!("missing lane {} in sample_flow", step.lane))?;
        check(
            step_visual_bottom_rect(step, rect) + 16.0 <= lane.rect.bottom() + 0.01,
            format!(
                "sample step '{}' (including document callout) lacks bottom lane padding ({:.2} vs {:.2})",
                step.id,
                step_visual_bottom_rect(step, rect),
                lane.rect.bottom()
            ),
        )?;
    }
    let vsdx_bytes = write_vsdx(&sample).map_err(|e| format!("write_vsdx failed: {e}"))?;
    let loaded_vsdx =
        load_flow_bytes(&vsdx_bytes).map_err(|e| format!("load_flow_bytes(.vsdx) failed: {e}"))?;
    check(
        loaded_vsdx == sample,
        "lossless .vsdx round-trip did not match original flow",
    )?;
    let drawio_xml = write_drawio(&sample);
    let loaded_drawio = load_flow_bytes(drawio_xml.as_bytes())
        .map_err(|e| format!("load_flow_bytes(.drawio) failed: {e}"))?;
    check(
        loaded_drawio == sample,
        "lossless .drawio round-trip did not match original flow",
    )?;

    // Verify SVG, PNG, and PDF exports produce valid output.
    let svg_xml = write_svg(&sample);
    check(
        svg_xml.starts_with("<svg ") && svg_xml.contains("Request Review"),
        "write_svg did not produce expected SVG document",
    )?;
    let png_bytes = write_png(&sample).map_err(|e| format!("write_png failed: {e}"))?;
    check(
        png_bytes.starts_with(b"\x89PNG\r\n\x1a\n") && png_bytes.len() > 2048,
        "write_png did not produce a valid non-empty PNG",
    )?;
    let pdf_bytes = write_pdf(&sample).map_err(|e| format!("write_pdf failed: {e}"))?;
    let pdf_ascii = String::from_utf8_lossy(&pdf_bytes);
    check(
        pdf_bytes.starts_with(b"%PDF-1.4\n")
            && pdf_bytes.windows(5).rev().any(|window| window == b"%%EOF")
            && pdf_ascii.contains("/BaseFont /Helvetica")
            && pdf_ascii.contains("/Encoding /WinAnsiEncoding")
            && pdf_bytes.len() > 1024,
        "write_pdf did not produce a valid vector PDF 1.4 document",
    )?;
    // Non-WinAnsi Unicode text must fall back cleanly to rasterized PDF 1.4 without failing.
    let unicode_flow = update_step_text(&sample, &sample.steps[1].id, "承認プロセス ✓".to_owned());
    let unicode_pdf =
        write_pdf(&unicode_flow).map_err(|e| format!("write_pdf(unicode) failed: {e}"))?;
    check(
        unicode_pdf.starts_with(b"%PDF-1.4\n")
            && unicode_pdf
                .windows(5)
                .rev()
                .any(|window| window == b"%%EOF")
            && String::from_utf8_lossy(&unicode_pdf).contains("/Subtype /Image"),
        "write_pdf did not fall back to raster PDF for non-WinAnsi Unicode",
    )?;

    // Multi-page draw.io import preserves all sheets via load_workbook_bytes and page 1 via load_flow_bytes.
    let multi_drawio = drawio_xml.replace(
        "</mxfile>",
        r#"<diagram id="page-2" name="Page-2"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/></root></mxGraphModel></diagram></mxfile>"#,
    );
    let loaded_first = load_flow_bytes(multi_drawio.as_bytes())
        .map_err(|e| format!("load_flow_bytes(multi-page) failed: {e}"))?;
    let loaded_wb = load_workbook_bytes(multi_drawio.as_bytes())
        .map_err(|e| format!("load_workbook_bytes(multi-page) failed: {e}"))?;
    check(
        loaded_first == sample && loaded_wb.sheets.len() == 2 && loaded_wb.sheets[0].flow == sample,
        format!(
            "multi-page draw.io import mismatch: sheets={}",
            loaded_wb.sheets.len()
        ),
    )?;

    let first_lane_id = with_lane.lanes[0].id.clone();
    let reordered = reorder_lane(&with_lane, &first_lane_id, 1);
    reordered.check_invariants()?;
    let mut single_lane = reordered;
    while single_lane.lanes.len() > 1 {
        let remove_id = single_lane.lanes[0].id.clone();
        single_lane = remove_lane(&single_lane, &remove_id);
        single_lane.check_invariants()?;
    }
    let last_id = single_lane.lanes[0].id.clone();
    let still_one = remove_lane(&single_lane, &last_id);
    check(
        still_one.lanes.len() == 1,
        "remove_lane removed the last lane",
    )?;

    let numbered = renumber(&sample_flow());
    numbered.check_invariants()?;
    for step in &numbered.steps {
        if matches!(step.kind, StepKind::Process | StepKind::Decision) {
            check(
                !step.number.is_empty(),
                "process/decision step missing number after renumber",
            )?;
        } else {
            check(
                step.number.is_empty(),
                "non-numbered step received number after renumber",
            )?;
        }
    }

    let mut del = HashSet::new();
    del.insert("2".to_owned());
    let removed = remove_items(&numbered, &del);
    removed.check_invariants()?;

    let t0 = Instant::now();
    let mut hist = History::with_capacity(0u32, 3);
    hist.check_invariants()?;
    hist.push_coalesced("title", 1, t0, Duration::from_secs(1));
    hist.push_coalesced(
        "title",
        2,
        t0 + Duration::from_millis(200),
        Duration::from_secs(1),
    );
    hist.check_invariants()?;
    hist.push_coalesced(
        "title",
        0,
        t0 + Duration::from_millis(400),
        Duration::from_secs(1),
    );
    hist.check_invariants()?;
    check(
        !hist.can_undo(),
        "reverting within coalesce window left a no-op undo entry",
    )?;
    for v in 1..=5 {
        hist.push(v);
        hist.check_invariants()?;
    }
    while hist.undo() {
        hist.check_invariants()?;
    }
    while hist.redo() {
        hist.check_invariants()?;
    }

    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out_dir: Option<PathBuf> = None;
    let mut traces_dir: Option<PathBuf> = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--traces" {
            let dir = args
                .next()
                .ok_or_else(|| "missing directory argument after --traces".to_owned())?;
            traces_dir = Some(PathBuf::from(dir));
        } else if out_dir.is_none() {
            out_dir = Some(PathBuf::from(arg));
        } else {
            return Err(format!("unexpected argument: {arg}").into());
        }
    }

    artifacts::verify_exports_and_parse(out_dir.as_deref())?;
    verify_routing_and_hops()?;
    perf_budget::verify_work_budgets()?;
    verify_edits_and_history()?;
    workbook::verify_workbook_header_and_spacing()?;
    prop_outline::verify_outline_and_lane_moves()?;
    prop_span::verify_multi_lane_support(out_dir.as_deref())?;
    soak::verify_edit_undo_layout_export_soak(out_dir.as_deref())?;
    properties::run_all_properties()?;
    if let Some(dir) = traces_dir.as_deref() {
        conformance::write_core_traces(dir)?;
    }
    println!("All flow-core live verification and property checks PASSED.");
    Ok(())
}
