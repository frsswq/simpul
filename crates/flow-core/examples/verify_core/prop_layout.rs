//! Layout, routing, crossing-hop, random edit fuzzing, and `u16::MAX` boundary property tests.

use std::collections::HashSet;

use flow_core::{
    DocumentStyle, End, GridSlot, Point, Side, StepKind, add_lane, add_line, chain_step,
    chain_step_same_lane, compact_grid, connect_toward, delete_column, document_box_rect,
    document_stack_back_rect, end_point_rect, insert_column, insert_lane_at, layout_flow,
    line_hops, move_lane, move_step_to_new_column, move_step_to_new_track, move_step_to_slot,
    move_steps_by_delta, new_flow, orthogonal_path, parse_flow_json, path_through, place_step,
    place_step_in_new_column, place_step_in_new_track, reconnect_line, remove_items, remove_lane,
    rename_lane, renumber, reorder_lane, reset_line_sides, resolve_all_line_sides,
    route_orthogonal_avoiding, set_line_sides, simplify, step_visual_bottom_rect,
    step_visual_right_rect, write_flow_json,
};

use crate::properties::{Rng, gen_valid_flow};
use crate::{check, is_orthogonal};

/// Historical Bug H10 (`7d00cf6`, `ebcbe8d`) + Layout, Port Resolution, Routing, and Hop Invariants:
/// Across random valid flows, layout produces non-overlapping steps inside their lanes with
/// document callout clearance, faithful port overrides, strictly orthogonal anchored paths,
/// and valid non-overlapping crossing hops.
pub(crate) fn prop_layout_routing_ports_and_hops(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..80 {
        let flow = gen_valid_flow(rng, 4, 12);
        flow.check_invariants()?;
        let layout = layout_flow(&flow);

        // 1. Every step has a finite rect inside its lane with >= 16px bottom padding.
        let mut rects = Vec::with_capacity(flow.steps.len());
        for step in &flow.steps {
            let rect = layout
                .step_rect(&step.id)
                .ok_or_else(|| format!("trial {trial}: missing rect for {}", step.id))?;
            check(
                rect.x.is_finite() && rect.y.is_finite() && rect.width > 0.0 && rect.height > 0.0,
                format!("trial {trial}: invalid step rect {rect:?}"),
            )?;
            let lane = layout
                .frame
                .lanes
                .iter()
                .find(|l| l.id == step.lane)
                .ok_or_else(|| format!("trial {trial}: missing lane {}", step.lane))?;
            check(
                rect.x >= lane.header.right()
                    && rect.y >= lane.rect.y
                    && step_visual_bottom_rect(step, rect) + 16.0 <= lane.rect.bottom() + 0.01
                    && step_visual_right_rect(step, rect) <= layout.frame.width + 0.01,
                format!(
                    "trial {trial}: step {} (doc={:?}) out of lane/frame bounds",
                    step.id, step.document
                ),
            )?;
            rects.push((step, rect));
        }

        // 2. No two step rects overlap, and no document callout overlaps another step rect.
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                check(
                    !rects[i].1.intersects(rects[j].1),
                    format!(
                        "trial {trial}: steps {} and {} overlap",
                        rects[i].0.id, rects[j].0.id
                    ),
                )?;
                for &(a, b) in &[(i, j), (j, i)] {
                    let (sa, ra) = rects[a];
                    let (_, rb) = rects[b];
                    if sa.kind.allows_document() && sa.document.is_some() {
                        check(
                            !document_box_rect(ra).intersects(rb),
                            format!(
                                "trial {trial}: document callout of {} hits another step",
                                sa.id
                            ),
                        )?;
                        if sa.document_style == DocumentStyle::Multiple {
                            check(
                                !document_stack_back_rect(ra).intersects(rb),
                                format!(
                                    "trial {trial}: multi-doc back sheet of {} hits another step",
                                    sa.id
                                ),
                            )?;
                        }
                    }
                }
            }
        }

        // 3. Port resolver respects every manual override verbatim.
        let resolved = resolve_all_line_sides(&flow);
        check(
            resolved.len() == flow.lines.len() && layout.line_paths.len() == flow.lines.len(),
            format!("trial {trial}: resolved/path length mismatch"),
        )?;
        for (idx, line) in flow.lines.iter().enumerate() {
            let (fs, ts) = resolved[idx];
            if let Some(exp) = line.from.side {
                check(
                    fs == exp,
                    format!("trial {trial}: line {} from.side override ignored", line.id),
                )?;
            }
            if let Some(exp) = line.to.side {
                check(
                    ts == exp,
                    format!("trial {trial}: line {} to.side override ignored", line.id),
                )?;
            }
            let path = &layout.line_paths[idx];
            check(
                is_orthogonal(path) && path.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
                format!(
                    "trial {trial}: line {} path not orthogonal/finite: {path:?}",
                    line.id
                ),
            )?;
            let from_rect = layout
                .step_rect(&line.from.step)
                .ok_or_else(|| "missing from rect".to_owned())?;
            let to_rect = layout
                .step_rect(&line.to.step)
                .ok_or_else(|| "missing to rect".to_owned())?;
            let expected_a = end_point_rect(from_rect, fs);
            let expected_b = end_point_rect(to_rect, ts);
            check(
                path.first().is_some_and(|p| p.distance(expected_a) < 0.5)
                    && path.last().is_some_and(|p| p.distance(expected_b) < 0.5),
                format!(
                    "trial {trial}: line {} endpoints drifted from port anchors",
                    line.id
                ),
            )?;
        }

        // 4. Crossing hop invariants.
        let hops = line_hops(&layout.line_paths);
        check(
            hops.len() == layout.line_paths.len(),
            format!("trial {trial}: hops length mismatch"),
        )?;
        if let Some(first_hops) = hops.first() {
            check(
                first_hops.is_empty(),
                format!("trial {trial}: first line unexpectedly had hops"),
            )?;
        }
        for (path, line_h) in layout.line_paths.iter().zip(hops.iter()) {
            for hop in line_h {
                check(
                    hop.segment + 1 < path.len(),
                    format!("trial {trial}: hop segment out of range"),
                )?;
            }
        }
    }
    Ok(())
}

