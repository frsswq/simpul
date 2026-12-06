//! Soak verification: repeated edit/undo/redo/layout/export cycles staying invariant-clean
//! while confirming custom logo `Arc<str>` bytes stay pointer-shared across 200 undo snapshots.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, DocumentStyle, FlowLogo, GridSlot, History, Sheet, Side, StepKind,
    Workbook, add_lane, add_line, chain_step, compact_grid, document_box_rect, import_logo_bytes,
    layout_flow, line_hops, load_flow_bytes, load_workbook_bytes, move_step_to_slot, renumber,
    reorder_lane, sample_flow, set_document, set_document_style, set_logo, set_page_breaks,
    split_flow_pages, step_visual_bottom_rect, step_visual_right_rect, update_step_text,
    worst_case_workbook, write_drawio, write_pdf, write_png, write_svg, write_vsdx,
    write_workbook_drawio, write_workbook_pdf, write_workbook_vsdx,
};
use zip::ZipArchive;

use crate::properties::Rng;
use crate::{check, is_orthogonal};

const SOAK_STEPS: usize = 220;
const EXPORT_INTERVAL: usize = 25;

pub(crate) fn verify_edit_undo_layout_export_soak(out_dir: Option<&Path>) -> Result<(), String> {
    let svg_logo = br##"<svg xmlns="http://www.w3.org/2000/svg" width="180" height="72" viewBox="0 0 180 72"><rect width="180" height="72" rx="8" fill="#1D3863"/></svg>"##;
    let logo =
        import_logo_bytes(svg_logo).map_err(|e| format!("soak import_logo_bytes failed: {e}"))?;
    let FlowLogo::Png {
        data_base64: ref original_logo_arc,
        ..
    } = logo;
    let original_logo_arc = Arc::clone(original_logo_arc);

    let initial = set_logo(&sample_flow(), Some(logo));
    initial.check_invariants()?;

    let mut history = History::with_capacity(initial, 200);
    let mut rng = Rng::new(0x50A4_2026_1206_0001);

    for iter in 0..SOAK_STEPS {
        let cur = history.current().clone();
        let next = match iter % 10 {
            0 => {
                // Chain a new step off an existing step.
                if let Some(src) = cur.steps.get(rng.usize(cur.steps.len().max(1))) {
                    let kind =
                        *rng.pick(&[StepKind::Process, StepKind::Decision, StepKind::Subprocess]);
                    chain_step(&cur, &src.id, Side::Right, kind, None).0
                } else {
                    cur
                }
            }
            1 => {
                if let Some(step) = cur.steps.get(rng.usize(cur.steps.len().max(1))) {
                    update_step_text(&cur, &step.id, format!("Step soak #{iter}"))
                } else {
                    cur
                }
            }
            2 => {
                if let Some(step) = cur.steps.get(rng.usize(cur.steps.len().max(1))) {
                    let doc = if iter % 20 == 2 {
                        Some(format!("Form-{iter}"))
                    } else {
                        None
                    };
                    set_document(&cur, &step.id, doc)
                } else {
                    cur
                }
            }
            3 => {
                if cur.lanes.len() < 5 {
                    add_lane(&cur, &format!("Soak Lane {iter}"))
                } else {
                    let target = rng.usize(cur.lanes.len());
                    let lid = cur.lanes[0].id.clone();
                    reorder_lane(&cur, &lid, target)
                }
            }
            4 => {
                if let Some(step) = cur.steps.get(rng.usize(cur.steps.len().max(1))) {
                    let lane_id = cur.lanes[rng.usize(cur.lanes.len())].id.clone();
                    let col = rng.usize(8) as u16;
                    let track = rng.usize(2) as u16;
                    move_step_to_slot(&cur, &step.id, GridSlot::new(&lane_id, track, col))
                } else {
                    cur
                }
            }
            5 => {
                if cur.steps.len() >= 2 {
                    let a = cur.steps[rng.usize(cur.steps.len())].id.clone();
                    let b = cur.steps[rng.usize(cur.steps.len())].id.clone();
                    add_line(&cur, flow_core::End::auto(&a), flow_core::End::auto(&b)).0
                } else {
                    cur
                }
            }
            6 => renumber(&cur),
            7 => compact_grid(&cur),
            8 => {
                // Undo then optionally redo to exercise history round-trip.
                let _ = history.undo();
                history.check_invariants()?;
                if iter % 16 == 8 {
                    let _ = history.redo();
                    history.check_invariants()?;
                }
                history.current().clone()
            }
            _ => {
                let lane_id = cur.lanes[rng.usize(cur.lanes.len())].id.clone();
                let col = (cur.steps.iter().map(|s| s.col).max().unwrap_or(0) + 1).min(12);
                flow_core::place_step(&cur, StepKind::Process, GridSlot::new(&lane_id, 0, col)).0
            }
        };

        if iter % 10 != 8 {
            history.push(next);
        }

        history
            .check_invariants()
            .map_err(|e| format!("soak iter {iter} history invariant: {e}"))?;
        let active = history.current();
        active
            .check_invariants()
            .map_err(|e| format!("soak iter {iter} flow invariant: {e}"))?;

        // Custom logo payload must stay Arc-shared (zero string copies across 200 undo snapshots).
        let Some(FlowLogo::Png { data_base64, .. }) = active.logo.as_ref() else {
            return Err(format!("soak iter {iter}: custom logo disappeared"));
        };
        check(
            Arc::ptr_eq(data_base64, &original_logo_arc),
            format!("soak iter {iter}: FlowLogo base64 Arc was copied instead of shared"),
        )?;

        // Layout + crossing hops must stay valid and finite on every cycle.
        let layout = layout_flow(active);
        let hops = line_hops(&layout.line_paths);
        check(
            layout.step_rects.len() == active.steps.len()
                && layout.line_paths.len() == active.lines.len()
                && hops.len() == active.lines.len(),
            format!("soak iter {iter}: layout/hop count mismatch"),
        )?;
        for rect in layout.step_rects.values() {
            check(
                rect.x.is_finite() && rect.y.is_finite() && rect.width > 0.0 && rect.height > 0.0,
                format!("soak iter {iter}: invalid step rect {rect:?}"),
            )?;
        }
        for path in &layout.line_paths {
            check(
                is_orthogonal(path) && path.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
                format!("soak iter {iter}: non-orthogonal or non-finite line path"),
            )?;
        }

        // Periodic lossless export round-trip across .drawio, .vsdx, and .svg.
        if iter % EXPORT_INTERVAL == 0 {
            let drawio = write_drawio(active);
            let from_drawio = load_flow_bytes(drawio.as_bytes())
                .map_err(|e| format!("soak iter {iter} load drawio: {e}"))?;
            check(
                from_drawio == *active,
                format!("soak iter {iter}: draw.io round-trip mismatch"),
            )?;

            let vsdx =
                write_vsdx(active).map_err(|e| format!("soak iter {iter} write vsdx: {e}"))?;
            let from_vsdx =
                load_flow_bytes(&vsdx).map_err(|e| format!("soak iter {iter} load vsdx: {e}"))?;
            check(
                from_vsdx == *active,
                format!("soak iter {iter}: VSDX round-trip mismatch"),
            )?;

            let svg = write_svg(active);
            check(
                svg.starts_with("<svg ") && svg.contains("data:image/png;base64,"),
                format!("soak iter {iter}: SVG output missing embedded logo"),
            )?;
        }
    }

    // Drain full undo stack and replay full redo stack, verifying Arc sharing throughout.
    let mut undo_steps = 0usize;
    while history.undo() {
        undo_steps += 1;
        history.check_invariants()?;
        history.current().check_invariants()?;
        if let Some(FlowLogo::Png { data_base64, .. }) = history.current().logo.as_ref() {
            check(
                Arc::ptr_eq(data_base64, &original_logo_arc),
                format!("soak undo #{undo_steps}: FlowLogo base64 Arc not shared"),
            )?;
        } else {
            return Err(format!("soak undo #{undo_steps}: custom logo missing"));
        }
    }
    check(
        undo_steps >= 50,
        format!("soak expected deep undo history (>= 50), got {undo_steps}"),
    )?;

    let mut redo_steps = 0usize;
    while history.redo() {
        redo_steps += 1;
        history.check_invariants()?;
        history.current().check_invariants()?;
    }
    check(
        redo_steps == undo_steps,
        format!("soak redo count ({redo_steps}) != undo count ({undo_steps})"),
    )?;

    verify_multiline_document_callouts()?;
    verify_drawio_importer_edge_cases()?;
    verify_split_pages_export_and_roundtrip(out_dir)?;
    verify_worst_case_workbook(out_dir)?;

    Ok(())
}

