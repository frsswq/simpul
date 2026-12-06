//! Soak verification: repeated edit/undo/redo/layout/export cycles staying invariant-clean
//! while confirming custom logo `Arc<str>` bytes stay pointer-shared across 200 undo snapshots.

use std::sync::Arc;

use flow_core::{
    DocumentStyle, FlowLogo, GridSlot, History, Side, StepKind, add_lane, add_line, chain_step,
    compact_grid, document_box_rect, import_logo_bytes, layout_flow, line_hops, load_flow_bytes,
    move_step_to_slot, renumber, reorder_lane, sample_flow, set_document, set_document_style,
    set_logo, step_visual_bottom_rect, step_visual_right_rect, update_step_text, write_drawio,
    write_pdf, write_svg, write_vsdx,
};

use crate::properties::Rng;
use crate::{check, is_orthogonal};

const SOAK_STEPS: usize = 220;
const EXPORT_INTERVAL: usize = 25;

pub(crate) fn verify_edit_undo_layout_export_soak() -> Result<(), String> {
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
