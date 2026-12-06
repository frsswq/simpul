//! Generative property checks for clipboard copy/paste/duplicate, multi-page print splitting
//! with Off-Page Connector clearance, local draft persistence, and custom logo round-trips.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write as _};
use std::path::Path;

use flow_core::{
    DraftStore, End, FlowLogo, FlowPage, GridSlot, OffPageDirection, Rect, StepKind, add_line,
    auto_page_break_columns, compute_opc_layouts, duplicate_steps, enable_auto_page_breaks,
    extract_clipboard, import_logo_bytes, layout_flow, load_flow_bytes, move_page_break, new_flow,
    off_page_tag, opc_gutters, page_break_columns, parse_flow_json, paste_clipboard, place_step,
    read_vsdx, remove_lane, reset_page_breaks, sample_flow, set_label, set_logo, set_page_breaks,
    split_flow_pages, toggle_page_break, write_drawio, write_file_atomic, write_flow_json,
    write_pdf_paginated, write_png, write_svg, write_svg_pages, write_vsdx,
};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::check;
use crate::prop_export::parse_xml_strict;
use crate::properties::{Rng, gen_valid_flow};

/// Property check for clipboard copy/paste/duplicate invariants (disjoint IDs, internal
/// connector preservation, lane fallback, and strict grid invariants).
pub(crate) fn prop_clipboard_and_duplicate(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..60 {
        let flow = gen_valid_flow(rng, 4, 10);
        flow.check_invariants()?;
        if flow.steps.is_empty() {
            continue;
        }
        let mut selected = HashSet::new();
        for step in &flow.steps {
            if rng.bool() {
                selected.insert(step.id.clone());
            }
        }
        if selected.is_empty() {
            selected.insert(flow.steps[0].id.clone());
        }

        let clip = extract_clipboard(&flow, &selected)
            .ok_or_else(|| format!("trial {trial}: extract_clipboard returned None"))?;
        check(
            clip.steps.len() == selected.len(),
            format!("trial {trial}: clipboard step count mismatch"),
        )?;
        let expected_internal_lines = flow
            .lines
            .iter()
            .filter(|l| selected.contains(&l.from.step) && selected.contains(&l.to.step))
            .count();
        check(
            clip.lines.len() == expected_internal_lines,
            format!("trial {trial}: clipboard internal line count mismatch"),
        )?;

        let (pasted, pasted_ids) = paste_clipboard(&flow, &clip, 1);
        pasted.check_invariants()?;
        check(
            pasted_ids.len() == clip.steps.len()
                && pasted.steps.len() == flow.steps.len() + clip.steps.len()
                && pasted.lines.len() == flow.lines.len() + clip.lines.len(),
            format!("trial {trial}: paste counts mismatch"),
        )?;
        for pid in &pasted_ids {
            check(
                !flow.steps.iter().any(|s| s.id == *pid),
                format!("trial {trial}: pasted ID {pid} collided with existing step"),
            )?;
        }

        // Delete a lane referenced by the clipboard (when > 1 lane) and verify fallback paste.
        let reduced = if flow.lanes.len() > 1 {
            remove_lane(&flow, &flow.lanes[0].id)
        } else {
            flow.clone()
        };
        let (fallback, fb_ids) = paste_clipboard(&reduced, &clip, 1);
        fallback.check_invariants()?;
        check(
            fb_ids.len() == clip.steps.len(),
            format!("trial {trial}: fallback paste after lane removal dropped steps"),
        )?;

        // Duplicate directly preserves invariants and doubles selected steps.
        let (dup, dup_ids) = duplicate_steps(&flow, &selected);
        dup.check_invariants()?;
        check(
            dup_ids.len() == selected.len() && dup.steps.len() == flow.steps.len() + selected.len(),
            format!("trial {trial}: duplicate_steps count mismatch"),
        )?;
    }
    Ok(())
}

