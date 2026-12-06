//! Soak verification: repeated edit/undo/redo/layout/export cycles staying invariant-clean
//! while confirming custom logo `Arc<str>` bytes stay pointer-shared across 200 undo snapshots.

use std::sync::Arc;

use flow_core::{
    FlowLogo, GridSlot, History, Side, StepKind, add_lane, add_line, chain_step, compact_grid,
    import_logo_bytes, layout_flow, line_hops, load_flow_bytes, move_step_to_slot, renumber,
    reorder_lane, sample_flow, set_document, set_logo, update_step_text, write_drawio, write_svg,
    write_vsdx,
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

    Ok(())
}
