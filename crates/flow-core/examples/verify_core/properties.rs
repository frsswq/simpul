//! Generative property tests covering every historical bug fixed in git history,
//! every discovered counterexample, and all implicit `flow-core` invariants.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use flow_core::{
    DocumentStyle, End, Flow, GridSlot, History, Lane, LayoutSpacing, RawPlacedStep, Side,
    StepKind, TextStyle, add_line, load_flow_bytes, load_workbook_bytes, place_step,
    quantize_steps_to_grid, reconnect_line, remove_lane, renumber, set_document,
    set_document_style, set_label, set_lanes, toggle_step_number, update_step_kind,
    update_step_number, update_step_text,
};

use crate::{
    check, prop_decision, prop_export, prop_features, prop_hardening, prop_layout, prop_opc,
    prop_regressions,
};

/// Deterministic `SplitMix64` PRNG for reproducible property generation without extra dependencies.
pub(crate) struct Rng {
    state: u64,
}

impl Rng {
    pub(crate) const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }

    pub(crate) fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.usize(items.len())]
    }

    pub(crate) fn side(&mut self) -> Side {
        *self.pick(&Side::ALL)
    }

    pub(crate) fn kind(&mut self) -> StepKind {
        *self.pick(&StepKind::ALL)
    }

    pub(crate) fn text(&mut self) -> String {
        const WORDS: [&str; 10] = [
            "Review",
            "Approve",
            "Draft <Spec>",
            "R&D & QA",
            "Check \"OK\"",
            "Sign-Off",
            "Archive",
            "Escalation",
            "Submit",
            "Validate",
        ];
        (*self.pick(&WORDS)).to_owned()
    }
}

/// Generate a random valid `Flow` satisfying all structural and policy invariants.
pub(crate) fn gen_valid_flow(rng: &mut Rng, max_lanes: usize, max_steps: usize) -> Flow {
    let lane_count = 1 + rng.usize(max_lanes.max(1));
    let mut flow = Flow {
        id: format!("flow-{}", rng.usize(1000)),
        template: "sop".to_owned(),
        fields: BTreeMap::from([
            ("title".to_owned(), rng.text()),
            (
                "code".to_owned(),
                format!("SOP-{:02}.{:02}", rng.usize(99), rng.usize(99)),
            ),
            ("version".to_owned(), format!("{}.0", 1 + rng.usize(5))),
        ]),
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing::default(),
        lanes: (0..lane_count)
            .map(|i| Lane {
                id: format!("l{i}"),
                name: format!("Lane {} & Co", i + 1),
                style: TextStyle::default(),
            })
            .collect(),
        steps: Vec::new(),
        lines: Vec::new(),
    };

    let target_steps = rng.usize(max_steps + 1);
    for _ in 0..target_steps {
        let lane_id = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
        let col = rng.usize(6) as u16;
        let track = rng.usize(3) as u16;
        let kind = rng.kind();
        let (next, added) = place_step(&flow, kind, GridSlot::new(&lane_id, track, col));
        flow = next;
        if let Some(step_id) = added {
            flow = update_step_text(&flow, &step_id, rng.text());
            if rng.bool() {
                flow = set_document(&flow, &step_id, Some(rng.text()));
                if rng.bool() {
                    flow = set_document_style(&flow, &step_id, DocumentStyle::Multiple);
                }
            }
            if rng.usize(3) == 0 {
                flow = toggle_step_number(&flow, &step_id);
            }
        }
    }

    let step_count = flow.steps.len();
    if step_count >= 2 {
        let target_lines = rng.usize((step_count * 2).min(12));
        for _ in 0..target_lines {
            let from_id = flow.steps[rng.usize(step_count)].id.clone();
            let to_id = flow.steps[rng.usize(step_count)].id.clone();
            let from_side = rng.bool().then(|| rng.side());
            let to_side = rng.bool().then(|| rng.side());
            let (next, added) = add_line(
                &flow,
                End {
                    step: from_id,
                    side: from_side,
                    anchor: None,
                },
                End {
                    step: to_id,
                    side: to_side,
                    anchor: None,
                },
            );
            flow = next;
            if let Some(lid) = added
                && rng.usize(3) == 0
            {
                let lbl = *rng.pick(&["Yes", "No", "A & B", "Retry <1>"]);
                flow = set_label(&flow, &lid, Some(lbl.to_owned()));
            }
        }
    }

    flow
}