/// Verify the realistic 12-sheet `worst_case_workbook` fixture through invariants, layout,
/// crossing hops, split pagination, `.drawio`/`.vsdx` lossless round-trips, PDF, and PNG export.
fn verify_worst_case_workbook(out_dir: Option<&Path>) -> Result<(), String> {
    let wb = worst_case_workbook();
    wb.check_invariants()?;
    check(
        wb.sheets.len() == 12,
        format!(
            "worst_case_workbook expected 12 sheets, got {}",
            wb.sheets.len()
        ),
    )?;
    check(
        wb.sheets[0].flow.steps.is_empty() && wb.sheets[0].flow.lanes.len() == 1,
        "worst_case sheet 1 must be empty with 1 lane",
    )?;
    check(
        wb.sheets[1].flow.steps.len() == 1 && wb.sheets[1].name == "A",
        "worst_case sheet 2 must have 1 step and 1-char sheet name 'A'",
    )?;
    check(
        matches!(
            wb.sheets[1].flow.logo,
            Some(FlowLogo::Png { width, height, .. }) if width >= height * 4
        ),
        "worst_case sheet 2 must carry a panoramic custom PNG logo",
    )?;
    check(
        wb.sheets[4].name.len() == 50,
        format!(
            "worst_case sheet 5 name expected 50 chars, got {}",
            wb.sheets[4].name.len()
        ),
    )?;

    // Exercise layout, hops, pagination, SVG, PDF, and PNG on every sheet.
    let mut multipage_pages = 0usize;
    let mut multipage_opcs = 0usize;
    for (idx, sheet) in wb.sheets.iter().enumerate() {
        let layout = layout_flow(&sheet.flow);
        check(
            layout.frame.width.is_finite()
                && layout.frame.height.is_finite()
                && layout.frame.width > 0.0
                && layout.frame.height > 0.0,
            format!("worst_case sheet[{idx}] invalid frame bounds"),
        )?;
        let _hops = line_hops(&layout.line_paths);
        let pages = split_flow_pages(&sheet.flow, DEFAULT_MAX_COLS_PER_PAGE);
        check(
            !pages.is_empty(),
            format!("worst_case sheet[{idx}] split_flow_pages returned empty"),
        )?;
        if idx == 3 {
            multipage_pages = pages.len();
            multipage_opcs = pages.iter().map(|p| p.off_page_connectors.len()).sum();
        }
        // Rasterize SVG/PDF/PNG on the 4 core stress sheets (empty, single, typography, multipage)
        // plus one overflow tab sheet so guardrails stay fast while exercising every shape class.
        if idx <= 4 {
            let svg = write_svg(&sheet.flow);
            check(
                svg.starts_with("<svg") && svg.contains("</svg>"),
                format!("worst_case sheet[{idx}] write_svg produced invalid SVG"),
            )?;
            let pdf = write_pdf(&sheet.flow)
                .map_err(|e| format!("worst_case sheet[{idx}] write_pdf failed: {e}"))?;
            check(
                pdf.starts_with(b"%PDF"),
                format!("worst_case sheet[{idx}] write_pdf missing %PDF header"),
            )?;
            let png = write_png(&sheet.flow)
                .map_err(|e| format!("worst_case sheet[{idx}] write_png failed: {e}"))?;
            check(
                png.starts_with(b"\x89PNG\r\n\x1a\n"),
                format!("worst_case sheet[{idx}] write_png missing PNG signature"),
            )?;
        }
    }
    check(
        multipage_pages >= 5 && multipage_opcs >= 16,
        format!(
            "worst_case multipage sheet expected >=5 pages and >=16 OPCs, got {multipage_pages} pages / {multipage_opcs} OPCs"
        ),
    )?;

    let mut expected_reloaded = wb.clone();
    expected_reloaded.active_sheet = 0;

    // 1. Full workbook .drawio round-trip (must preserve XML escaping, non-ASCII, and filter split pages).
    let drawio_xml = write_workbook_drawio(&wb);
    check(
        drawio_xml.contains("Wiśniewska") && drawio_xml.contains("shape=offPageConnector"),
        "worst_case draw.io missing non-ASCII text or split-page offPageConnector",
    )?;
    let reloaded_drawio = load_workbook_bytes(drawio_xml.as_bytes())
        .map_err(|e| format!("worst_case load_workbook_bytes(drawio) failed: {e}"))?;
    reloaded_drawio.check_invariants()?;
    check_workbook_eq("worst_case .drawio", &reloaded_drawio, &expected_reloaded)?;

    // 2. Full workbook .vsdx round-trip (must preserve logos, special chars, multi-line docs, and filter split pages).
    let vsdx_bytes = write_workbook_vsdx(&wb)
        .map_err(|e| format!("worst_case write_workbook_vsdx failed: {e}"))?;
    let reloaded_vsdx = load_workbook_bytes(&vsdx_bytes)
        .map_err(|e| format!("worst_case load_workbook_bytes(vsdx) failed: {e}"))?;
    reloaded_vsdx.check_invariants()?;
    check_workbook_eq("worst_case .vsdx", &reloaded_vsdx, &expected_reloaded)?;

    // 3. Full multi-sheet workbook PDF export.
    let wb_pdf = write_workbook_pdf(&wb)
        .map_err(|e| format!("worst_case write_workbook_pdf failed: {e}"))?;
    check(
        wb_pdf.starts_with(b"%PDF"),
        "worst_case write_workbook_pdf missing %PDF header",
    )?;

    if let Some(dir) = out_dir {
        std::fs::write(dir.join("worst_case.vsdx"), &vsdx_bytes)
            .map_err(|e| format!("write worst_case.vsdx fixture failed: {e}"))?;
        std::fs::write(dir.join("worst_case.drawio"), drawio_xml.as_bytes())
            .map_err(|e| format!("write worst_case.drawio fixture failed: {e}"))?;
    }
    Ok(())
}

