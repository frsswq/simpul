//! Generative and metamorphic property checks covering recent bug fixes (`0a9cd10`,
//! `596659c`, `1ee8a88`, `d9cc3ec`) and proven implicit invariants (J-1, J-2, J-3, A-1, P-1,
//! `project_flow_outline` partition/reachability/loop soundness).

use std::collections::{HashMap, HashSet, VecDeque};

use flow_core::{
    AuditSeverity, End, Flow, GridSlot, MAX_LABEL_OFFSET_PX, Point, Side, StepKind, Waypoint,
    add_lane, add_line, audit_flow, estimate_line_label_box, label_overlaps_path, layout_flow,
    line_hops, line_label_center_with_offset, load_flow_bytes, move_step_to_lane, new_flow,
    place_step, project_flow_outline, set_label, set_line_label_offset, set_page_breaks,
    set_step_row_span, swap_steps, write_drawio, write_jalur_json, write_vsdx,
};

use crate::properties::{Rng, gen_valid_flow};
use crate::{check, is_orthogonal};

pub(crate) fn run_hardening_properties(rng: &mut Rng) -> Result<(), String> {
    prop_fan_in_and_fan_out_shared_trunk(rng)?;
    prop_jalur_interop_counterexamples_and_fuzz(rng)?;
    prop_audit_permutation_invariance_and_laws(rng)?;
    prop_page_breaks_empty_invariant_and_roundtrip(rng)?;
    prop_swap_steps_move_lane_and_outline_laws(rng)?;
    prop_connector_label_offsets_fuzz(rng)?;
    Ok(())
}

/// Historical Bug `0a9cd10`: fan-in and fan-out connectors sharing an endpoint must merge cleanly
/// onto one trunk without jogging apart or creating false T-junction crossing hops.
fn prop_fan_in_and_fan_out_shared_trunk(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..32 {
        let mut flow = new_flow("Fan Trunk");
        flow = add_lane(&flow, "Lane 2");
        flow = add_lane(&flow, "Lane 3");
        let fan_in = rng.bool();
        let hub_lane = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
        let hub_col = if fan_in { 2 } else { 0 };
        let branch_col = if fan_in { 0 } else { 2 };
        let (f1, Some(hub)) = place_step(
            &flow,
            StepKind::Process,
            GridSlot::new(&hub_lane, 0, hub_col),
        ) else {
            return Err(format!("trial {trial}: failed placing hub"));
        };
        flow = f1;

        let branch_count = 2 + rng.usize(2);
        let mut branches = Vec::new();
        for lane in flow.lanes.clone().into_iter().take(branch_count) {
            let (next, added) = place_step(
                &flow,
                StepKind::Process,
                GridSlot::new(&lane.id, 0, branch_col),
            );
            flow = next;
            if let Some(id) = added {
                branches.push(id);
            }
        }
        let hub_side = if fan_in { Side::Left } else { Side::Right };
        let branch_side = if fan_in { Side::Right } else { Side::Left };
        for b in &branches {
            let (from, to) = if fan_in {
                (
                    End::with_side(b, branch_side),
                    End::with_side(&hub, hub_side),
                )
            } else {
                (
                    End::with_side(&hub, hub_side),
                    End::with_side(b, branch_side),
                )
            };
            flow = add_line(&flow, from, to).0;
        }
        flow.check_invariants()?;

        let layout = layout_flow(&flow);
        let hops = line_hops(&layout.line_paths);
        let hub_rect = layout
            .step_rect(&hub)
            .ok_or_else(|| format!("trial {trial}: missing hub rect"))?;
        let hub_y = hub_rect.center().y;

        for (i, path) in layout.line_paths.iter().enumerate() {
            check(
                is_orthogonal(path),
                format!("trial {trial} line {i}: non-orthogonal fan path"),
            )?;
            // Every branch must enter/exit straight along the hub's centerline without jogging off.
            let (ep, adj) = if fan_in {
                (path[path.len() - 1], path[path.len() - 2])
            } else {
                (path[0], path[1])
            };
            check(
                (ep.y - hub_y).abs() < 1.0 && (adj.y - hub_y).abs() < 1.0,
                format!(
                    "trial {trial} line {i}: fan connector did not share hub trunk y={hub_y}: {path:?}"
                ),
            )?;
            // T-junction joins onto a shared trunk must not produce spurious jump hops.
            check(
                hops[i].is_empty(),
                format!(
                    "trial {trial} line {i}: false crossing hop on shared fan trunk: {:?}",
                    hops[i]
                ),
            )?;
        }
    }
    Ok(())
}