/// Historical Bugs H1/H2 (`12d17ce`) + Counterexample I-2 (`DisjointStepLineIds`):
/// `add_line` and `reconnect_line` reject unknown endpoints, self-loops, and duplicates,
/// and newly allocated step/line IDs never collide across namespaces.
fn prop_line_guards_and_disjoint_ids(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..150 {
        let flow = gen_valid_flow(rng, 3, 6);
        flow.check_invariants()
            .map_err(|e| format!("trial {trial} init: {e}"))?;

        // Force steps with line-like IDs ("l1", "l2") and lines with step-like IDs ("s1", "s2")
        // to test cross-namespace disjointness when adding new steps and lines.
        if flow.steps.len() >= 2 {
            let mut custom = flow.clone();
            custom.lines.clear();
            "l1".clone_into(&mut custom.steps[0].id);
            "l2".clone_into(&mut custom.steps[1].id);
            custom.check_invariants()?;
            let (with_line, line_id) = add_line(&custom, End::auto("l1"), End::auto("l2"));
            with_line
                .check_invariants()
                .map_err(|e| format!("trial {trial} disjoint add_line: {e}"))?;
            check(
                line_id
                    .as_deref()
                    .is_some_and(|id| id != "l1" && id != "l2"),
                format!("trial {trial}: add_line collided with step IDs: {line_id:?}"),
            )?;

            // Now rename that line to "s1" and verify place_step avoids "s1".
            let mut line_as_s1 = with_line;
            "s1".clone_into(&mut line_as_s1.lines[0].id);
            line_as_s1.check_invariants()?;
            let lane0 = line_as_s1.lanes[0].id.clone();
            let (with_step, step_id) =
                place_step(&line_as_s1, StepKind::Process, GridSlot::new(&lane0, 0, 9));
            with_step
                .check_invariants()
                .map_err(|e| format!("trial {trial} disjoint place_step: {e}"))?;
            check(
                step_id.as_deref() != Some("s1"),
                format!("trial {trial}: place_step collided with line ID 's1'"),
            )?;
        }

        // Reject missing endpoints and self-loops on add_line.
        let ghost = "ghost-step-id";
        let (after_ghost, ghost_line) = add_line(&flow, End::auto(ghost), End::auto("s1"));
        check(
            ghost_line.is_none() && after_ghost == flow,
            format!("trial {trial}: add_line accepted unknown endpoint"),
        )?;
        if let Some(step) = flow.steps.first() {
            let sid = step.id.clone();
            let (after_self, self_line) = add_line(&flow, End::auto(&sid), End::auto(&sid));
            check(
                self_line.is_none() && after_self == flow,
                format!("trial {trial}: add_line accepted self-loop"),
            )?;
        }

        // Reject missing endpoints, self-loops, and duplicate pairs on reconnect_line.
        if let Some(line) = flow.lines.first().cloned() {
            let bad_ghost = reconnect_line(&flow, &line.id, End::auto(ghost), line.to.clone());
            check(
                bad_ghost == flow,
                format!("trial {trial}: reconnect_line accepted unknown endpoint"),
            )?;
            let bad_self = reconnect_line(
                &flow,
                &line.id,
                End::auto(&line.from.step),
                End::auto(&line.from.step),
            );
            check(
                bad_self == flow,
                format!("trial {trial}: reconnect_line accepted self-loop"),
            )?;
            if let Some(other) = flow.lines.get(1).cloned() {
                let bad_dup = reconnect_line(
                    &flow,
                    &line.id,
                    End::auto(&other.from.step),
                    End::auto(&other.to.step),
                );
                check(
                    bad_dup == flow,
                    format!("trial {trial}: reconnect_line created duplicate directed edge"),
                )?;
            }
        }
    }
    Ok(())
}