fn check_workbook_eq(label: &str, actual: &Workbook, expected: &Workbook) -> Result<(), String> {
    if actual == expected {
        return Ok(());
    }
    if actual.sheets.len() != expected.sheets.len() {
        return Err(format!(
            "{label} sheet count mismatch: actual={} expected={}",
            actual.sheets.len(),
            expected.sheets.len()
        ));
    }
    for (idx, (a, e)) in actual.sheets.iter().zip(expected.sheets.iter()).enumerate() {
        if a == e {
            continue;
        }
        let mut diffs = Vec::new();
        if a.id != e.id {
            diffs.push(format!("id: {:?} != {:?}", a.id, e.id));
        }
        if a.name != e.name {
            diffs.push(format!("name: {:?} != {:?}", a.name, e.name));
        }
        if a.flow.fields != e.flow.fields {
            diffs.push(format!(
                "fields: {:?} != {:?}",
                a.flow.fields, e.flow.fields
            ));
        }
        if a.flow.logo != e.flow.logo {
            diffs.push("logo differs".to_owned());
        }
        if a.flow.logo_scale_pct != e.flow.logo_scale_pct {
            diffs.push(format!(
                "logo_scale_pct: {:?} != {:?}",
                a.flow.logo_scale_pct, e.flow.logo_scale_pct
            ));
        }
        if a.flow.title_style != e.flow.title_style {
            diffs.push(format!(
                "title_style: {:?} != {:?}",
                a.flow.title_style, e.flow.title_style
            ));
        }
        if a.flow.code_style != e.flow.code_style {
            diffs.push(format!(
                "code_style: {:?} != {:?}",
                a.flow.code_style, e.flow.code_style
            ));
        }
        if a.flow.spacing != e.flow.spacing {
            diffs.push(format!(
                "spacing: {:?} != {:?}",
                a.flow.spacing, e.flow.spacing
            ));
        }
        if a.flow.lanes != e.flow.lanes {
            diffs.push(format!("lanes: {:?} != {:?}", a.flow.lanes, e.flow.lanes));
        }
        if a.flow.steps != e.flow.steps {
            diffs.push(format!(
                "steps differ (actual {} vs expected {})",
                a.flow.steps.len(),
                e.flow.steps.len()
            ));
            for (si, (as_, es_)) in a.flow.steps.iter().zip(e.flow.steps.iter()).enumerate() {
                if as_ != es_ {
                    diffs.push(format!("  step[{si}] {as_:?} != {es_:?}"));
                    break;
                }
            }
        }
        if a.flow.lines != e.flow.lines {
            diffs.push(format!(
                "lines differ (actual {} vs expected {})",
                a.flow.lines.len(),
                e.flow.lines.len()
            ));
            for (li, (al, el)) in a.flow.lines.iter().zip(e.flow.lines.iter()).enumerate() {
                if al != el {
                    diffs.push(format!("  line[{li}] {al:?} != {el:?}"));
                    break;
                }
            }
        }
        return Err(format!(
            "{label} sheet[{idx}] ({}) mismatch: {}",
            e.name,
            diffs.join("; ")
        ));
    }
    Err(format!("{label} active_sheet mismatch"))
}

