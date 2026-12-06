//! Live verification for multi-sheet workbooks, wrapped editable header typography,
//! resizable logos, and per-column / per-row spacing overrides across all I/O formats.

use flow_core::{
    GridSlot, LayoutSpacing, StepKind, TextStylePatch, Workbook, apply_text_style_to_code,
    apply_text_style_to_title, layout_flow, load_workbook_bytes, new_flow, place_step, sample_flow,
    set_column_gap, set_logo_scale_pct, set_row_gap, template_for, update_step_text, write_svg,
    write_workbook_drawio, write_workbook_json, write_workbook_pdf, write_workbook_vsdx,
};

use crate::check;

pub(crate) fn verify_workbook_header_and_spacing() -> Result<(), String> {
    verify_header_wrap_and_logo_scale()?;
    verify_per_column_and_row_spacing()?;
    verify_multi_sheet_workbook_roundtrip()?;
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

    let tpl = template_for(&flow.template);
    let layout = layout_flow(&flow);
    check(
        layout.frame.title.height > tpl.frame.title_height + 1.0,
        format!(
            "wrapped long title/code did not grow header height: got {}, base {}",
            layout.frame.title.height, tpl.frame.title_height
        ),
    )?;
    check(
        layout.frame.logo.width > tpl.frame.lane_header_width + 1.0,
        format!(
            "enlarged 140% logo did not widen logo box: got {}, base {}",
            layout.frame.logo.width, tpl.frame.lane_header_width
        ),
    )?;

    let svg = write_svg(&flow);
    check(
        svg.contains("Georgia") && svg.contains("Segoe UI"),
        "SVG output missing custom header title/code font families",
    )?;

    let wb = Workbook::from_single_flow(flow, Some("HeaderTest".to_owned()));
    for (ext, bytes) in [
        (
            "json",
            write_workbook_json(&wb)
                .map_err(|e| format!("write_workbook_json failed: {e}"))?
                .into_bytes(),
        ),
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
    f_spaced.check_invariants()?;
    let l_spaced = layout_flow(&f_spaced);

    let default_spacing = LayoutSpacing::default();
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

    let wb = Workbook::from_single_flow(f_spaced, Some("Spacing".to_owned()));
    for (ext, bytes) in [
        (
            "json",
            write_workbook_json(&wb)
                .map_err(|e| format!("write_workbook_json failed: {e}"))?
                .into_bytes(),
        ),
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
        (
            "json",
            write_workbook_json(&wb)
                .map_err(|e| format!("write_workbook_json failed: {e}"))?
                .into_bytes(),
        ),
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