/// Randomized edit-sequence fuzzer across ALL 25+ grid and graph edit functions.
pub(crate) fn prop_random_edit_sequences_preserve_invariants(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..120 {
        let mut flow = new_flow("sop");
        flow.check_invariants()?;

        for op_idx in 0..30 {
            let lane_id = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
            let col = rng.usize(5) as u16;
            let track = rng.usize(3) as u16;
            let step_id_opt = (!flow.steps.is_empty())
                .then(|| flow.steps[rng.usize(flow.steps.len())].id.clone());
            let line_id_opt = (!flow.lines.is_empty())
                .then(|| flow.lines[rng.usize(flow.lines.len())].id.clone());

            match rng.usize(22) {
                0 => flow = place_step(&flow, rng.kind(), GridSlot::new(&lane_id, track, col)).0,
                1 => flow = place_step_in_new_column(&flow, rng.kind(), &lane_id, track, col).0,
                2 => flow = place_step_in_new_track(&flow, rng.kind(), &lane_id, track, col).0,
                3 => {
                    if let Some(ref sid) = step_id_opt {
                        flow = move_step_to_slot(&flow, sid, GridSlot::new(&lane_id, track, col));
                    }
                }
                4 => {
                    if let Some(ref sid) = step_id_opt {
                        flow = move_step_to_new_column(&flow, sid, &lane_id, track, col);
                    }
                }
                5 => {
                    if let Some(ref sid) = step_id_opt {
                        flow = move_step_to_new_track(&flow, sid, &lane_id, track, col);
                    }
                }
                6 => {
                    if !flow.steps.is_empty() {
                        let subset: HashSet<String> = flow
                            .steps
                            .iter()
                            .filter(|_| rng.bool())
                            .map(|s| s.id.clone())
                            .collect();
                        let d_lane = (rng.usize(3) as isize) - 1;
                        let d_col = (rng.usize(3) as isize) - 1;
                        flow = move_steps_by_delta(&flow, &subset, d_lane, d_col);
                    }
                }
                7 => flow = insert_column(&flow, col),
                8 => flow = delete_column(&flow, col),
                9 => flow = compact_grid(&flow),
                10 => {
                    if let Some(ref sid) = step_id_opt {
                        let lbl = rng.bool().then(|| "Yes".to_owned());
                        flow = chain_step(&flow, sid, rng.side(), rng.kind(), lbl).0;
                    }
                }
                11 => {
                    if let Some(ref sid) = step_id_opt {
                        flow = chain_step_same_lane(&flow, sid, rng.bool(), rng.kind(), None).0;
                    }
                }
                12 => {
                    if let Some(ref sid) = step_id_opt {
                        flow = connect_toward(&flow, sid, rng.side()).0;
                    }
                }
                13 => {
                    if let Some(ref s1) = step_id_opt {
                        let s2 = flow.steps[rng.usize(flow.steps.len())].id.clone();
                        flow = add_line(&flow, End::auto(s1), End::auto(s2)).0;
                    }
                }
                14 => {
                    if let (Some(lid), Some(s1)) = (line_id_opt.as_ref(), step_id_opt.as_ref()) {
                        let s2 = flow.steps[rng.usize(flow.steps.len())].id.clone();
                        flow = reconnect_line(&flow, lid, End::auto(s1), End::auto(s2));
                    }
                }
                15 => {
                    if let Some(ref lid) = line_id_opt {
                        flow = if rng.bool() {
                            set_line_sides(&flow, lid, Some(rng.side()), Some(rng.side()))
                        } else {
                            reset_line_sides(&flow, lid)
                        };
                    }
                }
                16 => {
                    let mut ids = HashSet::new();
                    if let Some(sid) = step_id_opt {
                        ids.insert(sid);
                    }
                    if let Some(lid) = line_id_opt
                        && rng.bool()
                    {
                        ids.insert(lid);
                    }
                    flow = remove_items(&flow, &ids);
                }
                17 => {
                    if flow.lanes.len() < 5 {
                        flow = if rng.bool() {
                            add_lane(&flow, "Extra")
                        } else {
                            insert_lane_at(&flow, rng.usize(flow.lanes.len() + 1), "Mid").0
                        };
                    }
                }
                18 => {
                    let idx = rng.usize(flow.lanes.len());
                    let delta = if rng.bool() { 1 } else { -1 };
                    flow = move_lane(&flow, idx, delta);
                }
                19 => {
                    let target = rng.usize(flow.lanes.len());
                    flow = reorder_lane(&flow, &lane_id, target);
                }
                20 => flow = remove_lane(&flow, &lane_id),
                _ => {
                    flow = rename_lane(&flow, &lane_id, rng.text());
                    flow = renumber(&flow);
                }
            }

            flow.check_invariants()
                .map_err(|e| format!("trial {trial} op {op_idx}: {e}"))?;
        }
    }
    Ok(())
}