/// Property check for multi-page print splitting, Off-Page Connector pairing, SVG pages with
/// left/right gutter clearance and non-overlapping stacked OPCs, and multi-page PDF 1.4 export.
pub(crate) fn prop_pagination_and_multipage_exports(rng: &mut Rng) -> Result<(), String> {
    check(
        off_page_tag(0) == "A" && off_page_tag(25) == "Z" && off_page_tag(26) == "AA",
        "off_page_tag sequence mismatch",
    )?;

    for trial in 0..25 {
        // Build a wide multi-page flowchart spanning 8..=15 columns with forward and rework lines,
        // including a stacked left-side OPC pair on page 2 col 0 (both incoming A and outgoing B).
        let mut flow = new_flow("sop");
        let l0 = flow.lanes[0].id.clone();
        let l1 = flow.lanes[1].id.clone();
        let cols = 8 + (rng.usize(8) as u16);
        let mut step_ids = Vec::new();
        for col in 0..cols {
            let lane = if col % 2 == 0 { &l0 } else { &l1 };
            let kind = if col == 0 {
                StepKind::Start
            } else if col + 1 == cols {
                StepKind::End
            } else if col % 3 == 0 {
                StepKind::Decision
            } else {
                StepKind::Process
            };
            let (next, id_opt) = place_step(&flow, kind, GridSlot::new(lane, 0, col));
            flow = next;
            if let Some(id) = id_opt {
                step_ids.push(id);
            }
        }
        // Connect forward chain plus a cross-page backward rework edge from page 2's first step.
        for pair in step_ids.windows(2) {
            let (next, line_opt) = add_line(&flow, End::auto(&pair[0]), End::auto(&pair[1]));
            flow = next;
            if let Some(lid) = line_opt {
                flow = set_label(&flow, &lid, Some("Yes".to_owned()));
            }
        }
        if step_ids.len() >= 6 {
            let (next, rework_opt) =
                add_line(&flow, End::auto(&step_ids[4]), End::auto(&step_ids[1]));
            flow = next;
            if let Some(lid) = rework_opt {
                flow = set_label(&flow, &lid, Some("Revise".to_owned()));
            }
        }
        flow.check_invariants()?;

        let max_cols = 4u16;
        // Page splitting is OFF by default (`page_breaks == None` stays a single page).
        check(
            page_break_columns(&flow, max_cols).is_empty()
                && split_flow_pages(&flow, max_cols).len() == 1,
            format!("trial {trial}: expected page splitting OFF by default"),
        )?;

        // Opting into auto page splitting produces >= 2 pages with paired OPCs.
        let flow = enable_auto_page_breaks(&flow, max_cols);
        let pages = split_flow_pages(&flow, max_cols);
        let breaks = page_break_columns(&flow, max_cols);
        check(
            pages.len() >= 2
                && breaks == auto_page_break_columns(&flow, max_cols)
                && breaks.len() + 1 == pages.len(),
            format!("trial {trial}: expected >= 2 pages and matching page breaks"),
        )?;

        // Every step appears on exactly one page; every page is a valid Flow.
        let mut seen_steps = HashSet::new();
        let mut step_page: HashMap<String, usize> = HashMap::new();
        let mut outgoing_by_tag: HashMap<String, (usize, usize)> = HashMap::new();
        let mut incoming_by_tag: HashMap<String, (usize, usize)> = HashMap::new();

        for (idx, page) in pages.iter().enumerate() {
            page.flow.check_invariants()?;
            check(
                page.page_number == idx + 1 && page.total_pages == pages.len(),
                format!("trial {trial}: page numbering mismatch"),
            )?;
            for s in &page.flow.steps {
                check(
                    seen_steps.insert(s.id.clone()),
                    format!("trial {trial}: duplicate step {} across pages", s.id),
                )?;
                step_page.insert(s.id.clone(), page.page_number);
            }
            for opc in &page.off_page_connectors {
                check(
                    page.flow.steps.iter().any(|s| s.id == opc.local_step_id),
                    format!("trial {trial}: OPC references missing local step"),
                )?;
                match opc.direction {
                    OffPageDirection::Outgoing => {
                        outgoing_by_tag
                            .insert(opc.tag.clone(), (page.page_number, opc.remote_page));
                    }
                    OffPageDirection::Incoming => {
                        incoming_by_tag
                            .insert(opc.tag.clone(), (page.page_number, opc.remote_page));
                    }
                }
            }
        }
        check(
            seen_steps.len() == flow.steps.len(),
            format!("trial {trial}: step count lost during split"),
        )?;

        // Every cross-page line produced an exact reciprocal (Outgoing, Incoming) OPC pair.
        let expected_crossings = flow
            .lines
            .iter()
            .filter(|l| step_page.get(&l.from.step) != step_page.get(&l.to.step))
            .count();
        check(
            outgoing_by_tag.len() == expected_crossings
                && incoming_by_tag.len() == expected_crossings,
            format!("trial {trial}: OPC pair count mismatch"),
        )?;
        for (tag, (from_p, to_p)) in &outgoing_by_tag {
            let Some(&(inc_p, back_p)) = incoming_by_tag.get(tag) else {
                return Err(format!("trial {trial}: missing Incoming OPC for tag {tag}"));
            };
            check(
                inc_p == *to_p && back_p == *from_p,
                format!("trial {trial}: non-reciprocal OPC pages for tag {tag}"),
            )?;
        }

        // Verify SVG pages are valid XML with left/right OPC clearance and no badge collisions.
        let svgs = write_svg_pages(&flow, max_cols);
        check(
            svgs.len() == pages.len(),
            format!("trial {trial}: SVG page count mismatch"),
        )?;
        for (page, svg) in pages.iter().zip(svgs.iter()) {
            parse_xml_strict(&format!("trial-{trial}-page-{}", page.page_number), svg)?;
            let has_left_opc = page.off_page_connectors.iter().any(|opc| {
                !((opc.direction == OffPageDirection::Outgoing && opc.is_forward)
                    || (opc.direction == OffPageDirection::Incoming && !opc.is_forward))
            });
            if has_left_opc {
                check(
                    svg.contains(r#"transform="translate(96.00,0)""#),
                    format!(
                        "trial {trial} page {}: missing left OPC gutter shift",
                        page.page_number
                    ),
                )?;
            }
            for opc in &page.off_page_connectors {
                check(
                    svg.contains(&format!("p. {}", opc.remote_page)),
                    format!(
                        "trial {trial}: SVG page missing remote caption p. {}",
                        opc.remote_page
                    ),
                )?;
            }
            verify_svg_opc_clearance(
                &format!("trial-{trial}-page-{}", page.page_number),
                page,
                svg,
                has_left_opc,
            )?;
        }

        // Verify user-adjustable page_breaks (custom cut, move, toggle to 1 page, JSON round-trip, reset).
        let custom = set_page_breaks(&flow, vec![5, 2, 0, 2]);
        custom.check_invariants()?;
        check(
            custom.page_breaks == Some(vec![2, 5])
                && page_break_columns(&custom, max_cols) == vec![2, 5]
                && split_flow_pages(&custom, max_cols).len() == 3,
            format!("trial {trial}: custom page_breaks normalization or splitting mismatch"),
        )?;
        let json_custom = write_flow_json(&custom)
            .map_err(|e| format!("trial {trial}: write_flow_json failed: {e}"))?;
        let parsed_custom = parse_flow_json(&json_custom)
            .map_err(|e| format!("trial {trial}: parse_flow_json failed: {e}"))?;
        check(
            parsed_custom.page_breaks == Some(vec![2, 5]),
            format!("trial {trial}: page_breaks lost on JSON round-trip"),
        )?;
        let moved = move_page_break(&custom, 2, 3, max_cols);
        moved.check_invariants()?;
        check(
            moved.page_breaks == Some(vec![3, 5]),
            format!("trial {trial}: move_page_break mismatch"),
        )?;
        let single_break = set_page_breaks(&flow, vec![3]);
        let forced_one_page = toggle_page_break(&single_break, 3, max_cols);
        forced_one_page.check_invariants()?;
        check(
            forced_one_page.page_breaks.is_none()
                && page_break_columns(&forced_one_page, max_cols).is_empty()
                && split_flow_pages(&forced_one_page, max_cols).len() == 1,
            format!("trial {trial}: removing last page break did not disable page splitting"),
        )?;
        let reset = reset_page_breaks(&custom);
        reset.check_invariants()?;
        check(
            reset.page_breaks.is_none() && page_break_columns(&reset, max_cols).is_empty(),
            format!("trial {trial}: reset_page_breaks did not disable page splitting"),
        )?;

        // Verify multi-page PDF 1.4 output on first 3 trials (fast rasterization check).
        if trial < 3 {
            let pdf = write_pdf_paginated(&flow, max_cols)
                .map_err(|e| format!("trial {trial}: write_pdf_paginated failed: {e}"))?;
            let count_marker = format!("/Count {}", pages.len());
            check(
                pdf.starts_with(b"%PDF-1.4\n")
                    && pdf
                        .windows(count_marker.len())
                        .any(|w| w == count_marker.as_bytes())
                    && pdf.windows(5).rev().any(|w| w == b"%%EOF"),
                format!("trial {trial}: multi-page PDF missing {count_marker} or EOF"),
            )?;
        }
    }
    Ok(())
}

/// Verify that every Off-Page Connector pentagon in `svg` clears all step bounding boxes
/// (with >= 24 px horizontal channel on the left/right) and that stacked OPCs never overlap
/// each other or their `p. N` captions.
fn verify_svg_opc_clearance(
    label: &str,
    page: &FlowPage,
    svg: &str,
    has_left_opc: bool,
) -> Result<(), String> {
    if page.off_page_connectors.is_empty() {
        return Ok(());
    }
    let left_shift = if has_left_opc { 96.0 } else { 0.0 };
    let layout = layout_flow(&page.flow);
    let step_rects: Vec<Rect> = page
        .flow
        .steps
        .iter()
        .filter_map(|s| layout.step_rect(&s.id))
        .map(|r| Rect::new(r.x + left_shift, r.y, r.width, r.height))
        .collect();

    let mut opc_boxes: Vec<Rect> = Vec::new();
    let mut reader = Reader::from_str(svg);
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Empty(e) | Event::Start(e)) if e.name().as_ref() == b"polygon" => {
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == b"points"
                        && let Ok(val) = attr.normalized_value(XmlVersion::Implicit1_0)
                    {
                        let pts: Vec<(f64, f64)> = val
                            .split_whitespace()
                            .filter_map(|pair| {
                                let (xs, ys) = pair.split_once(',')?;
                                Some((xs.parse::<f64>().ok()?, ys.parse::<f64>().ok()?))
                            })
                            .collect();
                        if pts.len() == 5 {
                            let min_x = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
                            let max_x = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
                            let min_y = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
                            let max_y = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
                            let mid_y = f64::midpoint(min_y, max_y);
                            let is_right_pointing = (pts[0].0 - min_x).abs() < 0.05
                                && (pts[4].0 - min_x).abs() < 0.05
                                && (pts[2].0 - max_x).abs() < 0.05
                                && (pts[2].1 - mid_y).abs() < 0.05
                                && pts[1].0 < max_x - 4.0;
                            let is_left_pointing = (pts[1].0 - max_x).abs() < 0.05
                                && (pts[2].0 - max_x).abs() < 0.05
                                && (pts[4].0 - min_x).abs() < 0.05
                                && (pts[4].1 - mid_y).abs() < 0.05
                                && pts[0].0 > min_x + 4.0;
                            check(
                                is_right_pointing || is_left_pointing,
                                format!(
                                    "{label}: OPC polygon {pts:?} is not a horizontal flow-direction pentagon"
                                ),
                            )?;
                            opc_boxes.push(Rect::new(
                                min_x,
                                min_y,
                                max_x - min_x,
                                (max_y - min_y) + 12.0,
                            ));
                        }
                    }
                }
            }
            Ok(_) => {}
            Err(e) => return Err(format!("{label}: SVG polygon scan error: {e}")),
        }
    }

    check(
        opc_boxes.len() == page.off_page_connectors.len(),
        format!(
            "{label}: expected {} OPC pentagons, found {}",
            page.off_page_connectors.len(),
            opc_boxes.len()
        ),
    )?;

    let (lg, rg) = opc_gutters(&page.off_page_connectors);
    let badge_layouts = compute_opc_layouts(
        &page.flow,
        &layout,
        &page.off_page_connectors,
        layout.frame.width + lg + rg,
        lg,
    );
    check(
        badge_layouts.len() == page.off_page_connectors.len(),
        format!("{label}: compute_opc_layouts count mismatch"),
    )?;
    let mut group_counts: HashMap<(&str, u16, bool), usize> = HashMap::new();
    for opc in &page.off_page_connectors {
        let on_right = (opc.direction == OffPageDirection::Outgoing && opc.is_forward)
            || (opc.direction == OffPageDirection::Incoming && !opc.is_forward);
        *group_counts
            .entry((opc.lane.as_str(), opc.track, on_right))
            .or_insert(0) += 1;
    }
    let step_map: HashMap<&str, &flow_core::Step> =
        page.flow.steps.iter().map(|s| (s.id.as_str(), s)).collect();
    for (opc, badge) in page.off_page_connectors.iter().zip(badge_layouts.iter()) {
        let on_right = (opc.direction == OffPageDirection::Outgoing && opc.is_forward)
            || (opc.direction == OffPageDirection::Incoming && !opc.is_forward);
        let group_total = group_counts
            .get(&(opc.lane.as_str(), opc.track, on_right))
            .copied()
            .unwrap_or(1);
        let can_straight = group_total == 1
            || (group_total == 2
                && step_map
                    .get(opc.local_step_id.as_str())
                    .is_some_and(|s| s.kind != StepKind::Decision)
                && layout
                    .step_rect(&opc.local_step_id)
                    .is_some_and(|r| r.height >= 60.0));
        check(
            crate::is_orthogonal(&badge.connector_path),
            format!(
                "{label}: OPC '{}' connector is not orthogonal: {:?}",
                badge.tag, badge.connector_path
            ),
        )?;
        let start = badge.connector_path[0];
        let end = badge.connector_path[badge.connector_path.len() - 1];
        let straight_blocked = page.flow.steps.iter().any(|other| {
            other.id != opc.local_step_id
                && layout.step_rect(&other.id).is_some_and(|raw| {
                    let r = Rect::new(raw.x + lg, raw.y, raw.width, raw.height);
                    let lo_x = start.x.min(end.x);
                    let hi_x = start.x.max(end.x);
                    start.y > r.y - 4.0
                        && start.y < r.bottom() + 4.0
                        && hi_x > r.x - 4.0
                        && lo_x < r.right() + 4.0
                })
        });
        if can_straight && !straight_blocked {
            check(
                badge.connector_path.len() == 2 && (start.y - end.y).abs() < 0.5,
                format!(
                    "{label}: OPC '{}' expected straight horizontal connector when unobstructed, got {:?}",
                    badge.tag, badge.connector_path
                ),
            )?;
        }
    }

    for b in &opc_boxes {
        for sr in &step_rects {
            let horiz_overlap = b.x < sr.right() + 24.0 && b.right() + 24.0 > sr.x;
            let vert_overlap = b.y < sr.bottom() && b.bottom() > sr.y;
            check(
                !(horiz_overlap && vert_overlap),
                format!("{label}: OPC badge {b:?} intruded into step {sr:?} clearance zone"),
            )?;
        }
    }
    for (i, a) in opc_boxes.iter().enumerate() {
        for b in &opc_boxes[(i + 1)..] {
            let overlap_x = a.x < b.right() && a.right() > b.x;
            let overlap_y = a.y < b.bottom() && a.bottom() > b.y;
            check(
                !(overlap_x && overlap_y),
                format!("{label}: stacked OPC badges {a:?} and {b:?} overlap"),
            )?;
        }
    }
    Ok(())
}

