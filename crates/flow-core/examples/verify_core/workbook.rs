//! Live verification for multi-sheet workbooks, wrapped editable header typography,
//! resizable logos, and per-column / per-row spacing overrides across all I/O formats.

use std::collections::{HashMap, HashSet};

use flow_core::{
    End, GridSlot, LayoutSpacing, MAX_MARGIN_SPACING, MIN_MARGIN_SPACING, OffPageDirection,
    SOP_TEMPLATE, StepKind, TextStylePatch, Workbook, add_lane, add_line, apply_text_style_to_code,
    apply_text_style_to_title, compact_grid, compute_opc_layouts, delete_column, insert_column,
    layout_flow, load_workbook_bytes, move_step_to_new_column, move_step_to_new_track, new_flow,
    opc_gutters, place_step, place_step_in_new_track, remove_items, remove_lane, sample_flow,
    set_column_gap, set_layout_spacing, set_left_margin, set_logo_scale_pct, set_page_breaks,
    set_right_margin, set_row_gap, split_flow_pages, update_step_text, write_svg,
    write_workbook_drawio, write_workbook_pdf, write_workbook_vsdx,
};

use crate::{check, is_orthogonal};

pub(crate) fn verify_workbook_header_and_spacing() -> Result<(), String> {
    verify_header_wrap_and_logo_scale()?;
    verify_per_column_and_row_spacing()?;
    verify_multi_sheet_workbook_roundtrip()?;
    prop_spacing_and_page_breaks_invariants()?;
    prop_pagination_opc_bijectivity_and_routing()?;
    prop_workbook_mutations()?;
    Ok(())
}

fn verify_header_wrap_and_logo_scale() -> Result<(), String> {
    let mut flow = sample_flow();
    flow.fields.insert(
        "title".to_owned(),
        "End-to-End Enterprise Procurement, Compliance Verification, and Multi-Tier Board Approval Workflow".to_owned(),
    );
    flow.fields.insert(
        "code".to_owned(),
        "SOP-CORP-PROC-2026-REV14-GLOBAL".to_owned(),
    );
    let flow = apply_text_style_to_title(&flow, &TextStylePatch::Font(Some("Georgia".to_owned())));
    let flow = apply_text_style_to_title(&flow, &TextStylePatch::Size(Some(24)));
    let flow = apply_text_style_to_title(&flow, &TextStylePatch::Bold(Some(false)));
    let flow = apply_text_style_to_code(&flow, &TextStylePatch::Font(Some("Segoe UI".to_owned())));
    let flow = apply_text_style_to_code(&flow, &TextStylePatch::Size(Some(14)));
    let flow = apply_text_style_to_code(&flow, &TextStylePatch::Bold(Some(true)));
    let flow = set_logo_scale_pct(&flow, Some(140));
    flow.check_invariants()?;

    let tpl = &SOP_TEMPLATE;
    let layout = layout_flow(&flow);
    check(
        layout.frame.title.height > tpl.frame.title_height + 1.0,
        format!(
            "wrapped long title/code did not grow header height: got {}, base {}",
            layout.frame.title.height, tpl.frame.title_height
        ),
    )?;
    check(
        (layout.frame.logo.width - tpl.frame.lane_header_width).abs() < 0.01,
        format!(
            "enlarged 140% logo broke vertical alignment with lane header: logo {}, lane header {}",
            layout.frame.logo.width, tpl.frame.lane_header_width
        ),
    )?;
    let base_mark = flow_core::logo_fit_rect_scaled(
        flow_core::Rect::new(0.0, 0.0, tpl.frame.logo_width, tpl.frame.title_height),
        100.0,
        100.0,
        1.0,
    );
    let big_mark = flow_core::logo_fit_rect_scaled(layout.frame.logo, 100.0, 100.0, 1.4);
    check(
        big_mark.width > base_mark.width + 4.0
            && big_mark.x >= layout.frame.logo.x
            && big_mark.right() <= layout.frame.logo.right()
            && big_mark.y >= layout.frame.logo.y
            && big_mark.bottom() <= layout.frame.logo.bottom(),
        format!(
            "140% logo mark {big_mark:?} must grow cleanly inside {:?}",
            layout.frame.logo
        ),
    )?;

    let svg = write_svg(&flow);
    check(
        svg.contains("Georgia") && svg.contains("Segoe UI"),
        "SVG output missing custom header title/code font families",
    )?;

    let wb = Workbook::from_single_flow(flow, Some("HeaderTest".to_owned()));
    for (ext, bytes) in [
        ("drawio", write_workbook_drawio(&wb).into_bytes()),
        (
            "vsdx",
            write_workbook_vsdx(&wb).map_err(|e| format!("write_workbook_vsdx failed: {e}"))?,
        ),
    ] {
        let parsed = load_workbook_bytes(&bytes)
            .map_err(|e| format!("load_workbook_bytes({ext}) failed: {e}"))?;
        let round = &parsed.sheets[0].flow;
        check(
            round.logo_scale_pct == Some(140),
            format!(
                "{ext}: logo_scale_pct lost on round-trip: {:?}",
                round.logo_scale_pct
            ),
        )?;
        check(
            round.title_style.font.as_deref() == Some("Georgia")
                && round.title_style.size == Some(24)
                && round.title_style.bold == Some(false),
            format!(
                "{ext}: title_style lost on round-trip: {:?}",
                round.title_style
            ),
        )?;
        check(
            round.code_style.font.as_deref() == Some("Segoe UI")
                && round.code_style.size == Some(14)
                && round.code_style.bold == Some(true),
            format!(
                "{ext}: code_style lost on round-trip: {:?}",
                round.code_style
            ),
        )?;
    }

    Ok(())
}