/// Verify split-pages export to `.drawio` and `.vsdx` emits both the full sheet and split pages
/// (`- Page X of Y`) with native Off-Page Connector pentagons, `p. N` labels, and glued edges,
/// while re-opening restores the exact original editable sheets without duplicating split tabs.
fn verify_split_pages_export_and_roundtrip(out_dir: Option<&Path>) -> Result<(), String> {
    let mut split_flow = set_page_breaks(&sample_flow(), vec![3]);
    "sheet-1".clone_into(&mut split_flow.id);
    let mut single_flow = sample_flow();
    "sheet-2".clone_into(&mut single_flow.id);
    let wb = Workbook {
        sheets: vec![
            Sheet {
                id: "sheet-1".to_owned(),
                name: "Main Process".to_owned(),
                flow: split_flow.clone(),
            },
            Sheet {
                id: "sheet-2".to_owned(),
                name: "Overview".to_owned(),
                flow: single_flow,
            },
        ],
        active_sheet: 0,
    };
    wb.check_invariants()?;

    // 1. draw.io workbook export: 2 editable sheets + 2 generated split pages = 4 <diagram> tabs.
    let drawio_xml = write_workbook_drawio(&wb);
    let diagram_count = drawio_xml.matches("<diagram ").count();
    check(
        diagram_count == 4,
        format!("expected 4 <diagram> tabs (2 sheets + 2 split pages), got {diagram_count}"),
    )?;
    check(
        drawio_xml.contains("Main Process - Page 1 of 2")
            && drawio_xml.contains("Main Process - Page 2 of 2")
            && drawio_xml.contains(" - Page 1 of 2")
            && drawio_xml.contains(" - Page 2 of 2")
            && drawio_xml.contains("shape=offPageConnector")
            && drawio_xml.contains("simpulSplitPage=\"1\"")
            && drawio_xml.contains("p. 2")
            && drawio_xml.contains("p. 1"),
        "split-pages draw.io XML missing expected split page tabs, titles, or offPageConnector shapes",
    )?;
    let reloaded_drawio = load_workbook_bytes(drawio_xml.as_bytes())
        .map_err(|e| format!("split-pages load_workbook_bytes(drawio) failed: {e}"))?;
    check(
        reloaded_drawio.sheets.len() == 2 && reloaded_drawio == wb,
        format!(
            "split-pages draw.io round-trip duplicated or altered sheets: got {} sheets",
            reloaded_drawio.sheets.len()
        ),
    )?;

    // 2. Visio .vsdx workbook export: 2 editable sheets + 2 generated split pages = 4 Visio pages.
    let vsdx_bytes = write_workbook_vsdx(&wb)
        .map_err(|e| format!("split-pages write_workbook_vsdx failed: {e}"))?;
    let mut zip = ZipArchive::new(Cursor::new(&vsdx_bytes))
        .map_err(|e| format!("split-pages open vsdx zip: {e}"))?;
    for page_idx in 1..=4 {
        let part_name = format!("visio/pages/page{page_idx}.xml");
        let mut entry = zip
            .by_name(&part_name)
            .map_err(|e| format!("split-pages vsdx missing {part_name}: {e}"))?;
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut entry, &mut xml)
            .map_err(|e| format!("split-pages read {part_name}: {e}"))?;
        if page_idx == 2 || page_idx == 3 {
            check(
                xml.contains("SimpulSplitPage")
                    && xml.contains("Off-page reference")
                    && xml.contains("off-page-connector")
                    && xml.contains("off-page-ref"),
                format!("split-pages vsdx {part_name} missing split tag or Off-page reference"),
            )?;
        }
    }
    let reloaded_vsdx = load_workbook_bytes(&vsdx_bytes)
        .map_err(|e| format!("split-pages load_workbook_bytes(vsdx) failed: {e}"))?;
    check(
        reloaded_vsdx.sheets.len() == 2 && reloaded_vsdx == wb,
        format!(
            "split-pages vsdx round-trip duplicated or altered sheets: got {} sheets",
            reloaded_vsdx.sheets.len()
        ),
    )?;

    // 3. Emit standalone split-page VSDX fixture for live Microsoft Visio COM verification.
    if let Some(dir) = out_dir {
        let single_split_vsdx = write_vsdx(&split_flow)
            .map_err(|e| format!("split-pages single write_vsdx failed: {e}"))?;
        std::fs::write(dir.join("split_pages.vsdx"), single_split_vsdx)
            .map_err(|e| format!("write split_pages.vsdx fixture failed: {e}"))?;
    }
    Ok(())
}