/// Property check for local `DraftStore` atomic persistence, listing, deletion, and ID validation.
pub(crate) fn prop_draft_library_persistence() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("simpul-verify-drafts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = DraftStore::new(&dir);

    let flow_a = new_flow("sop");
    let (flow_b, _) = place_step(
        &flow_a,
        StepKind::Start,
        GridSlot::new(&flow_a.lanes[0].id, 0, 0),
    );

    check(
        store.save_draft("../escape", &flow_a, None, 100).is_err()
            && store.save_draft("", &flow_a, None, 100).is_err()
            && store.load_draft("a/b").is_err(),
        "DraftStore failed to reject invalid draft IDs",
    )?;
    check(
        DraftStore::resolve_dir(None, Some("/tmp/xdg"), Some("/tmp/home")).is_some(),
        "DraftStore::resolve_dir returned None for valid env inputs",
    )?;

    let meta_a = store
        .save_draft("draft-1", &flow_a, None, 1000)
        .map_err(|e| format!("save draft-1 failed: {e}"))?;
    let meta_b = store
        .save_draft(
            "draft-2",
            &flow_b,
            Some(Path::new("/tmp/example.json")),
            2000,
        )
        .map_err(|e| format!("save draft-2 failed: {e}"))?;
    check(
        meta_a.id == "draft-1" && meta_b.file_path.as_deref() == Some("/tmp/example.json"),
        "DraftMeta fields mismatch",
    )?;

    let loaded = store
        .load_draft("draft-2")
        .map_err(|e| format!("load draft-2 failed: {e}"))?;
    check(loaded.flow == flow_b, "DraftStore round-trip flow mismatch")?;

    let mut listed = store
        .list_drafts()
        .map_err(|e| format!("list_drafts failed: {e}"))?;
    check(
        listed.len() == 2
            && listed[0].id == "draft-2"
            && listed[1].id == "draft-1"
            && DraftStore::next_draft_id(&listed) == "draft-3"
            && DraftStore::find_draft_id_for_path(&listed, Path::new("/tmp/example.json"))
                .as_deref()
                == Some("draft-2"),
        format!("unexpected draft listing or lookup: {listed:?}"),
    )?;

    let updated_a = store
        .save_draft("draft-1", &flow_a, None, 3000)
        .map_err(|e| format!("resave draft-1 failed: {e}"))?;
    DraftStore::upsert_meta(&mut listed, updated_a);
    check(
        listed.len() == 2 && listed[0].id == "draft-1",
        "DraftStore::upsert_meta did not promote updated draft to newest",
    )?;

    let pruned = store
        .prune_excess(1)
        .map_err(|e| format!("prune_excess failed: {e}"))?;
    check(
        pruned == vec!["draft-2".to_owned()],
        format!("prune_excess(1) expected [draft-2], got {pruned:?}"),
    )?;

    store
        .delete_draft("draft-1")
        .map_err(|e| format!("delete_draft failed: {e}"))?;
    let after_del = store
        .list_drafts()
        .map_err(|e| format!("list_drafts after delete failed: {e}"))?;
    check(
        after_del.is_empty(),
        "delete_draft did not remove remaining draft-1 cleanly",
    )?;

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// Property check for custom PNG/SVG logo import, hidden logos, and lossless round-trip across
/// `.json`, `.drawio`, `.vsdx`, `.svg`, and `.png`.
pub(crate) fn prop_custom_logo_roundtrip() -> Result<(), String> {
    check(import_logo_bytes(&[]).is_err(), "empty logo should fail")?;
    check(
        import_logo_bytes(b"not an image").is_err(),
        "corrupt logo should fail",
    )?;

    let svg_logo = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="80" viewBox="0 0 200 80"><rect width="200" height="80" fill="#2B579A"/></svg>"##;
    let imported =
        import_logo_bytes(svg_logo).map_err(|e| format!("import_logo_bytes(svg) failed: {e}"))?;
    let FlowLogo::Png {
        width,
        height,
        ref data_base64,
    } = imported
    else {
        return Err("expected FlowLogo::Png from SVG import".to_owned());
    };
    check(
        width > 0 && height > 0 && !data_base64.is_empty(),
        "imported logo had empty dimensions or data",
    )?;

    let sample = sample_flow();
    for (label, logo_opt) in [("empty-default", None), ("custom-png", Some(imported))] {
        let with_logo = set_logo(&sample, logo_opt);
        with_logo.check_invariants()?;

        let json = write_flow_json(&with_logo).map_err(|e| format!("{label} json: {e}"))?;
        let from_json = parse_flow_json(&json).map_err(|e| format!("{label} parse json: {e}"))?;
        check(from_json == with_logo, format!("{label}: JSON mismatch"))?;

        let drawio = write_drawio(&with_logo);
        parse_xml_strict(&format!("{label}.drawio"), &drawio)?;
        if with_logo.logo.is_none() {
            check(
                !drawio.contains("simpulRole=logo-image"),
                "empty-default draw.io unexpectedly emitted a logo-image",
            )?;
        }
        let from_drawio =
            load_flow_bytes(drawio.as_bytes()).map_err(|e| format!("{label} load drawio: {e}"))?;
        check(
            from_drawio == with_logo,
            format!("{label}: draw.io round-trip mismatch"),
        )?;

        let vsdx = write_vsdx(&with_logo).map_err(|e| format!("{label} write vsdx: {e}"))?;
        let from_vsdx = load_flow_bytes(&vsdx).map_err(|e| format!("{label} load vsdx: {e}"))?;
        check(
            from_vsdx == with_logo,
            format!("{label}: VSDX round-trip mismatch"),
        )?;

        let svg = write_svg(&with_logo);
        parse_xml_strict(&format!("{label}.svg"), &svg)?;
        if matches!(with_logo.logo, Some(FlowLogo::Png { .. })) {
            check(
                svg.contains("data:image/png;base64,"),
                "SVG missing embedded custom PNG logo",
            )?;
        } else {
            check(
                !svg.contains("data:image/png;base64,") && !svg.contains("#1D3863"),
                "empty-default SVG unexpectedly rendered a default logo",
            )?;
        }
        let png = write_png(&with_logo).map_err(|e| format!("{label} write_png: {e}"))?;
        check(
            png.starts_with(b"\x89PNG\r\n\x1a\n") && png.len() > 2048,
            format!("{label}: invalid PNG output"),
        )?;
    }

    // Legacy JSON files using `"logo": "hidden"` must still parse and export cleanly as empty.
    let legacy_hidden = set_logo(&sample, Some(FlowLogo::Hidden));
    let legacy_json =
        write_flow_json(&legacy_hidden).map_err(|e| format!("legacy hidden json: {e}"))?;
    let reparsed_hidden =
        parse_flow_json(&legacy_json).map_err(|e| format!("legacy hidden parse: {e}"))?;
    check(
        reparsed_hidden == legacy_hidden,
        "legacy hidden logo JSON did not round-trip",
    )?;
    let hidden_svg = write_svg(&legacy_hidden);
    check(
        !hidden_svg.contains("data:image/png;base64,") && !hidden_svg.contains("#1D3863"),
        "legacy hidden logo SVG unexpectedly rendered a logo",
    )?;
    Ok(())
}

/// Property check for lossless `page_breaks` round-trip across `.json`/`.drawio`/`.vsdx`,
/// atomic file writes leaving zero temporary files, and `.vsdx` archive safety limits.
pub(crate) fn prop_page_breaks_atomic_and_zip_limits() -> Result<(), String> {
    let sample = sample_flow();
    for (label, breaks) in [("off-default", None), ("manual-cuts", Some(vec![2, 4]))] {
        let mut flow = match breaks {
            None => reset_page_breaks(&sample),
            Some(cols) => set_page_breaks(&sample, cols),
        };
        flow.check_invariants()?;

        let json = write_flow_json(&flow).map_err(|e| format!("{label} json: {e}"))?;
        let from_json = parse_flow_json(&json).map_err(|e| format!("{label} parse json: {e}"))?;
        check(
            from_json == flow,
            format!("{label}: JSON page_breaks mismatch"),
        )?;

        let drawio = write_drawio(&flow);
        parse_xml_strict(&format!("{label}.drawio"), &drawio)?;
        let from_drawio =
            load_flow_bytes(drawio.as_bytes()).map_err(|e| format!("{label} load drawio: {e}"))?;
        check(
            from_drawio == flow,
            format!(
                "{label}: draw.io page_breaks round-trip mismatch ({:?} vs {:?})",
                from_drawio.page_breaks, flow.page_breaks
            ),
        )?;

        let vsdx = write_vsdx(&flow).map_err(|e| format!("{label} write vsdx: {e}"))?;
        let from_vsdx = load_flow_bytes(&vsdx).map_err(|e| format!("{label} load vsdx: {e}"))?;
        check(
            from_vsdx == flow,
            format!(
                "{label}: VSDX page_breaks round-trip mismatch ({:?} vs {:?})",
                from_vsdx.page_breaks, flow.page_breaks
            ),
        )?;
        flow.page_breaks = None;
    }

    // Verify atomic file create + overwrite leaves no stray .tmp files behind.
    let tmp_dir = std::env::temp_dir().join(format!("simpul-atomic-verify-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("create atomic temp dir: {e}"))?;
    let target = tmp_dir.join("diagram.vsdx");
    write_file_atomic(&target, b"first-version").map_err(|e| format!("atomic write 1: {e}"))?;
    write_file_atomic(&target, b"second-version").map_err(|e| format!("atomic write 2: {e}"))?;
    let content = std::fs::read(&target).map_err(|e| format!("read atomic target: {e}"))?;
    check(
        content == b"second-version",
        "write_file_atomic did not overwrite destination content cleanly",
    )?;
    let entries: Vec<String> = std::fs::read_dir(&tmp_dir)
        .map_err(|e| format!("read atomic temp dir: {e}"))?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let _ = std::fs::remove_dir_all(&tmp_dir);
    check(
        entries == vec!["diagram.vsdx".to_owned()],
        format!("write_file_atomic left unexpected files: {entries:?}"),
    )?;

    // Verify bounded .vsdx ZIP extraction rejects archives with > 512 entries.
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for i in 0..515 {
            writer
                .start_file(format!("part_{i}.xml"), opts)
                .map_err(|e| format!("zip start_file: {e}"))?;
            writer
                .write_all(b"<x/>")
                .map_err(|e| format!("zip write_all: {e}"))?;
        }
        writer.finish().map_err(|e| format!("zip finish: {e}"))?;
    }
    let too_many_entries = cursor.into_inner();
    check(
        read_vsdx(&too_many_entries).is_err(),
        "read_vsdx accepted a ZIP archive exceeding entry limit",
    )?;

    Ok(())
}