fn verify_per_column_and_row_spacing() -> Result<(), String> {
    let base = new_flow("sop");
    let lane_id = base.lanes[0].id.clone();
    let (f1, s1_opt) = place_step(&base, StepKind::Process, GridSlot::new(&lane_id, 0, 0));
    let s1 = s1_opt.ok_or_else(|| "s1 place failed".to_owned())?;
    let (f2, s2_opt) = place_step(&f1, StepKind::Process, GridSlot::new(&lane_id, 0, 1));
    let s2 = s2_opt.ok_or_else(|| "s2 place failed".to_owned())?;
    let (f3, s3_opt) = place_step(&f2, StepKind::Process, GridSlot::new(&lane_id, 1, 0));
    let s3 = s3_opt.ok_or_else(|| "s3 place failed".to_owned())?;

    let l_default = layout_flow(&f3);
    let f_spaced = set_column_gap(&f3, 0, Some(140));
    let f_spaced = set_row_gap(&f_spaced, &lane_id, 0, Some(108));
    let f_spaced = set_left_margin(&f_spaced, Some(92));
    let f_spaced = set_right_margin(&f_spaced, Some(124));
    f_spaced.check_invariants()?;
    let l_spaced = layout_flow(&f_spaced);

    let default_spacing = LayoutSpacing::default();
    let dl_expected = f64::from(92_i32 - i32::from(default_spacing.effective_left_margin_px()));
    let dl_actual = l_spaced.columns[0].x - l_default.columns[0].x;
    check(
        (dl_actual - dl_expected).abs() < 1.0,
        format!("left_margin override shift mismatch: expected {dl_expected}, got {dl_actual}"),
    )?;

    let dx_expected = f64::from(140_i32 - i32::from(default_spacing.effective_col_gap_px(0)));
    let dx_actual = (l_spaced.step_rects[&s2].x - l_spaced.step_rects[&s1].x)
        - (l_default.step_rects[&s2].x - l_default.step_rects[&s1].x);
    check(
        (dx_actual - dx_expected).abs() < 1.0,
        format!("per-column gap override shift mismatch: expected {dx_expected}, got {dx_actual}"),
    )?;

    let dy_expected =
        f64::from(108_i32 - i32::from(default_spacing.effective_row_gap_px(&lane_id, 0)));
    let dy_actual = (l_spaced.step_rects[&s3].y - l_spaced.step_rects[&s1].y)
        - (l_default.step_rects[&s3].y - l_default.step_rects[&s1].y);
    check(
        (dy_actual - dy_expected).abs() < 1.0,
        format!("per-row gap override shift mismatch: expected {dy_expected}, got {dy_actual}"),
    )?;

    // Single-column left/right margin geometry, clamping, normalization, and column-edit preservation.
    let single_base = f1.clone();
    let single_l0 = layout_flow(&single_base);
    let single_m = set_left_margin(&single_base, Some(4)); // clamps to MIN_MARGIN_SPACING
    let single_m = set_right_margin(&single_m, Some(999)); // clamps to MAX_MARGIN_SPACING
    single_m.check_invariants()?;
    check(
        single_m.spacing.left_margin == Some(MIN_MARGIN_SPACING)
            && single_m.spacing.right_margin == Some(MAX_MARGIN_SPACING),
        format!(
            "outer margin clamping failed: {:?}",
            (single_m.spacing.left_margin, single_m.spacing.right_margin)
        ),
    )?;
    let single_lm = layout_flow(&single_m);
    let single_dr_expected = f64::from(
        i32::from(MAX_MARGIN_SPACING) - i32::from(default_spacing.effective_right_margin_px()),
    );
    let single_dr_actual = single_lm.frame.width - single_l0.frame.width;
    check(
        (single_dr_actual - single_dr_expected).abs() < 1.0,
        format!(
            "1-col right_margin width delta mismatch: expected {single_dr_expected}, got {single_dr_actual}"
        ),
    )?;
    let single_ins = insert_column(&single_m, 0);
    let single_del = delete_column(&single_ins, 0);
    let single_cmp = compact_grid(&single_del);
    check(
        single_cmp.spacing.left_margin == Some(MIN_MARGIN_SPACING)
            && single_cmp.spacing.right_margin == Some(MAX_MARGIN_SPACING),
        "outer margins lost across insert_column/delete_column/compact_grid",
    )?;
    let single_reset = set_right_margin(
        &set_left_margin(&single_m, Some(default_spacing.effective_left_margin_px())),
        Some(default_spacing.effective_right_margin_px()),
    );
    check(
        single_reset.spacing.is_default(),
        format!(
            "default outer margins did not normalize back to None: {:?}",
            single_reset.spacing
        ),
    )?;

    let wb = Workbook::from_single_flow(f_spaced, Some("Spacing".to_owned()));
    for (ext, bytes) in [
        ("drawio", write_workbook_drawio(&wb).into_bytes()),
        (
            "vsdx",
            write_workbook_vsdx(&wb).map_err(|e| format!("write_workbook_vsdx failed: {e}"))?,
        ),
    ] {
        let parsed = load_workbook_bytes(&bytes)
            .map_err(|e| format!("load_workbook_bytes({ext}) failed: {e}"))?;
        let round = &parsed.sheets[0].flow;
        check(
            round.spacing.left_margin == Some(92) && round.spacing.right_margin == Some(124),
            format!(
                "{ext}: outer margins lost on round-trip: {:?}",
                (round.spacing.left_margin, round.spacing.right_margin)
            ),
        )?;
        check(
            round.spacing.col_gaps.get(&0) == Some(&140),
            format!(
                "{ext}: col_gaps lost on round-trip: {:?}",
                round.spacing.col_gaps
            ),
        )?;
        check(
            round.spacing.row_gaps.get(&lane_id).and_then(|m| m.get(&0)) == Some(&108),
            format!(
                "{ext}: row_gaps lost on round-trip: {:?}",
                round.spacing.row_gaps
            ),
        )?;
    }

    Ok(())
}