/// Verify external `.drawio` files containing `shape=offPageConnector` badges + `p. N` labels
/// and accidentally nested swimlanes import cleanly without phantom steps or dropped lanes.
fn verify_drawio_importer_edge_cases() -> Result<(), String> {
    // 1. External draw.io with offPageConnector badges + `p. 2` captions + wired edge.
    let opc_xml = r#"<mxfile host="app.diagrams.net"><diagram id="d1" name="Page 1 of 2"><mxGraphModel><root>
        <mxCell id="0"/>
        <mxCell id="1" parent="0"/>
        <mxCell id="lane1" value="Operations" style="swimlane;horizontal=0;" vertex="1" parent="1"><mxGeometry x="0" y="80" width="900" height="160" as="geometry"/></mxCell>
        <mxCell id="s1" value="Prepare Order" style="rounded=0;whiteSpace=wrap;html=1;" vertex="1" parent="lane1"><mxGeometry x="120" y="40" width="120" height="80" as="geometry"/></mxCell>
        <mxCell id="opcA" value="A" style="shape=offPageConnector;rounded=0;size=0.5;whiteSpace=wrap;html=1;direction=north;" vertex="1" parent="lane1"><mxGeometry x="760" y="65" width="34" height="26" as="geometry"/></mxCell>
        <mxCell id="opcRef" value="p. 2" style="rounded=0;whiteSpace=wrap;" vertex="1" parent="lane1"><mxGeometry x="755" y="94" width="44" height="16" as="geometry"/></mxCell>
        <mxCell id="e1" value="" style="edgeStyle=orthogonalEdgeStyle;" edge="1" parent="1" source="s1" target="opcA"><mxGeometry relative="1" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"#;
    let opc_flow = load_flow_bytes(opc_xml.as_bytes())
        .map_err(|e| format!("import offPageConnector drawio failed: {e}"))?;
    opc_flow.check_invariants()?;
    check(
        opc_flow.steps.len() == 1 && opc_flow.steps[0].text == "Prepare Order",
        format!(
            "offPageConnector or p. 2 leaked into imported steps: {:?}",
            opc_flow.steps.iter().map(|s| &s.text).collect::<Vec<_>>()
        ),
    )?;

    // 2. Accidentally nested swimlane (single child lane OR multiple children whose combined
    // height exceeds parent height) must NOT drop the outer lane as a pool.
    let nested_xml = r#"<mxfile host="app.diagrams.net"><diagram id="d2" name="Nested"><mxGraphModel><root>
        <mxCell id="0"/>
        <mxCell id="1" parent="0"/>
        <mxCell id="l1" value="Requester" style="swimlane;horizontal=0;" vertex="1" parent="1"><mxGeometry x="0" y="80" width="900" height="160" as="geometry"/></mxCell>
        <mxCell id="l2" value="Reviewer" style="swimlane;horizontal=0;" vertex="1" parent="l1"><mxGeometry x="0" y="160" width="900" height="154" as="geometry"/></mxCell>
        <mxCell id="l3" value="Approver" style="swimlane;horizontal=0;" vertex="1" parent="l1"><mxGeometry x="0" y="314" width="900" height="154" as="geometry"/></mxCell>
        <mxCell id="a" value="Draft" style="rounded=0;" vertex="1" parent="l1"><mxGeometry x="120" y="40" width="120" height="80" as="geometry"/></mxCell>
        <mxCell id="b" value="Review" style="rounded=0;" vertex="1" parent="l2"><mxGeometry x="300" y="40" width="120" height="80" as="geometry"/></mxCell>
        <mxCell id="c" value="Approve" style="rounded=0;" vertex="1" parent="l3"><mxGeometry x="480" y="40" width="120" height="80" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"#;
    let nested_flow = load_flow_bytes(nested_xml.as_bytes())
        .map_err(|e| format!("import nested swimlane drawio failed: {e}"))?;
    nested_flow.check_invariants()?;
    let lane_names: Vec<&str> = nested_flow.lanes.iter().map(|l| l.name.as_str()).collect();
    check(
        lane_names == vec!["Requester", "Reviewer", "Approver"] && nested_flow.steps.len() == 3,
        format!("accidental nested swimlane dropped a lane: lanes={lane_names:?}"),
    )?;

    // 3. Genuine enclosing pool (spans combined height of >= 2 child lanes) IS dropped as a pool.
    let pool_xml = r#"<mxfile host="app.diagrams.net"><diagram id="d3" name="Pool"><mxGraphModel><root>
        <mxCell id="0"/>
        <mxCell id="1" parent="0"/>
        <mxCell id="pool" value="Procurement SOP" style="swimlane;horizontal=0;" vertex="1" parent="1"><mxGeometry x="0" y="40" width="900" height="360" as="geometry"/></mxCell>
        <mxCell id="p1" value="Buyer" style="swimlane;horizontal=0;" vertex="1" parent="pool"><mxGeometry x="0" y="40" width="900" height="160" as="geometry"/></mxCell>
        <mxCell id="p2" value="Finance" style="swimlane;horizontal=0;" vertex="1" parent="pool"><mxGeometry x="0" y="200" width="900" height="160" as="geometry"/></mxCell>
        <mxCell id="x" value="Submit" style="rounded=0;" vertex="1" parent="p1"><mxGeometry x="120" y="40" width="120" height="80" as="geometry"/></mxCell>
    </root></mxGraphModel></diagram></mxfile>"#;
    let pool_flow = load_flow_bytes(pool_xml.as_bytes())
        .map_err(|e| format!("import pool drawio failed: {e}"))?;
    pool_flow.check_invariants()?;
    let pool_lane_names: Vec<&str> = pool_flow.lanes.iter().map(|l| l.name.as_str()).collect();
    check(
        pool_lane_names == vec!["Buyer", "Finance"]
            && pool_flow.fields.get("title").map(String::as_str) == Some("Procurement SOP"),
        format!(
            "real pool was not unwrapped properly: lanes={pool_lane_names:?} title={:?}",
            pool_flow.fields.get("title")
        ),
    )?;
    Ok(())
}