/// Counterexamples J-1, J-2, J-3 + Bug `d9cc3ec`: jalur JSON import must sanitize colliding
/// node/edge IDs, deduplicate directed edges, clamp extreme columns, and survive randomized fuzz.
fn prop_jalur_interop_counterexamples_and_fuzz(rng: &mut Rng) -> Result<(), String> {
    // J-1 (colliding node/edge IDs + empty edge ID colliding with node "line_1"),
    // J-2 (duplicate directed edges), and J-3 (u16::MAX column).
    let adversarial = r#"{
        "title": "Adversarial Jalur",
        "lanes": [{ "id": "l0", "title": "Ops" }],
        "nodes": [
            { "id": "e1", "lane": 0, "kind": "Start", "label": "Start", "col": 0 },
            { "id": "line_1", "lane": 0, "kind": "Process", "label": "Work", "col": 65535 },
            { "id": "end", "lane": 0, "kind": "End", "label": "End" }
        ],
        "edges": [
            { "id": "", "from": 0, "to": 1, "label": "" },
            { "id": "e1", "from": 0, "to": 1, "label": "dup" },
            { "id": "e1", "from": 1, "to": 2, "label": "" },
            { "id": "self", "from": 1, "to": 1, "label": "loop" }
        ]
    }"#;
    let imported = load_flow_bytes(adversarial.as_bytes())
        .map_err(|e| format!("adversarial jalur import failed: {e}"))?;
    imported
        .check_invariants()
        .map_err(|e| format!("adversarial jalur invariants failed: {e}"))?;
    check(
        imported.lines.len() == 2 && imported.steps.iter().all(|s| s.col <= 512),
        format!(
            "adversarial jalur did not deduplicate/clamp: lines={}, max_col={:?}",
            imported.lines.len(),
            imported.steps.iter().map(|s| s.col).max()
        ),
    )?;

    // Round-trip 60 randomized valid flows through write_jalur_json -> load_flow_bytes.
    for trial in 0..60 {
        let flow = gen_valid_flow(rng, 4, 10);
        let json =
            write_jalur_json(&flow).map_err(|e| format!("trial {trial} write_jalur_json: {e}"))?;
        let reloaded = load_flow_bytes(json.as_bytes())
            .map_err(|e| format!("trial {trial} load_flow_bytes(jalur): {e}"))?;
        reloaded
            .check_invariants()
            .map_err(|e| format!("trial {trial} jalur invariants: {e}"))?;
        check(
            reloaded.lanes.len() == flow.lanes.len()
                && reloaded.steps.len() == flow.steps.len()
                && reloaded.lines.len() == flow.lines.len(),
            format!("trial {trial}: jalur round-trip count mismatch"),
        )?;
        // Semantic audit counts must be preserved across jalur export/import.
        let orig_audit = audit_flow(&flow);
        let new_audit = audit_flow(&reloaded);
        check(
            orig_audit.error_count() == new_audit.error_count()
                && orig_audit.warning_count() == new_audit.warning_count(),
            format!(
                "trial {trial}: jalur round-trip altered audit counts ({}/{} vs {}/{})",
                orig_audit.error_count(),
                orig_audit.warning_count(),
                new_audit.error_count(),
                new_audit.warning_count()
            ),
        )?;
    }

    // Randomized synthetic jalur payloads with missing cols, cycles, colliding IDs, duplicate edges.
    let kinds = [
        "Start",
        "Process",
        "Decision",
        "Subprocess",
        "End",
        "Unknown",
    ];
    for trial in 0..40 {
        let n_lanes = 1 + rng.usize(3);
        let n_nodes = 1 + rng.usize(8);
        let n_edges = rng.usize(14);
        let mut lanes_json = Vec::new();
        for i in 0..n_lanes {
            let id = if rng.bool() {
                format!("l{i}")
            } else {
                String::new()
            };
            lanes_json.push(format!(r#"{{"id":"{id}","title":"Lane {i}"}}"#));
        }
        let mut nodes_json = Vec::new();
        for i in 0..n_nodes {
            let id = *rng.pick(&["", "e1", "line_1", "n1", "dup"]);
            let col_part = match rng.usize(4) {
                0 => String::new(),
                1 => format!(r#","col":{}"#, rng.usize(12)),
                2 => r#","col":65535"#.to_owned(),
                _ => format!(r#","col":{}"#, i % 3),
            };
            let kind = *rng.pick(&kinds);
            let lane = rng.usize(n_lanes + 2);
            nodes_json.push(format!(
                r#"{{"id":"{id}","lane":{lane},"kind":"{kind}","label":"Step {i}"{col_part}}}"#
            ));
        }
        let mut edges_json = Vec::new();
        for _ in 0..n_edges {
            let id = *rng.pick(&["", "e1", "line_1", "n1", "dup"]);
            let from = rng.usize(n_nodes + 1);
            let to = rng.usize(n_nodes + 1);
            let lbl = *rng.pick(&["", "Yes", "No"]);
            edges_json.push(format!(
                r#"{{"id":"{id}","from":{from},"to":{to},"label":"{lbl}"}}"#
            ));
        }
        let payload = format!(
            r#"{{"title":"Fuzz {trial}","lanes":[{}],"nodes":[{}],"edges":[{}]}}"#,
            lanes_json.join(","),
            nodes_json.join(","),
            edges_json.join(","),
        );
        let flow = load_flow_bytes(payload.as_bytes())
            .map_err(|e| format!("trial {trial} synthetic jalur failed: {e}"))?;
        flow.check_invariants()
            .map_err(|e| format!("trial {trial} synthetic jalur invariants: {e}"))?;
        check(
            flow.steps.iter().all(|s| s.col <= 512),
            format!("trial {trial}: synthetic jalur exceeded col bound"),
        )?;
    }
    Ok(())
}

/// Counterexample A-1: `audit_flow` must be strictly invariant under arbitrary permutations of
/// `flow.steps` and `flow.lines`, including Decisions with multiple unlabeled outgoing branches.
fn prop_audit_permutation_invariance_and_laws(rng: &mut Rng) -> Result<(), String> {
    // Explicit A-1 regression: Decision with 2 unlabeled outgoing branches in reversed line order.
    let f = new_flow("A1");
    let l0 = f.lanes[0].id.clone();
    let (f, Some(dec)) = place_step(&f, StepKind::Decision, GridSlot::new(&l0, 0, 0)) else {
        return Err("A1: failed placing decision".to_owned());
    };
    let (f, Some(p1)) = place_step(&f, StepKind::Process, GridSlot::new(&l0, 0, 1)) else {
        return Err("A1: failed placing p1".to_owned());
    };
    let (f, Some(p2)) = place_step(&f, StepKind::Process, GridSlot::new(&l0, 1, 1)) else {
        return Err("A1: failed placing p2".to_owned());
    };
    let (f, _) = add_line(&f, End::auto(&dec), End::auto(&p1));
    let (f, _) = add_line(&f, End::auto(&dec), End::auto(&p2));
    let mut reversed = f.clone();
    reversed.lines.reverse();
    check(
        audit_flow(&f) == audit_flow(&reversed),
        "A-1 violated: audit_flow order depended on flow.lines insertion order",
    )?;

    // Permutation invariance across 60 randomized flows.
    for trial in 0..60 {
        let flow = gen_valid_flow(rng, 3, 9);
        let baseline = audit_flow(&flow);
        let mut perm = flow.clone();
        shuffle(&mut perm.steps, rng);
        shuffle(&mut perm.lines, rng);
        check(
            audit_flow(&perm) == baseline,
            format!("trial {trial}: audit_flow changed under step/line permutation"),
        )?;
        // Every diagnostic referencing a step/line must point to an existing entity.
        let step_ids: HashSet<&str> = flow.steps.iter().map(|s| s.id.as_str()).collect();
        let line_ids: HashSet<&str> = flow.lines.iter().map(|l| l.id.as_str()).collect();
        for d in &baseline.diagnostics {
            if let Some(ref sid) = d.step_id {
                check(
                    step_ids.contains(sid.as_str()),
                    format!("trial {trial}: diagnostic references missing step {sid}"),
                )?;
            }
            if let Some(ref lid) = d.line_id {
                check(
                    line_ids.contains(lid.as_str()),
                    format!("trial {trial}: diagnostic references missing line {lid}"),
                )?;
            }
        }
        // Empty flow is always clean.
        if flow.steps.is_empty() {
            check(
                baseline.is_clean(),
                format!("trial {trial}: empty flow not clean"),
            )?;
        }
        // Removing all Start steps from a non-empty flow must warn.
        if !flow.steps.is_empty() && !flow.steps.iter().any(|s| s.kind == StepKind::Start) {
            check(
                baseline
                    .diagnostics
                    .iter()
                    .any(|d| d.severity == AuditSeverity::Warning && d.step_id.is_none()),
                format!("trial {trial}: missing Start did not emit flow-level warning"),
            )?;
        }
    }
    Ok(())
}

/// Counterexample P-1: empty `Some(vec![])` in `page_breaks` violates `ValidPageBreaks`, while
/// `set_page_breaks(&flow, vec![])` normalizes to `None` and round-trips losslessly.
fn prop_page_breaks_empty_invariant_and_roundtrip(rng: &mut Rng) -> Result<(), String> {
    let mut bad = new_flow("P1");
    bad.page_breaks = Some(Vec::new());
    check(
        bad.check_invariants().is_err(),
        "P-1 violated: Flow::check_invariants accepted empty Some(vec![]) page_breaks",
    )?;

    for trial in 0..12 {
        let base = gen_valid_flow(rng, 2, 6);
        let cleared = set_page_breaks(&base, Vec::new());
        cleared.check_invariants()?;
        check(
            cleared.page_breaks.is_none(),
            format!("trial {trial}: set_page_breaks(vec![]) did not normalize to None"),
        )?;
        let xml = write_drawio(&cleared);
        let from_drawio = load_flow_bytes(xml.as_bytes())
            .map_err(|e| format!("trial {trial} drawio reload: {e}"))?;
        check(
            from_drawio == cleared,
            format!("trial {trial}: cleared page_breaks drifted through .drawio"),
        )?;
        let vsdx = write_vsdx(&cleared).map_err(|e| format!("trial {trial} write_vsdx: {e}"))?;
        let from_vsdx =
            load_flow_bytes(&vsdx).map_err(|e| format!("trial {trial} vsdx reload: {e}"))?;
        check(
            from_vsdx == cleared,
            format!("trial {trial}: cleared page_breaks drifted through .vsdx"),
        )?;
    }
    Ok(())
}

/// Bug `596659c` + implicit outline invariants: randomized `move_step_to_lane`, `swap_steps`
/// (including multi-row spans), and `project_flow_outline` partition/reachability/loop laws.
fn prop_swap_steps_move_lane_and_outline_laws(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..60 {
        let mut flow = gen_valid_flow(rng, 3, 8);
        // Occasionally add a cross-lane span to stress span handling in swap/move.
        if flow.lanes.len() >= 2
            && let Some(cand) = flow
                .steps
                .iter()
                .find(|s| s.kind.allows_span() && s.lane == flow.lanes[0].id)
                .map(|s| (s.id.clone(), s.track))
        {
            let l0 = flow.lanes[0].id.clone();
            let l1 = flow.lanes[1].id.clone();
            flow = set_step_row_span(&flow, &cand.0, &l0, cand.1, &l1, 0);
        }
        flow.check_invariants()?;
        check_outline_laws(&flow, trial)?;

        if let Some(step) = flow.steps.first().cloned() {
            let target_lane = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
            let moved = move_step_to_lane(&flow, &step.id, &target_lane);
            moved
                .check_invariants()
                .map_err(|e| format!("trial {trial} move_step_to_lane: {e}"))?;
            let after = moved
                .steps
                .iter()
                .find(|s| s.id == step.id)
                .ok_or_else(|| format!("trial {trial}: move_step_to_lane lost step"))?;
            check(
                after.lane == target_lane && after.col == step.col && after.end_lane.is_none(),
                format!("trial {trial}: move_step_to_lane broke lane/col/collapse"),
            )?;
        }

        if flow.steps.len() >= 2 {
            let i = rng.usize(flow.steps.len());
            let mut j = rng.usize(flow.steps.len());
            if j == i {
                j = (i + 1) % flow.steps.len();
            }
            let a = flow.steps[i].clone();
            let b = flow.steps[j].clone();
            let swapped = swap_steps(&flow, &a.id, &b.id);
            swapped
                .check_invariants()
                .map_err(|e| format!("trial {trial} swap_steps: {e}"))?;
            let a_after = swapped
                .steps
                .iter()
                .find(|s| s.id == a.id)
                .ok_or_else(|| format!("trial {trial}: swap lost a"))?;
            let b_after = swapped
                .steps
                .iter()
                .find(|s| s.id == b.id)
                .ok_or_else(|| format!("trial {trial}: swap lost b"))?;
            check(
                a_after.lane == a.lane && b_after.lane == b.lane,
                format!("trial {trial}: swap_steps changed step swimlanes"),
            )?;
            // Double swap restores the exact directed edge pair set.
            let back = swap_steps(&swapped, &a.id, &b.id);
            back.check_invariants()?;
            let orig_pairs: HashSet<(&str, &str)> = flow
                .lines
                .iter()
                .map(|l| (l.from.step.as_str(), l.to.step.as_str()))
                .collect();
            let back_pairs: HashSet<(&str, &str)> = back
                .lines
                .iter()
                .map(|l| (l.from.step.as_str(), l.to.step.as_str()))
                .collect();
            check(
                orig_pairs == back_pairs,
                format!("trial {trial}: double swap_steps did not restore edge pairs"),
            )?;
            check_outline_laws(&swapped, trial)?;
        }
    }
    Ok(())
}

fn check_outline_laws(flow: &Flow, trial: usize) -> Result<(), String> {
    let outline = project_flow_outline(flow);
    let mut seen: HashSet<&str> = HashSet::new();
    for row in outline.steps.iter().chain(outline.disconnected.iter()) {
        check(
            seen.insert(row.step_id.as_str()),
            format!("trial {trial}: duplicate step {} in outline", row.step_id),
        )?;
    }
    check(
        seen.len() == flow.steps.len(),
        format!(
            "trial {trial}: outline covered {}/{} steps",
            seen.len(),
            flow.steps.len()
        ),
    )?;

    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for l in &flow.lines {
        adj.entry(l.from.step.as_str())
            .or_default()
            .push(l.to.step.as_str());
    }
    // Loop flag must only be set when `to_step_id` can actually reach `row.step_id` (real cycle).
    for row in outline.steps.iter().chain(outline.disconnected.iter()) {
        for next in &row.next {
            if next.is_loop {
                check(
                    graph_reaches(&adj, &next.to_step_id, &row.step_id),
                    format!(
                        "trial {trial}: non-cycle edge {}->{} marked as loop",
                        row.step_id, next.to_step_id
                    ),
                )?;
            }
        }
    }
    Ok(())
}

fn graph_reaches(adj: &HashMap<&str, Vec<&str>>, start: &str, goal: &str) -> bool {
    if start == goal {
        return true;
    }
    let mut visited: HashSet<&str> = HashSet::from([start]);
    let mut queue: VecDeque<&str> = VecDeque::from([start]);
    while let Some(u) = queue.pop_front() {
        if let Some(nbrs) = adj.get(u) {
            for &v in nbrs {
                if v == goal {
                    return true;
                }
                if visited.insert(v) {
                    queue.push_back(v);
                }
            }
        }
    }
    false
}

/// Bug `1ee8a88`: beside-line connector label placement and drag offset clamping + round-trip.
fn prop_connector_label_offsets_fuzz(rng: &mut Rng) -> Result<(), String> {
    let labels = ["Yes", "No", "Approved", "Escalate to Legal"];
    for trial in 0..24 {
        let lbl = *rng.pick(&labels);
        let (w, h) = estimate_line_label_box(lbl, 10.0, rng.bool());
        let horizontal = rng.bool();
        let dir = if rng.bool() { 1.0 } else { -1.0 };
        let seg = if horizontal {
            [
                Point::new(200.0, 200.0),
                Point::new(200.0 + dir * 120.0, 200.0),
            ]
        } else {
            [
                Point::new(200.0, 200.0),
                Point::new(200.0, 200.0 + dir * 120.0),
            ]
        };
        let center = line_label_center_with_offset(&seg, w, h, None)
            .ok_or_else(|| format!("trial {trial}: missing default label center"))?;
        check(
            !label_overlaps_path(&seg, center, w, h),
            format!("trial {trial}: default beside-line label '{lbl}' overlapped straight segment"),
        )?;

        let mut flow = gen_valid_flow(rng, 2, 5);
        if let Some(line_id) = flow.lines.first().map(|l| l.id.clone()) {
            flow = set_label(&flow, &line_id, Some(lbl.to_owned()));
            let raw_dx = (rng.usize(2400) as i32) - 1200;
            let raw_dy = (rng.usize(2400) as i32) - 1200;
            flow = set_line_label_offset(&flow, &line_id, Some(Waypoint::new(raw_dx, raw_dy)));
            let expected = {
                let cx = raw_dx.clamp(-MAX_LABEL_OFFSET_PX, MAX_LABEL_OFFSET_PX);
                let cy = raw_dy.clamp(-MAX_LABEL_OFFSET_PX, MAX_LABEL_OFFSET_PX);
                (cx != 0 || cy != 0).then_some(Waypoint::new(cx, cy))
            };
            let actual = flow
                .lines
                .iter()
                .find(|l| l.id == line_id)
                .and_then(|l| l.label_offset);
            check(
                actual == expected,
                format!("trial {trial}: label offset {actual:?} != {expected:?}"),
            )?;
            if trial < 8 {
                let xml = write_drawio(&flow);
                let from_drawio = load_flow_bytes(xml.as_bytes())
                    .map_err(|e| format!("trial {trial} drawio label reload: {e}"))?;
                check(
                    from_drawio == flow,
                    format!("trial {trial}: draw.io round-trip altered label_offset"),
                )?;
                let vsdx = write_vsdx(&flow)
                    .map_err(|e| format!("trial {trial} vsdx label write: {e}"))?;
                let from_vsdx = load_flow_bytes(&vsdx)
                    .map_err(|e| format!("trial {trial} vsdx label reload: {e}"))?;
                check(
                    from_vsdx == flow,
                    format!("trial {trial}: vsdx round-trip altered label_offset"),
                )?;
            }
        }
    }
    Ok(())
}

fn shuffle<T>(items: &mut [T], rng: &mut Rng) {
    for i in (1..items.len()).rev() {
        let j = rng.usize(i + 1);
        items.swap(i, j);
    }
}
