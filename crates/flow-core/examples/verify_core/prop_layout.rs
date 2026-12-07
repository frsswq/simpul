//! Layout, routing, crossing-hop, random edit fuzzing, and `u16::MAX` boundary property tests.

use std::collections::HashSet;

use flow_core::{
    DocumentStyle, End, GridSlot, LayoutSpacing, Point, Side, StepKind, Waypoint, add_lane,
    add_line, chain_step, chain_step_same_lane, compact_grid, connect_toward, delete_column,
    document_box_rect, document_stack_back_rect, end_point_rect, insert_column, insert_lane_at,
    layout_flow, line_hops, move_step_to_new_column, move_step_to_new_track, move_step_to_slot,
    move_steps_by_delta, new_flow, orthogonal_path, path_through, place_step,
    place_step_in_new_column, place_step_in_new_track, preview_line_sides, reconnect_line,
    remove_items, remove_lane, rename_lane, renumber, reorder_lane, reset_line_sides,
    resolve_all_line_sides, route_orthogonal_avoiding, set_document, set_label, set_layout_spacing,
    set_line_sides, set_line_via, simplify, step_visual_bottom_rect, step_visual_right_rect,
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
                            !document_box_rect(ra, sa.document.as_deref()).intersects(rb),
                            format!(
                                "trial {trial}: document callout of {} hits another step",
                                sa.id
                            ),
                        )?;
                        if sa.document_style == DocumentStyle::Multiple {
                            check(
                                !document_stack_back_rect(ra, sa.document.as_deref())
                                    .intersects(rb),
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
                18 | 19 => {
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
    f2.check_invariants()?;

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

/// Priority-ordered routing, stale manual `via` reconciliation across layout shifts,
/// and obstacle-aware automatic port selection.
pub(crate) fn prop_connector_priority_vias_and_ports() -> Result<(), String> {
    let base = new_flow("sop");
    let l0 = base.lanes[0].id.clone();
    let l1 = base.lanes[1].id.clone();

    // 1. Manual `via` connectors claim occupied tracks before earlier-inserted automatic edges,
    // while `line_paths[i]` still corresponds 1:1 to `flow.lines[i]`.
    let (flow, Some(step_a)) = place_step(&base, StepKind::Process, GridSlot::new(&l0, 0, 0))
    else {
        return Err("failed placing step_a".to_owned());
    };
    let (flow, Some(step_b)) = place_step(&flow, StepKind::Process, GridSlot::new(&l0, 0, 2))
    else {
        return Err("failed placing step_b".to_owned());
    };
    let (flow, Some(step_c)) = place_step(&flow, StepKind::Process, GridSlot::new(&l1, 0, 0))
    else {
        return Err("failed placing step_c".to_owned());
    };
    let (flow, Some(step_d)) = place_step(&flow, StepKind::Process, GridSlot::new(&l1, 0, 2))
    else {
        return Err("failed placing step_d".to_owned());
    };
    // Insert auto connector first (index 0), manual connector second (index 1).
    let (flow, Some(_l_auto)) = add_line(
        &flow,
        End::with_side(&step_a, Side::Bottom),
        End::with_side(&step_b, Side::Bottom),
    ) else {
        return Err("failed adding auto line".to_owned());
    };
    let (flow, Some(l_manual)) = add_line(
        &flow,
        End::with_side(&step_c, Side::Top),
        End::with_side(&step_d, Side::Top),
    ) else {
        return Err("failed adding manual line".to_owned());
    };
    let prelim = layout_flow(&flow);
    let auto_mid_y = prelim.line_paths[0][1].y;
    let c_top = end_point_rect(
        prelim
            .step_rect(&step_c)
            .ok_or_else(|| "missing rect c".to_owned())?,
        Side::Top,
    );
    let d_top = end_point_rect(
        prelim
            .step_rect(&step_d)
            .ok_or_else(|| "missing rect d".to_owned())?,
        Side::Top,
    );
    let flow = set_line_via(
        &flow,
        &l_manual,
        vec![
            Waypoint::from_point(Point::new(c_top.x, auto_mid_y)),
            Waypoint::from_point(Point::new(d_top.x, auto_mid_y)),
        ],
    );
    let routed = layout_flow(&flow);
    let a_rect = routed
        .step_rect(&step_a)
        .ok_or_else(|| "missing rect a".to_owned())?;
    check(
        routed.line_paths[0]
            .first()
            .is_some_and(|p| p.distance(end_point_rect(a_rect, Side::Bottom)) < 0.5)
            && routed.line_paths[1]
                .first()
                .is_some_and(|p| p.distance(c_top) < 0.5),
        "priority routing broke line_paths[i] <-> flow.lines[i] correspondence",
    )?;
    let manual_has_claimed_y = routed.line_paths[1]
        .windows(2)
        .any(|w| (w[0].y - auto_mid_y).abs() < 1.0 && (w[1].y - auto_mid_y).abs() < 1.0);
    let auto_overlaps_manual = routed.line_paths[0].windows(2).any(|a_seg| {
        routed.line_paths[1].windows(2).any(|m_seg| {
            let a_horiz = (a_seg[0].y - a_seg[1].y).abs() < 0.5;
            let m_horiz = (m_seg[0].y - m_seg[1].y).abs() < 0.5;
            if a_horiz && m_horiz && (a_seg[0].y - m_seg[0].y).abs() < 1.0 {
                let lo = a_seg[0].x.min(a_seg[1].x).max(m_seg[0].x.min(m_seg[1].x));
                let hi = a_seg[0].x.max(a_seg[1].x).min(m_seg[0].x.max(m_seg[1].x));
                hi - lo > 1.0
            } else if !a_horiz && !m_horiz && (a_seg[0].x - m_seg[0].x).abs() < 1.0 {
                let lo = a_seg[0].y.min(a_seg[1].y).max(m_seg[0].y.min(m_seg[1].y));
                let hi = a_seg[0].y.max(a_seg[1].y).min(m_seg[0].y.max(m_seg[1].y));
                hi - lo > 1.0
            } else {
                false
            }
        })
    });
    check(
        manual_has_claimed_y && !auto_overlaps_manual,
        format!(
            "auto connector did not yield to manual via corridor y={auto_mid_y}: auto={:?} manual={:?}",
            routed.line_paths[0], routed.line_paths[1]
        ),
    )?;

    // 2. Priority routing orders short forward same-lane connectors before earlier-inserted
    // backward rework loops while keeping index correspondence.
    let (pf, Some(p0)) = place_step(&base, StepKind::Process, GridSlot::new(&l0, 0, 0)) else {
        return Err("failed placing p0".to_owned());
    };
    let (pf, Some(p1)) = place_step(&pf, StepKind::Process, GridSlot::new(&l0, 0, 1)) else {
        return Err("failed placing p1".to_owned());
    };
    let (pf, Some(p2)) = place_step(&pf, StepKind::Process, GridSlot::new(&l0, 0, 2)) else {
        return Err("failed placing p2".to_owned());
    };
    // Insert backward loop FIRST, direct short forward edge SECOND.
    let (pf, Some(_back)) = add_line(&pf, End::auto(&p2), End::auto(&p0)) else {
        return Err("failed adding back loop".to_owned());
    };
    let (pf, Some(_fwd)) = add_line(&pf, End::auto(&p0), End::auto(&p1)) else {
        return Err("failed adding forward edge".to_owned());
    };
    let pf_layout = layout_flow(&pf);
    check(
        pf_layout.line_paths[1].len() == 2,
        format!(
            "short forward edge should claim direct straight segment, got {:?}",
            pf_layout.line_paths[1]
        ),
    )?;

    // 3. Stale manual `via` reconciliation across layout/grid shifts.
    let orig_via = flow.lines[1].via.clone();
    let before_c = routed
        .step_rect(&step_c)
        .ok_or_else(|| "missing rect c".to_owned())?;

    // 3a. No-op layout edit (rename_lane) preserves manual via verbatim.
    let renamed = rename_lane(&flow, &l0, "Updated Lane".to_owned());
    check(
        renamed.lines[1].via == orig_via,
        "rename_lane unexpectedly altered manual via",
    )?;

    // 3b. Upstream insert_column(0) rigidly shifts manual via by exact +dx.
    let shifted_col = insert_column(&flow, 0);
    let after_c = layout_flow(&shifted_col)
        .step_rect(&step_c)
        .ok_or_else(|| "missing shifted rect c".to_owned())?;
    let expected_dx = (after_c.x - before_c.x).round() as i32;
    check(
        expected_dx > 0
            && shifted_col.lines[1].via.len() == orig_via.len()
            && shifted_col.lines[1].via[0].x == orig_via[0].x + expected_dx
            && shifted_col.lines[1].via[0].y == orig_via[0].y,
        format!(
            "upstream insert_column did not translate via cleanly: before={orig_via:?} after={:?} dx={expected_dx}",
            shifted_col.lines[1].via
        ),
    )?;

    // 3c. Moving a lane whose manual `via` would intrude into the title bar (`y < BODY_MIN_Y`)
    // clears the stale via, whereas moving a lane whose manual `via` stays in body bounds
    // rigidly translates the via by exact `dy`.
    let lane1_id = flow.lanes[1].id.clone();
    let moved_lane_oob = reorder_lane(&flow, &lane1_id, 0);
    check(
        moved_lane_oob.lines[1].via.is_empty(),
        "reorder_lane pushing manual via into title header failed to clear stale via",
    )?;
    let with_third_lane = add_lane(&flow, "Lane 3");
    let moved_lane_down = reorder_lane(&with_third_lane, &lane1_id, 2);
    let after_lane_c = layout_flow(&moved_lane_down)
        .step_rect(&step_c)
        .ok_or_else(|| "missing lane-moved rect c".to_owned())?;
    let expected_dy = (after_lane_c.y - before_c.y).round() as i32;
    check(
        expected_dy > 0
            && moved_lane_down.lines[1].via.len() == orig_via.len()
            && moved_lane_down.lines[1].via[0].x == orig_via[0].x
            && moved_lane_down.lines[1].via[0].y == orig_via[0].y + expected_dy,
        format!(
            "move_lane did not translate in-bounds same-lane manual via cleanly: before={orig_via:?} after={:?} dy={expected_dy}",
            moved_lane_down.lines[1].via
        ),
    )?;

    // 3d. Inserting column BETWEEN endpoints clears stale via.
    let split_col = insert_column(&flow, 1);
    check(
        split_col.lines[1].via.is_empty(),
        "insert_column between endpoints failed to clear stale via",
    )?;

    // 3e. Moving a connected endpoint clears stale via.
    let moved_step = move_step_to_slot(&flow, &step_d, GridSlot::new(&l1, 0, 3));
    check(
        moved_step.lines[1].via.is_empty(),
        "move_step_to_slot on endpoint failed to clear stale via",
    )?;

    // 3f. Changing layout spacing clears stale via.
    let spaced = set_layout_spacing(
        &flow,
        LayoutSpacing {
            horizontal: Some(48),
            vertical: Some(36),
            ..LayoutSpacing::default()
        },
    );
    check(
        spaced.lines[1].via.is_empty(),
        "set_layout_spacing failed to clear stale via",
    )?;

    // 3g. Reordering lanes across a cross-lane manual via clears stale via.
    let (xf, Some(xl)) = add_line(&flow, End::auto(&step_a), End::auto(&step_d)) else {
        return Err("failed adding cross-lane line".to_owned());
    };
    let xf = set_line_via(
        &xf,
        &xl,
        vec![Waypoint::new(300, 200), Waypoint::new(400, 200)],
    );
    let xf_reordered = reorder_lane(&xf, &l1, 0);
    check(
        xf_reordered.lines[2].via.is_empty(),
        "reorder_lane across cross-lane manual via failed to clear stale via",
    )?;

    // 3h. Placing a new step directly onto a clean manual via path clears stale via.
    let (cf, Some(cs1)) = place_step(&base, StepKind::Process, GridSlot::new(&l0, 0, 0)) else {
        return Err("failed placing cs1".to_owned());
    };
    let (cf, Some(cs2)) = place_step(&cf, StepKind::Process, GridSlot::new(&l0, 0, 2)) else {
        return Err("failed placing cs2".to_owned());
    };
    let (cf, Some(cl)) = add_line(&cf, End::auto(&cs1), End::auto(&cs2)) else {
        return Err("failed adding cl".to_owned());
    };
    let cf_layout = layout_flow(&cf);
    let mid_y = cf_layout
        .step_rect(&cs1)
        .ok_or_else(|| "missing cs1".to_owned())?
        .center()
        .y;
    let mid_x = cf_layout.col_x(&cf, 1) + 60.0;
    let cf = set_line_via(
        &cf,
        &cl,
        vec![
            Waypoint::from_point(Point::new(mid_x - 20.0, mid_y)),
            Waypoint::from_point(Point::new(mid_x + 20.0, mid_y)),
        ],
    );
    let (cf_blocked, _) = place_step(&cf, StepKind::Process, GridSlot::new(&l0, 0, 1));
    check(
        cf_blocked.lines[0].via.is_empty(),
        "place_step onto manual via path failed to clear stale via",
    )?;

    // 4. Obstacle-aware automatic port selection avoids obstacles & document callouts while
    // preserving Decision Yes/No conventions and explicit overrides.
    let (of, Some(o0)) = place_step(&base, StepKind::Process, GridSlot::new(&l0, 0, 0)) else {
        return Err("failed placing o0".to_owned());
    };
    let of = set_document(&of, &o0, Some("Form A".to_owned()));
    let (of, Some(o_mid)) = place_step(&of, StepKind::Process, GridSlot::new(&l0, 0, 1)) else {
        return Err("failed placing o_mid".to_owned());
    };
    let (of, Some(o2)) = place_step(&of, StepKind::Process, GridSlot::new(&l0, 0, 2)) else {
        return Err("failed placing o2".to_owned());
    };
    let (of, Some(ol)) = add_line(&of, End::auto(&o0), End::auto(&o2)) else {
        return Err("failed adding obstacle skip line".to_owned());
    };
    let of_layout = layout_flow(&of);
    let of_ends = of_layout.resolved_ends[0];
    let o0_rect = of_layout
        .step_rect(&o0)
        .ok_or_else(|| "missing o0 rect".to_owned())?;
    let o2_rect = of_layout
        .step_rect(&o2)
        .ok_or_else(|| "missing o2 rect".to_owned())?;
    let of_simple = orthogonal_path(
        end_point_rect(o0_rect, of_ends.0),
        of_ends.0,
        end_point_rect(o2_rect, of_ends.1),
        of_ends.1,
        None,
    );
    let doc_rect = document_box_rect(o0_rect, Some("Checklist"));
    let o_mid_rect = of_layout
        .step_rect(&o_mid)
        .ok_or_else(|| "missing o_mid rect".to_owned())?;
    let hits_rect = |a: Point, b: Point, r: flow_core::Rect| -> bool {
        let min_x = a.x.min(b.x);
        let max_x = a.x.max(b.x);
        let min_y = a.y.min(b.y);
        let max_y = a.y.max(b.y);
        max_x > r.x + 1.0
            && min_x < r.right() - 1.0
            && max_y > r.y + 1.0
            && min_y < r.bottom() - 1.0
    };
    check(
        of_ends != (Side::Right, Side::Left)
            && of_ends != (Side::Bottom, Side::Bottom)
            && of_ends.1 == Side::Top
            && !of_simple
                .windows(2)
                .any(|w| hits_rect(w[0], w[1], o_mid_rect) || hits_rect(w[0], w[1], doc_rect)),
        format!(
            "expected obstacle+callout-aware skip to avoid o_mid and doc callout via Top entry, got {of_ends:?} path={of_simple:?}"
        ),
    )?;
    // Explicit override must still be honored even across an obstructed corridor.
    let of_explicit = set_line_sides(&of, &ol, Some(Side::Right), Some(Side::Left));
    check(
        resolve_all_line_sides(&of_explicit)[0] == (Side::Right, Side::Left),
        "explicit side override was not honored",
    )?;

    // Decision Yes branch with bottom-right document callout keeps Right exit (Yes convention)
    // and chooses clean Top entry on lower-right target instead of cutting through callout.
    let (df, Some(dec)) = place_step(&base, StepKind::Decision, GridSlot::new(&l0, 0, 0)) else {
        return Err("failed placing decision".to_owned());
    };
    let df = set_document(&df, &dec, Some("Checklist".to_owned()));
    let (df, Some(tgt)) = place_step(&df, StepKind::Process, GridSlot::new(&l1, 0, 1)) else {
        return Err("failed placing decision target".to_owned());
    };
    let (df, Some(dl)) = add_line(&df, End::auto(&dec), End::auto(&tgt)) else {
        return Err("failed adding decision line".to_owned());
    };
    let df = set_label(&df, &dl, Some("Yes".to_owned()));
    let df_ends = resolve_all_line_sides(&df);
    check(
        df_ends[0] == (Side::Right, Side::Top),
        format!(
            "Decision Yes with doc callout should choose (Right, Top), got {:?}",
            df_ends[0]
        ),
    )?;
    // preview_line_sides must match resolve_all_line_sides for both new and reconnected lines,
    // including Decision Yes/No conventions and port deconfliction.
    let df_layout = layout_flow(&df);
    let reconn_preview = preview_line_sides(
        &df,
        &df_layout,
        Some(&dl),
        &End::auto(&dec),
        &End::auto(&tgt),
    );
    check(
        reconn_preview == Some(df_ends[0]),
        format!(
            "preview_line_sides reconnect mismatch: preview={reconn_preview:?}, actual={:?}",
            df_ends[0]
        ),
    )?;
    let (df2, Some(extra)) = place_step(&df, StepKind::Process, GridSlot::new(&l0, 0, 1)) else {
        return Err("failed placing extra step".to_owned());
    };
    let df2_layout = layout_flow(&df2);
    let cand_from = End::auto(&dec);
    let cand_to = End::auto(&extra);
    let add_preview = preview_line_sides(&df2, &df2_layout, None, &cand_from, &cand_to);
    let (df3, Some(new_lid)) = add_line(&df2, cand_from, cand_to) else {
        return Err("failed adding extra line".to_owned());
    };
    let new_idx = df3
        .lines
        .iter()
        .position(|l| l.id == new_lid)
        .ok_or_else(|| "missing newly added line".to_owned())?;
    let actual_new = resolve_all_line_sides(&df3)[new_idx];
    check(
        add_preview == Some(actual_new),
        format!(
            "preview_line_sides add mismatch with port deconfliction: preview={add_preview:?}, actual={actual_new:?}"
        ),
    )?;

    Ok(())
}