/// Verify multi-line / bulleted document callouts auto-size beyond the 88x50 baseline,
/// preserve lane/column clearances without overlapping neighboring steps, and round-trip
/// losslessly across `.drawio`, `.vsdx`, `.svg`, and `.pdf`.
fn verify_multiline_document_callouts() -> Result<(), String> {
    let base = sample_flow();
    let step_id = base
        .steps
        .iter()
        .find(|s| s.kind.allows_document())
        .map(|s| s.id.clone())
        .ok_or_else(|| "sample_flow missing process step for multi-line doc check".to_owned())?;

    let bullet_text = "• Purchase Requisition Form\n• Vendor Quotation Summary\n• Budget Approval Memo\n• Signed PO Copy";
    let with_doc = set_document(&base, &step_id, Some(bullet_text.to_owned()));
    let with_doc = set_document_style(&with_doc, &step_id, DocumentStyle::Multiple);
    with_doc.check_invariants()?;

    let layout = layout_flow(&with_doc);
    let step = with_doc
        .steps
        .iter()
        .find(|s| s.id == step_id)
        .ok_or_else(|| "missing target step".to_owned())?;
    let step_rect = layout
        .step_rect(&step_id)
        .ok_or_else(|| "missing step rect".to_owned())?;

    let baseline_box = document_box_rect(step_rect, Some("Document"));
    let multi_box = document_box_rect(step_rect, step.document.as_deref());
    check(
        (baseline_box.width - 88.0).abs() < 0.01 && (baseline_box.height - 50.0).abs() < 0.01,
        format!("short doc box drifted from 88x50 baseline: {baseline_box:?}"),
    )?;
    check(
        multi_box.width > baseline_box.width && multi_box.height > baseline_box.height,
        format!(
            "multi-line bulleted doc did not auto-size beyond baseline: {multi_box:?} vs {baseline_box:?}"
        ),
    )?;
    check(
        multi_box.width <= 152.0 && multi_box.height <= 120.0,
        format!("multi-line doc exceeded max bounds: {multi_box:?}"),
    )?;

    // Lane height and next column gap must accommodate the enlarged multi-line document callout.
    let lane = layout
        .frame
        .lanes
        .iter()
        .find(|l| l.id == step.lane)
        .ok_or_else(|| "missing lane for multi-line doc step".to_owned())?;
    check(
        step_visual_bottom_rect(step, step_rect) <= lane.rect.bottom() + 0.01,
        format!(
            "multi-line doc overflowed lane bottom: {:.2} > {:.2}",
            step_visual_bottom_rect(step, step_rect),
            lane.rect.bottom()
        ),
    )?;
    for other in &with_doc.steps {
        if other.id == step.id {
            continue;
        }
        if let Some(other_rect) = layout.step_rect(&other.id) {
            check(
                !multi_box.intersects(other_rect),
                format!(
                    "multi-line doc box {multi_box:?} overlapped neighbor step {} {other_rect:?}",
                    other.id
                ),
            )?;
        }
    }
    check(
        step_visual_right_rect(step, step_rect) <= layout.frame.width + 0.01,
        "multi-line doc overflowed diagram frame right edge",
    )?;

    // Lossless round-trip across .drawio and .vsdx, plus valid .svg and .pdf exports.
    let drawio = write_drawio(&with_doc);
    let from_drawio = load_flow_bytes(drawio.as_bytes())
        .map_err(|e| format!("multi-line doc load drawio: {e}"))?;
    check(
        from_drawio == with_doc,
        format!(
            "multi-line doc draw.io round-trip mismatch: {:?} vs {:?}",
            from_drawio
                .steps
                .iter()
                .find(|s| s.id == step_id)
                .and_then(|s| s.document.as_deref()),
            step.document.as_deref()
        ),
    )?;

    let vsdx = write_vsdx(&with_doc).map_err(|e| format!("multi-line doc write vsdx: {e}"))?;
    let from_vsdx = load_flow_bytes(&vsdx).map_err(|e| format!("multi-line doc load vsdx: {e}"))?;
    check(
        from_vsdx == with_doc,
        "multi-line doc VSDX round-trip mismatch",
    )?;

    let svg = write_svg(&with_doc);
    check(
        svg.contains("Purchase Requisition Form") && svg.contains("Signed PO Copy"),
        "multi-line doc SVG missing bullet lines",
    )?;
    let pdf = write_pdf(&with_doc).map_err(|e| format!("multi-line doc write pdf: {e}"))?;
    check(
        pdf.starts_with(b"%PDF-1.4\n"),
        "multi-line doc PDF header invalid",
    )?;
    Ok(())
}