fn verify_multi_sheet_workbook_roundtrip() -> Result<(), String> {
    let wb = Workbook::from_single_flow(sample_flow(), Some("Overview".to_owned()));
    let mut wb = wb.with_added_sheet(Some("Escalation".to_owned()));
    let lane_id = wb.sheets[1].flow.lanes[0].id.clone();
    let (sheet2, s_opt) = place_step(
        &wb.sheets[1].flow,
        StepKind::Decision,
        GridSlot::new(&lane_id, 0, 0),
    );
    let sid = s_opt.ok_or_else(|| "sheet2 step place failed".to_owned())?;
    let mut sheet2 = update_step_text(&sheet2, &sid, "Escalate?".to_owned());
    sheet2
        .fields
        .insert("title".to_owned(), "Escalation Procedure".to_owned());
    wb.sheets[1].flow = sheet2;

    let wb = wb.with_duplicated_sheet(1);
    let wb = wb.with_renamed_sheet(2, "Archive".to_owned());
    let wb = wb.with_moved_sheet(2, 1);
    wb.check_invariants()?;
    check(
        wb.sheets.len() == 3
            && wb.sheets[0].name == "Overview"
            && wb.sheets[1].name == "Archive"
            && wb.sheets[2].name == "Escalation",
        format!(
            "unexpected sheet order after edits: {:?}",
            wb.sheets.iter().map(|s| &s.name).collect::<Vec<_>>()
        ),
    )?;

    let pdf_bytes =
        write_workbook_pdf(&wb).map_err(|e| format!("write_workbook_pdf failed: {e}"))?;
    check(
        pdf_bytes.starts_with(b"%PDF-1.4") && pdf_bytes.len() > 2000,
        "multi-sheet PDF output invalid",
    )?;

    for (ext, bytes) in [
        ("drawio", write_workbook_drawio(&wb).into_bytes()),
        (
            "vsdx",
            write_workbook_vsdx(&wb).map_err(|e| format!("write_workbook_vsdx failed: {e}"))?,
        ),
    ] {
        let parsed = load_workbook_bytes(&bytes)
            .map_err(|e| format!("load_workbook_bytes({ext}) failed: {e}"))?;
        parsed.check_invariants()?;
        check(
            parsed.sheets.len() == 3,
            format!("{ext}: expected 3 sheets, got {}", parsed.sheets.len()),
        )?;
        check(
            parsed.sheets[0].name == "Overview"
                && parsed.sheets[1].name == "Archive"
                && parsed.sheets[2].name == "Escalation",
            format!(
                "{ext}: sheet names mismatch: {:?}",
                parsed.sheets.iter().map(|s| &s.name).collect::<Vec<_>>()
            ),
        )?;
        check(
            parsed.sheets[2]
                .flow
                .steps
                .iter()
                .any(|s| s.text == "Escalate?"),
            format!("{ext}: sheet 3 lost its 'Escalate?' step"),
        )?;
    }

    let wb_deleted = wb.with_deleted_sheet(1);
    wb_deleted.check_invariants()?;
    check(
        wb_deleted.sheets.len() == 2,
        "with_deleted_sheet did not remove target sheet",
    )?;
    let wb_one = wb_deleted.with_deleted_sheet(0);
    let wb_still_one = wb_one.with_deleted_sheet(0);
    check(
        wb_still_one.sheets.len() == 1,
        "deleting the last remaining sheet should be a no-op",
    )?;

    Ok(())
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next() as usize) % bound
        }
    }
}