/// Historical Bug H3 (`12d17ce`) + Counterexample I-1 (`UniqueLaneIds`):
/// `set_lanes` rejects empty lane lists and duplicate lane IDs, and lane removal / reassignment
/// preserves all invariants.
fn prop_set_lanes_and_lane_ops(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..120 {
        let flow = gen_valid_flow(rng, 4, 10);
        flow.check_invariants()?;

        // Empty lane list must be rejected.
        let after_empty = set_lanes(&flow, Vec::new());
        check(
            after_empty == flow,
            format!("trial {trial}: set_lanes accepted empty lane list"),
        )?;

        // Duplicate lane IDs must be rejected.
        let dup_lanes = vec![
            Lane {
                id: "dup".to_owned(),
                name: "First".to_owned(),
                style: TextStyle::default(),
            },
            Lane {
                id: "dup".to_owned(),
                name: "Second".to_owned(),
                style: TextStyle::default(),
            },
        ];
        let after_dup = set_lanes(&flow, dup_lanes);
        check(
            after_dup == flow,
            format!("trial {trial}: set_lanes accepted duplicate lane IDs"),
        )?;
        after_dup.check_invariants()?;

        // Subset of lanes (reassignment to fallback lane with potential slot collisions) must hold.
        let kept = vec![flow.lanes[rng.usize(flow.lanes.len())].clone()];
        let reassigned = set_lanes(&flow, kept);
        reassigned
            .check_invariants()
            .map_err(|e| format!("trial {trial} set_lanes subset: {e}"))?;
        check(
            reassigned.steps.len() == flow.steps.len(),
            format!("trial {trial}: set_lanes lost steps during reassignment"),
        )?;

        // Removing all lanes except 1 never removes the last lane.
        let mut cur = flow;
        while cur.lanes.len() > 1 {
            let idx = rng.usize(cur.lanes.len());
            let lid = cur.lanes[idx].id.clone();
            cur = remove_lane(&cur, &lid);
            cur.check_invariants()
                .map_err(|e| format!("trial {trial} remove_lane: {e}"))?;
        }
        let last_id = cur.lanes[0].id.clone();
        let after_last = remove_lane(&cur, &last_id);
        check(
            after_last.lanes.len() == 1,
            format!("trial {trial}: remove_lane removed last lane"),
        )?;
    }
    Ok(())
}

