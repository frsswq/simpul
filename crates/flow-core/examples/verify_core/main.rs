//! Live CLI verification for `flow-core` exports, routing, crossing hops, layout edits,
//! undo history coalescing, and SVG logo parsing.

mod artifacts;

use std::collections::HashSet;
use std::env;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use flow_core::svg_path::path_polygons;
use flow_core::{
    End, History, OccupiedSegment, Point, Rect, BRAND_LOGO, Side, StepKind, add_lane, add_line,
    add_step, connect_toward, document_box, frame_of, insert_lane_at, line_hops, load_flow_bytes,
    move_lane, move_step, new_flow, path_through, quick_add, reconnect_line, remove_items,
    remove_lane, renumber, reorder_lane, resize_lane, resize_step, route_orthogonal_avoiding,
    sample_flow, set_bends, set_document, shows_number, simplify, step_visual_bottom,
    svg_path_with_hops, toggle_step_number, unpin, update_step_kind, write_drawio, write_pdf,
    write_png, write_svg, write_vsdx,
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

    let (flow, s1) = add_step(&base, StepKind::Start, Point::new(10.0, 10.0));
    flow.check_invariants()?;
    let (flow, s2) = add_step(&flow, StepKind::Process, Point::new(260.0, 120.0));
    flow.check_invariants()?;

    let s1_step = flow
        .steps
        .iter()
        .find(|s| s.id == s1)
        .ok_or_else(|| "missing s1".to_owned())?;
    check(
        s1_step.x >= 50.0 && s1_step.y >= 64.0,
        "add_step did not clamp into lane body",
    )?;

    let initial_frame = frame_of(&flow);
    let moved = move_step(&flow, &s2, Point::new(260.0, initial_frame.height + 100.0));
    moved.check_invariants()?;
    let grown_frame = frame_of(&moved);
    check(
        grown_frame.height > initial_frame.height,
        "moving step below bottom edge did not grow lane height",
    )?;

    // Resize clamps minimum size and keeps vertical alignment with s1 for `connect_toward`.
    let resized = resize_step(&moved, &s2, Rect::new(260.0, 75.0, 5.0, 5.0));
    resized.check_invariants()?;
    let s2_step = resized
        .steps
        .iter()
        .find(|s| s.id == s2)
        .ok_or_else(|| "missing s2".to_owned())?;
    check(
        s2_step.width >= 40.0 && s2_step.height >= 24.0 && s2_step.pinned,
        "resize_step failed min-size clamp or pinning",
    )?;

    let (qa_flow, s3_opt) = quick_add(&resized, &s2, Side::Right, StepKind::Process);
    let s3 = s3_opt.ok_or_else(|| "quick_add returned None".to_owned())?;
    qa_flow.check_invariants()?;
    let (qa_flow2, s4_opt) = quick_add(&qa_flow, &s2, Side::Right, StepKind::Process);
    let s4 = s4_opt.ok_or_else(|| "second quick_add returned None".to_owned())?;
    qa_flow2.check_invariants()?;
    let step3 = qa_flow2
        .steps
        .iter()
        .find(|s| s.id == s3)
        .ok_or_else(|| "missing s3".to_owned())?;
    let step4 = qa_flow2
        .steps
        .iter()
        .find(|s| s.id == s4)
        .ok_or_else(|| "missing s4".to_owned())?;
    check(
        !step3.rect().intersects(step4.rect()),
        "quick_add overlapped existing neighbor step",
    )?;

    let (conn_flow, conn_line) = connect_toward(&qa_flow2, &s1, Side::Right);
    conn_flow.check_invariants()?;
    check(
        conn_line.is_some(),
        "connect_toward did not connect to right neighbor",
    )?;

    let (_, self_loop) = add_line(
        &conn_flow,
        End {
            step: s2.clone(),
            side: Side::Right,
            at: 0.5,
        },
        End {
            step: s2,
            side: Side::Left,
            at: 0.5,
        },
    );
    check(self_loop.is_none(), "add_line allowed self-loop")?;

    let first_line_id = conn_flow
        .lines
        .first()
        .map(|l| l.id.clone())
        .ok_or_else(|| "expected at least one line".to_owned())?;
    let bent = set_bends(&conn_flow, &first_line_id, &[Point::new(300.0, 150.0)]);
    bent.check_invariants()?;
    let cleared = set_bends(&bent, &first_line_id, &[]);
    cleared.check_invariants()?;
    let unpinned = unpin(&bent, &first_line_id);
    unpinned.check_invariants()?;
    let reconnected = reconnect_line(
        &bent,
        &first_line_id,
        End {
            step: s1.clone(),
            side: Side::Right,
            at: 0.5,
        },
        End {
            step: s1,
            side: Side::Left,
            at: 0.5,
        },
    );
    reconnected.check_invariants()?;

    let with_lane = add_lane(&bent, "Extra Lane");
    with_lane.check_invariants()?;
    let (inserted_flow, inserted_id) = insert_lane_at(&with_lane, 1, "Inserted Middle");
    inserted_flow.check_invariants()?;
    check(
        inserted_flow.lanes.get(1).map(|l| l.id.as_str()) == Some(inserted_id.as_str()),
        "insert_lane_at did not insert at requested index",
    )?;
    let resized_lane = resize_lane(&inserted_flow, &inserted_id, 260.0);
    resized_lane.check_invariants()?;
    check(
        resized_lane
            .lanes
            .iter()
            .find(|l| l.id == inserted_id)
            .is_some_and(|l| (l.height - 260.0).abs() < 0.5),
        "resize_lane did not apply target height",
    )?;
    let reordered_direct = reorder_lane(&resized_lane, &inserted_id, 0);
    reordered_direct.check_invariants()?;
    check(
        reordered_direct.lanes.first().map(|l| l.id.as_str()) == Some(inserted_id.as_str()),
        "reorder_lane did not move lane to index 0",
    )?;

    // Verify Visio-style dynamic port switching when a connected step moves below its source.
    let mut dyn_flow = new_flow("sop");
    let (f_a, id_a) = add_step(&dyn_flow, StepKind::Start, Point::new(200.0, 140.0));
    let (f_b, id_b) = add_step(&f_a, StepKind::Process, Point::new(400.0, 140.0));
    let (f_c, line_ab) = add_line(
        &f_b,
        End {
            step: id_a.clone(),
            side: Side::Right,
            at: 0.5,
        },
        End {
            step: id_b.clone(),
            side: Side::Left,
            at: 0.5,
        },
    );
    check(line_ab.is_some(), "expected dynamic port test line")?;
    dyn_flow = move_step(&f_c, &id_b, Point::new(150.0, 320.0));
    dyn_flow.check_invariants()?;
    let ab = dyn_flow
        .lines
        .first()
        .ok_or_else(|| "missing dynamic port line".to_owned())?;
    check(
        ab.from.side == Side::Bottom && ab.to.side == Side::Top,
        format!(
            "expected dynamic glue Bottom -> Top after moving below source, got {:?} -> {:?}",
            ab.from.side, ab.to.side
        ),
    )?;

    // Verify Start/End shapes cannot carry a document callout, and switching to Start/End clears it.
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
    // Verify the lane grew to keep the attached document callout inside its swimlane.
    let doc_frame = frame_of(&with_doc_proc);
    let doc_step = with_doc_proc
        .steps
        .iter()
        .find(|s| s.id == id_b)
        .ok_or_else(|| "missing doc step".to_owned())?;
    let doc_lane = doc_frame
        .lanes
        .iter()
        .find(|l| l.id == doc_step.lane)
        .ok_or_else(|| "missing doc lane".to_owned())?;
    check(
        document_box(doc_step).bottom() <= doc_lane.rect.bottom(),
        "lane did not expand to fit attached document callout",
    )?;

    // Verify Decision numbering starts ON by default and can be toggled off and back on.
    let (dec_flow, dec_id) = add_step(&dyn_flow, StepKind::Decision, Point::new(420.0, 200.0));
    let dec_default = dec_flow
        .steps
        .iter()
        .find(|s| s.id == dec_id)
        .ok_or_else(|| "missing decision step".to_owned())?;
    check(
        shows_number(dec_default),
        "new Decision shape should start numbered by default",
    )?;
    let dec_off = toggle_step_number(&dec_flow, &dec_id);
    let dec_step_off = dec_off
        .steps
        .iter()
        .find(|s| s.id == dec_id)
        .ok_or_else(|| "missing toggled-off decision step".to_owned())?;
    check(
        !shows_number(dec_step_off),
        "toggle_step_number OFF did not disable Decision numbering",
    )?;
    let dec_on = toggle_step_number(&dec_off, &dec_id);
    let dec_step_on = dec_on
        .steps
        .iter()
        .find(|s| s.id == dec_id)
        .ok_or_else(|| "missing toggled-on decision step".to_owned())?;
    check(
        shows_number(dec_step_on),
        "toggle_step_number ON did not re-enable Decision numbering",
    )?;

    let switched_to_end = update_step_kind(&with_doc_proc, &id_b, StepKind::End);
    check(
        switched_to_end
            .steps
            .iter()
            .find(|s| s.id == id_b)
            .is_some_and(|s| s.document.is_none() && s.number.is_empty()),
        "Switching Process to End did not clear document and number",
    )?;

    // Verify lossless .vsdx and .drawio round-trip via load_flow_bytes.
    let sample = sample_flow();
    let sample_frame = frame_of(&sample);
    for step in &sample.steps {
        let lane = sample_frame
            .lanes
            .iter()
            .find(|l| l.id == step.lane)
            .ok_or_else(|| format!("missing lane {} in sample_flow", step.lane))?;
        check(
            step_visual_bottom(step) + 16.0 <= lane.rect.bottom() + 0.01,
            format!(
                "sample step '{}' (including document callout) lacks bottom lane padding ({:.2} vs {:.2})",
                step.id,
                step_visual_bottom(step),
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
    check(
        pdf_bytes.starts_with(b"%PDF-1.4\n")
            && pdf_bytes.windows(5).rev().any(|window| window == b"%%EOF")
            && pdf_bytes.len() > 2048,
        "write_pdf did not produce a valid PDF 1.4 document",
    )?;

    let reordered = move_lane(&with_lane, 0, 1);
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

    for (idx, path_data) in BRAND_LOGO.paths.iter().enumerate() {
        let polys = path_polygons(path_data)
            .map_err(|e| format!("BRAND_LOGO path[{idx}] parse failed: {e}"))?;
        check(
            !polys.is_empty(),
            format!("BRAND_LOGO path[{idx}] yielded no polygons"),
        )?;
    }

    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = env::args().nth(1).map(PathBuf::from);
    artifacts::verify_exports_and_parse(out_dir.as_deref())?;
    verify_routing_and_hops()?;
    verify_edits_and_history()?;
    println!("All flow-core live verification checks PASSED.");
    Ok(())
}