/// Counterexamples I-4 & I-9 (`u16::MAX` overflow collisions, infinite loops, and `col_count` truncation).
pub(crate) fn prop_u16_max_overflow_and_col_count() -> Result<(), String> {
    let base = new_flow("sop");
    let l0 = base.lanes[0].id.clone();
    let l1 = base.lanes[1].id.clone();

    // Steps at col = u16::MAX - 1 and col = u16::MAX must never collide on insert_column / chain / move.
    let (f1, s1_opt) = place_step(
        &base,
        StepKind::Process,
        GridSlot::new(&l0, 0, u16::MAX - 1),
    );
    let s1 = s1_opt.ok_or_else(|| "place at u16::MAX - 1 failed".to_owned())?;
    let (f2, s2_opt) = place_step(&f1, StepKind::Process, GridSlot::new(&l0, 0, u16::MAX));
    let s2 = s2_opt.ok_or_else(|| "place at u16::MAX failed".to_owned())?;
    f2.check_invariants()?;

    let after_ins = insert_column(&f2, 0);
    after_ins.check_invariants()?;
    check(
        after_ins == f2,
        "insert_column should reject shift that would overflow u16::MAX",
    )?;

    let (after_pnc, pnc_id) = place_step_in_new_column(&f2, StepKind::Process, &l0, 0, 0);
    after_pnc.check_invariants()?;
    check(
        pnc_id.is_none(),
        "place_step_in_new_column should reject shift overflowing u16::MAX",
    )?;

    let after_mnc = move_step_to_new_column(&f2, &s1, &l0, 0, 0);
    after_mnc.check_invariants()?;
    check(
        after_mnc == f2,
        "move_step_to_new_column should reject shift overflowing u16::MAX",
    )?;

    let (after_chain_r, cr_id) = chain_step(&f2, &s2, Side::Right, StepKind::Process, None);
    after_chain_r.check_invariants()?;
    check(
        cr_id.is_none(),
        "chain_step(Right) at u16::MAX should return None without colliding",
    )?;

    let (after_chain_l, cl_id) = chain_step(&f2, &s2, Side::Left, StepKind::Process, None);
    after_chain_l.check_invariants()?;
    check(
        cl_id.is_none(),
        "chain_step(Left) when ripple would overflow u16::MAX should return None",
    )?;

    // Layout col_count must saturate at u16::MAX rather than truncating 65536 to 0.
    let single_max = place_step(&base, StepKind::Start, GridSlot::new(&l1, 0, u16::MAX)).0;
    let max_layout = layout_flow(&single_max);
    check(
        max_layout.col_count() == u16::MAX,
        format!("col_count() truncated 65536 to {}", max_layout.col_count()),
    )?;

    // JSON round-trip of step at col = u16::MAX preserves invariants.
    let json = write_flow_json(&f2).map_err(|e| format!("write_flow_json: {e}"))?;
    let reparsed = parse_flow_json(&json).map_err(|e| format!("parse_flow_json: {e}"))?;
    reparsed.check_invariants()?;
    check(reparsed == f2, "JSON round-trip at u16::MAX failed")?;

    Ok(())
}