/// Boundary checks: `load_flow_bytes` and `load_workbook_bytes` reject unsupported `.json`,
/// corrupt bytes, and invalid XML, while `quantize_steps_to_grid` normalizes arbitrary finite
/// positions and gapped tracks into invariant-valid strict-grid steps.
fn prop_load_and_quantize_boundary(rng: &mut Rng) -> Result<(), String> {
    let rejected: [(&str, &[u8]); 5] = [
        ("empty", b""),
        (
            "json object",
            br#"{"id":"x","template":"sop","lanes":[],"steps":[],"lines":[]}"#,
        ),
        ("json array", b"[]"),
        ("plain text", b"hello world"),
        ("non-utf8", &[0xFF, 0xFE, 0x00, 0x01]),
    ];
    for (name, raw) in rejected {
        check(
            load_flow_bytes(raw).is_err(),
            format!("load_flow_bytes accepted invalid input: {name}"),
        )?;
        check(
            load_workbook_bytes(raw).is_err(),
            format!("load_workbook_bytes accepted invalid input: {name}"),
        )?;
    }

    let lanes = vec![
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
    for trial in 0..80 {
        let track_gap = 2 + (rng.usize(10) as u16);
        let col = rng.usize(5) as u16;
        let x1 = 150.0 + (rng.usize(400) as f64);
        let y1 = 80.0 + (rng.usize(200) as f64);
        let x2 = 150.0 + (rng.usize(400) as f64);
        let y2 = 80.0 + (rng.usize(200) as f64);
        let steps = quantize_steps_to_grid(
            &lanes,
            vec![
                RawPlacedStep {
                    id: "s1".to_owned(),
                    number: "99".to_owned(),
                    kind: StepKind::Start,
                    text: "Go".to_owned(),
                    lane: "missing".to_owned(),
                    end_lane: None,
                    center_x: x1,
                    center_y: y1,
                    document: Some("Bad".to_owned()),
                    document_style: DocumentStyle::Multiple,
                    explicit_col: Some(col),
                    explicit_track: Some(track_gap),
                    explicit_end_track: None,
                    style: TextStyle::default(),
                },
                RawPlacedStep {
                    id: "s2".to_owned(),
                    number: "1".to_owned(),
                    kind: StepKind::Process,
                    text: "Do".to_owned(),
                    lane: "l0".to_owned(),
                    end_lane: None,
                    center_x: x2,
                    center_y: y2,
                    document: Some(String::new()),
                    document_style: DocumentStyle::Multiple,
                    explicit_col: Some(col),
                    explicit_track: Some(track_gap),
                    explicit_end_track: None,
                    style: TextStyle::default(),
                },
            ],
        );
        let flow = Flow {
            id: format!("norm-{trial}"),
            template: "sop".to_owned(),
            fields: BTreeMap::new(),
            logo: None,
            logo_scale_pct: None,
            title_style: TextStyle::default(),
            code_style: TextStyle::default(),
            page_breaks: None,
            spacing: LayoutSpacing::default(),
            lanes: lanes.clone(),
            steps,
            lines: Vec::new(),
        };
        flow.check_invariants()
            .map_err(|e| format!("trial {trial} post-quantize invariants: {e}"))?;
        check(
            flow.steps[0].lane == "l0"
                && flow.steps[0].number.is_empty()
                && flow.steps[0].document.is_none()
                && flow.steps.iter().all(|s| s.track <= 1)
                && flow.steps[1].document.is_none()
                && flow.steps[1].document_style == DocumentStyle::Single,
            format!(
                "trial {trial}: quantizer did not normalize terminal/document/track fields: {:?}",
                flow.steps
            ),
        )?;
    }
    Ok(())
}

/// Historical Bug H5 (`12d17ce`) + Proven `UndoHistory.tla` Invariants:
/// Randomized traces across `push`, `push_coalesced`, `undo`, `redo`, `reset`, and clock
/// advances never violate `History::check_invariants()`, never produce a no-op undo/redo,
/// and satisfy exact undo<->redo round-trips.
fn prop_history_coalescing_and_roundtrip(rng: &mut Rng) -> Result<(), String> {
    let groups = ["g1", "g2", "g3"];
    let base_time = Instant::now();
    let window = Duration::from_millis(500);

    for trial in 0..200 {
        let cap = rng.usize(7); // includes 0 to verify clamping to >= 1
        let mut hist = History::with_capacity(0u8, cap);
        let mut now = base_time;
        hist.check_invariants()
            .map_err(|e| format!("trial {trial} init: {e}"))?;

        for step in 0..45 {
            now += Duration::from_millis((rng.usize(4) as u64) * 250);
            match rng.usize(5) {
                0 => {
                    let val = rng.usize(5) as u8;
                    let before = *hist.current();
                    let changed = hist.push(val);
                    check(
                        changed == (val != before),
                        format!("trial {trial} step {step}: push return mismatch"),
                    )?;
                }
                1 => {
                    let val = rng.usize(5) as u8;
                    let grp = *rng.pick(&groups);
                    let before = *hist.current();
                    let changed = hist.push_coalesced(grp, val, now, window);
                    check(
                        changed == (val != before),
                        format!("trial {trial} step {step}: push_coalesced return mismatch"),
                    )?;
                }
                2 => {
                    let before = *hist.current();
                    if hist.undo() {
                        let after_undo = *hist.current();
                        check(
                            after_undo != before,
                            format!("trial {trial} step {step}: undo was a no-op!"),
                        )?;
                        hist.check_invariants()?;
                        // Immediate redo must restore exact pre-undo present.
                        if rng.bool() {
                            check(
                                hist.redo() && *hist.current() == before,
                                format!("trial {trial} step {step}: redo did not invert undo"),
                            )?;
                        }
                    }
                }
                3 => {
                    let before = *hist.current();
                    if hist.redo() {
                        let after_redo = *hist.current();
                        check(
                            after_redo != before,
                            format!("trial {trial} step {step}: redo was a no-op!"),
                        )?;
                        hist.check_invariants()?;
                        if rng.bool() {
                            check(
                                hist.undo() && *hist.current() == before,
                                format!("trial {trial} step {step}: undo did not invert redo"),
                            )?;
                        }
                    }
                }
                _ => {
                    let val = rng.usize(5) as u8;
                    hist.reset(val);
                    check(
                        !hist.can_undo() && !hist.can_redo() && *hist.current() == val,
                        format!("trial {trial} step {step}: reset did not clear history"),
                    )?;
                }
            }
            hist.check_invariants()
                .map_err(|e| format!("trial {trial} step {step}: {e}"))?;
        }
    }
    Ok(())
}

/// Historical Bug H9 (`7d00cf6`) + Proven `StepPolicy.tla` Invariants:
/// Random sequences of shape kind, document, document style, number, toggle, and renumber edits
/// always uphold terminal restrictions and renumber idempotence.
fn prop_step_policy_and_renumber(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..120 {
        let mut flow = gen_valid_flow(rng, 3, 8);
        for _ in 0..20 {
            if flow.steps.is_empty() {
                break;
            }
            let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
            match rng.usize(6) {
                0 => flow = update_step_kind(&flow, &sid, rng.kind()),
                1 => {
                    let doc = match rng.usize(3) {
                        0 => None,
                        1 => Some(String::new()),
                        _ => Some(rng.text()),
                    };
                    flow = set_document(&flow, &sid, doc);
                }
                2 => {
                    let style = if rng.bool() {
                        DocumentStyle::Multiple
                    } else {
                        DocumentStyle::Single
                    };
                    flow = set_document_style(&flow, &sid, style);
                }
                3 => {
                    let num = if rng.bool() {
                        format!("{}", 1 + rng.usize(20))
                    } else {
                        String::new()
                    };
                    flow = update_step_number(&flow, &sid, num);
                }
                4 => flow = toggle_step_number(&flow, &sid),
                _ => flow = renumber(&flow),
            }
            flow.check_invariants()
                .map_err(|e| format!("trial {trial} step policy: {e}"))?;
        }

        // Renumber must be idempotent and assign contiguous 1..=N.
        let once = renumber(&flow);
        once.check_invariants()?;
        let twice = renumber(&once);
        check(
            once == twice,
            format!("trial {trial}: renumber is not idempotent"),
        )?;
        let mut nums: Vec<usize> = once
            .steps
            .iter()
            .filter(|s| !s.number.is_empty())
            .map(|s| s.number.parse::<usize>().unwrap_or(0))
            .collect();
        nums.sort_unstable();
        let expected: Vec<usize> = (1..=nums.len()).collect();
        check(
            nums == expected,
            format!("trial {trial}: renumber did not produce contiguous 1..=N: {nums:?}"),
        )?;
    }
    Ok(())
}

pub(crate) fn run_all_properties() -> Result<(), String> {
    let mut rng = Rng::new(0x51A0_0001_2026_1206);
    prop_line_guards_and_disjoint_ids(&mut rng)?;
    prop_set_lanes_and_lane_ops(&mut rng)?;
    prop_load_and_quantize_boundary(&mut rng)?;
    prop_history_coalescing_and_roundtrip(&mut rng)?;
    prop_step_policy_and_renumber(&mut rng)?;
    prop_layout::prop_layout_routing_ports_and_hops(&mut rng)?;
    prop_layout::prop_random_edit_sequences_preserve_invariants(&mut rng)?;
    prop_layout::prop_u16_max_overflow_and_col_count()?;
    prop_layout::prop_routing_path_through_and_simplify(&mut rng)?;
    prop_layout::prop_connector_priority_vias_and_ports()?;
    prop_export::prop_vsdx_export_invariants(&mut rng)?;
    prop_export::prop_roundtrip_drawio_vsdx_svg(&mut rng)?;
    prop_export::prop_manual_connector_routing_and_doc_obstacles()?;
    prop_features::prop_clipboard_and_duplicate(&mut rng)?;
    prop_features::prop_pagination_and_multipage_exports(&mut rng)?;
    prop_opc::prop_opc_crowded_pages(&mut rng)?;
    prop_decision::prop_drawio_child_edge_labels()?;
    prop_decision::prop_decision_can_span()?;
    prop_features::prop_draft_library_persistence()?;
    prop_features::prop_custom_logo_roundtrip()?;
    prop_features::prop_page_breaks_atomic_and_zip_limits()?;
    prop_regressions::run_regression_properties(&mut rng)?;
    prop_hardening::run_hardening_properties(&mut rng)?;
    Ok(())
}