fn has_collinear_uturn(points: &[flow_core::Point]) -> bool {
    if points.len() < 3 {
        return false;
    }
    for win in points.windows(3) {
        let dx1 = win[1].x - win[0].x;
        let dy1 = win[1].y - win[0].y;
        let dx2 = win[2].x - win[1].x;
        let dy2 = win[2].y - win[1].y;
        let dot = dx1 * dx2 + dy1 * dy2;
        let cross = (dx1 * dy2 - dy1 * dx2).abs();
        if cross < 0.5 && dot < -0.5 {
            return true;
        }
    }
    false
}

/// Generative property check for `row_gaps`, `col_gaps`, and `page_breaks` across track/column
/// insertions, deletions, moves, compactions, lane removals, JSON boundary parsing, and page slicing.
fn prop_spacing_and_page_breaks_invariants() -> Result<(), String> {
    let mut rng = Lcg(0x5A17_9001);
    let mut flow = sample_flow();
    let l0 = flow.lanes[0].id.clone();

    // Explicit regression: inserting a new track at 0 shifts existing row_gaps[l0][0] -> track 1.
    flow = set_row_gap(&flow, &l0, 0, Some(92));
    flow.check_invariants()?;
    let (shifted, placed) = place_step_in_new_track(&flow, StepKind::Process, &l0, 0, 1);
    check(placed.is_some(), "place_step_in_new_track failed")?;
    shifted.check_invariants()?;
    check(
        shifted.spacing.row_gaps.get(&l0).and_then(|m| m.get(&1)) == Some(&92),
        format!(
            "row_gaps did not shift track 0 -> 1 on track insert: {:?}",
            shifted.spacing.row_gaps
        ),
    )?;

    // Explicit regression: JSON with stale lane/track keys in row_gaps is pruned on parse.
    let mut polluted = shifted.clone();
    polluted
        .spacing
        .row_gaps
        .entry("missing-lane".to_owned())
        .or_default()
        .insert(0, 80);
    polluted
        .spacing
        .row_gaps
        .entry(l0.clone())
        .or_default()
        .insert(99, 80);
    check(
        polluted.check_invariants().is_err(),
        "Flow::check_invariants must reject invalid row_gaps lane/track keys",
    )?;
    let sanitized = set_layout_spacing(&polluted, polluted.spacing.clone());
    sanitized.check_invariants()?;

    // Randomized edit fuzzing: 200 mutations combining spacing, page breaks, and grid/lane edits.
    let mut cur = shifted;
    for step_i in 0..200 {
        let op = rng.usize(10);
        cur = match op {
            0 => {
                let lane_id = cur.lanes[rng.usize(cur.lanes.len())].id.clone();
                let max_t = cur
                    .steps
                    .iter()
                    .filter(|s| s.lane == lane_id)
                    .map(|s| s.track)
                    .max()
                    .unwrap_or(0);
                let track = rng.usize(usize::from(max_t) + 2) as u16;
                let val = (rng.usize(4) != 0).then_some(40 + (rng.usize(12) as u16) * 8);
                set_row_gap(&cur, &lane_id, track, val)
            }
            1 => {
                let col = rng.usize(10) as u16;
                let val = (rng.usize(4) != 0).then_some(48 + (rng.usize(12) as u16) * 8);
                set_column_gap(&cur, col, val)
            }
            2 => {
                let b1 = 1 + (rng.usize(4) as u16);
                let b2 = b1 + 1 + (rng.usize(4) as u16);
                set_page_breaks(&cur, vec![b1, b2])
            }
            3 => {
                let lane_id = cur.lanes[rng.usize(cur.lanes.len())].id.clone();
                let col = rng.usize(8) as u16;
                let insert_t = rng.usize(3) as u16;
                place_step_in_new_track(&cur, StepKind::Process, &lane_id, insert_t, col).0
            }
            4 if !cur.steps.is_empty() => {
                let sid = cur.steps[rng.usize(cur.steps.len())].id.clone();
                let lane_id = cur.lanes[rng.usize(cur.lanes.len())].id.clone();
                move_step_to_new_track(
                    &cur,
                    &sid,
                    &lane_id,
                    rng.usize(3) as u16,
                    rng.usize(8) as u16,
                )
            }
            5 if !cur.steps.is_empty() => {
                let sid = cur.steps[rng.usize(cur.steps.len())].id.clone();
                let lane_id = cur.lanes[rng.usize(cur.lanes.len())].id.clone();
                move_step_to_new_column(&cur, &sid, &lane_id, 0, rng.usize(8) as u16)
            }
            6 => insert_column(&cur, rng.usize(8) as u16),
            7 => delete_column(&cur, rng.usize(8) as u16),
            8 => compact_grid(&cur),
            _ => {
                if cur.lanes.len() > 2 && rng.usize(3) == 0 {
                    let lid = cur.lanes[rng.usize(cur.lanes.len())].id.clone();
                    remove_lane(&cur, &lid)
                } else if cur.steps.len() > 3 {
                    let sid = cur.steps[rng.usize(cur.steps.len())].id.clone();
                    let mut gone = HashSet::new();
                    gone.insert(sid);
                    remove_items(&cur, &gone)
                } else {
                    add_lane(&cur, "Extra Lane")
                }
            }
        };
        cur.check_invariants()
            .map_err(|e| format!("spacing/page_breaks fuzz step {step_i} op {op}: {e}"))?;
        if step_i % 20 == 0 {
            for page in split_flow_pages(&cur, 3) {
                page.flow.check_invariants().map_err(|e| {
                    format!(
                        "split_flow_pages fuzz step {step_i} p{}: {e}",
                        page.page_number
                    )
                })?;
            }
        }
    }
    Ok(())
}