/// Routing properties: `orthogonal_path`, `route_orthogonal_avoiding`, `path_through`, and `simplify`.
pub(crate) fn prop_routing_path_through_and_simplify(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..150 {
        let start = Point::new(
            150.0 + (rng.usize(400) as f64),
            100.0 + (rng.usize(300) as f64),
        );
        let end = Point::new(
            start.x + 40.0 + (rng.usize(350) as f64),
            100.0 + (rng.usize(300) as f64),
        );
        let fs = rng.side();
        let ts = rng.side();

        let simple = orthogonal_path(start, fs, end, ts, None);
        check(
            is_orthogonal(&simple)
                && simple.first().is_some_and(|p| p.distance(start) < 0.01)
                && simple.last().is_some_and(|p| p.distance(end) < 0.01),
            format!("trial {trial}: orthogonal_path invalid: {simple:?}"),
        )?;

        let avoided = route_orthogonal_avoiding(start, fs, end, ts, &[], &[]);
        check(
            is_orthogonal(&avoided)
                && avoided.first().is_some_and(|p| p.distance(start) < 0.01)
                && avoided.last().is_some_and(|p| p.distance(end) < 0.01),
            format!("trial {trial}: route_orthogonal_avoiding invalid: {avoided:?}"),
        )?;

        let bend_count = rng.usize(4);
        let via: Vec<Point> = (0..bend_count)
            .map(|_| {
                Point::new(
                    150.0 + (rng.usize(500) as f64),
                    100.0 + (rng.usize(400) as f64),
                )
            })
            .collect();
        let bent = path_through(start, fs, &via, end, ts);
        check(
            is_orthogonal(&bent)
                && bent.first().is_some_and(|p| p.distance(start) < 0.01)
                && bent.last().is_some_and(|p| p.distance(end) < 0.01),
            format!("trial {trial}: path_through invalid: {bent:?}"),
        )?;

        let s1 = simplify(&bent);
        let s2 = simplify(&s1);
        check(
            s1 == s2,
            format!("trial {trial}: simplify is not idempotent"),
        )?;
    }
    Ok(())
}