/// Generative property check for multi-page Off-Page Connector 1:1 pairing, step partitioning,
/// and router no-U-turn / orthogonal geometry invariants.
fn prop_pagination_opc_bijectivity_and_routing() -> Result<(), String> {
    let mut rng = Lcg(0x0FC0_B1EC);
    for trial in 0..25 {
        let mut flow = add_lane(&new_flow("sop"), "Lane C");
        let lane_ids: Vec<String> = flow.lanes.iter().map(|l| l.id.clone()).collect();
        let mut step_ids = Vec::new();
        for col in 0u16..9 {
            let lid = &lane_ids[rng.usize(lane_ids.len())];
            let kind = match rng.usize(4) {
                0 => StepKind::Decision,
                1 => StepKind::Subprocess,
                _ => StepKind::Process,
            };
            let (next, sid_opt) = place_step(&flow, kind, GridSlot::new(lid, 0, col));
            flow = next;
            if let Some(sid) = sid_opt {
                step_ids.push(sid);
            }
        }
        // Add both forward and backward cross-page connectors.
        for _ in 0..14 {
            let a = &step_ids[rng.usize(step_ids.len())];
            let b = &step_ids[rng.usize(step_ids.len())];
            let (next, _) = add_line(&flow, End::auto(a), End::auto(b));
            flow = next;
        }
        flow = set_page_breaks(&flow, vec![3, 6]);
        flow.check_invariants()?;

        // Check full-flow routing has no 180-degree collinear U-turns.
        let full_layout = layout_flow(&flow);
        for (i, path) in full_layout.line_paths.iter().enumerate() {
            check(
                is_orthogonal(path),
                format!("trial {trial} line {i} path not orthogonal"),
            )?;
            check(
                !has_collinear_uturn(path),
                format!("trial {trial} line {i} path contains 180-degree U-turn: {path:?}"),
            )?;
        }

        // Check pagination partition and exact 1:1 Outgoing <-> Incoming OPC bijection.
        let pages = split_flow_pages(&flow, 3);
        let mut seen_steps: HashSet<String> = HashSet::new();
        let mut outgoing: HashMap<(String, usize, usize), usize> = HashMap::new();
        let mut incoming: HashMap<(String, usize, usize), usize> = HashMap::new();

        for page in &pages {
            page.flow.check_invariants()?;
            for s in &page.flow.steps {
                check(
                    seen_steps.insert(s.id.clone()),
                    format!("trial {trial}: step {} duplicated across pages", s.id),
                )?;
            }
            for opc in &page.off_page_connectors {
                match opc.direction {
                    OffPageDirection::Outgoing => {
                        *outgoing
                            .entry((opc.tag.clone(), page.page_number, opc.remote_page))
                            .or_insert(0) += 1;
                    }
                    OffPageDirection::Incoming => {
                        *incoming
                            .entry((opc.tag.clone(), opc.remote_page, page.page_number))
                            .or_insert(0) += 1;
                    }
                }
            }
            let page_layout = layout_flow(&page.flow);
            let (left_gutter, right_gutter) = opc_gutters(&page.off_page_connectors);
            let geoms = compute_opc_layouts(
                &page.flow,
                &page_layout,
                &page.off_page_connectors,
                page_layout.frame.width + left_gutter + right_gutter,
                left_gutter,
            );
            check(
                geoms.len() == page.off_page_connectors.len(),
                format!("trial {trial}: OPC render geom count mismatch"),
            )?;
            for g in &geoms {
                check(
                    is_orthogonal(&g.connector_path),
                    format!("trial {trial}: OPC connector path not orthogonal"),
                )?;
            }
        }
        check(
            seen_steps.len() == flow.steps.len(),
            format!(
                "trial {trial}: paginated steps {} != original {}",
                seen_steps.len(),
                flow.steps.len()
            ),
        )?;
        // Markers share one tag per destination: every tag has exactly one Incoming marker and
        // at least one Outgoing marker between the same two pages.
        let out_keys: HashSet<&(String, usize, usize)> = outgoing.keys().collect();
        let in_keys: HashSet<&(String, usize, usize)> = incoming.keys().collect();
        check(
            out_keys == in_keys && incoming.values().all(|&n| n == 1),
            format!(
                "trial {trial}: OPC Outgoing/Incoming mismatch: out={outgoing:?} in={incoming:?}"
            ),
        )?;
    }
    Ok(())
}

/// Generative property check for multi-sheet `Workbook` mutations and active-sheet identity.
fn prop_workbook_mutations() -> Result<(), String> {
    let mut rng = Lcg(0xB00C_51E7);
    let mut wb = Workbook::from_single_flow(sample_flow(), Some("Page-1".to_owned()));
    for step_i in 0..80 {
        match rng.usize(5) {
            0 if wb.sheets.len() < 6 => {
                wb = wb.with_added_sheet(None);
            }
            1 if wb.sheets.len() < 6 => {
                let idx = rng.usize(wb.sheets.len());
                wb = wb.with_duplicated_sheet(idx);
            }
            2 => {
                let idx = rng.usize(wb.sheets.len());
                let name = if rng.usize(4) == 0 {
                    "   ".to_owned()
                } else {
                    format!("Sheet-{step_i}")
                };
                wb = wb.with_renamed_sheet(idx, name);
            }
            3 => {
                let from = rng.usize(wb.sheets.len());
                let to = rng.usize(wb.sheets.len());
                let active_id = wb.sheets[wb.active_sheet].id.clone();
                wb = wb.with_moved_sheet(from, to);
                check(
                    wb.sheets[wb.active_sheet].id == active_id,
                    format!("workbook fuzz step {step_i}: move_sheet changed active sheet ID"),
                )?;
            }
            _ => {
                let idx = rng.usize(wb.sheets.len());
                wb = wb.with_deleted_sheet(idx);
            }
        }
        wb.check_invariants()
            .map_err(|e| format!("workbook fuzz step {step_i}: {e}"))?;
    }
    Ok(())
}
