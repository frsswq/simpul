//! Generative export and round-trip property tests for `.vsdx`, `.drawio`, `.json`, and `.svg`
//! covering historical bugs `2b9bacc`, `b642009`, `95ce455`, `7d00cf6`, and `1fa1349`.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read as _};
use std::path::Path;

use flow_core::{
    DraftStore, End, Flow, FlowLogo, GridSlot, OffPageDirection, StepKind, add_line,
    duplicate_steps, extract_clipboard, frame_of, import_logo_bytes, load_flow_bytes, new_flow,
    off_page_tag, page_break_columns, parse_flow_json, paste_clipboard, place_step, remove_lane,
    sample_flow, set_logo, split_flow_pages, write_drawio, write_flow_json, write_pdf_paginated,
    write_png, write_svg, write_svg_pages, write_vsdx,
};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use zip::ZipArchive;

use crate::check;
use crate::properties::{Rng, gen_valid_flow};

fn parse_xml_strict(label: &str, xml: &str) -> Result<(), String> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => return Ok(()),
            Ok(_) => {}
            Err(err) => return Err(format!("{label}: XML parse error: {err}")),
        }
    }
}

/// Assert every structural Visio invariant from commits `2b9bacc`, `b642009`, and `95ce455`:
/// - Zero `F="No Formula"` on master shapes (cached formulas never cleared).
/// - Every `Property` section `Value` cell carries `U="STR"`.
/// - Exact 24 px page margin (`PageWidth`, `PageHeight`), `ShowPageBreaks=0`, `PrintFitOnPages=1`.
/// - CFF title band height equals `first_lane_y` (zero gap to Swimlane List).
/// - `title-border` chrome shape and exactly `flow.lanes.len()` dashed `lane-divider` shapes.
/// - Exactly `flow.lines.len() * 2` `<Connect>` records.
/// - Starter thumbnail/custom metadata stripped.
fn check_vsdx_properties(label: &str, flow: &Flow, bytes: &[u8]) -> Result<(), String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("{label}: zip error: {e}"))?;
    let frame = frame_of(flow);
    let expected_pw = (frame.width + 48.0) / 96.0;
    let expected_ph = (frame.height + 48.0) / 96.0;
    let expected_title_h_in = frame.lanes.first().map_or(frame.title.height, |l| l.rect.y) / 96.0;

    let mut page_w: Option<f64> = None;
    let mut page_h: Option<f64> = None;
    let mut saw_show_page_breaks_zero = false;
    let mut saw_print_fit = false;
    let mut saw_title_border = false;
    let mut saw_cff_title_h = false;
    let mut lane_dividers = 0usize;
    let mut connect_count = 0usize;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("{label}: entry {idx}: {e}"))?;
        let name = entry.name().to_owned();
        check(
            name != "docProps/thumbnail.emf" && name != "docProps/custom.xml",
            format!("{label}: starter metadata leaked: {name}"),
        )?;

        let is_xml_part = Path::new(&name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xml") || ext.eq_ignore_ascii_case("rels"));
        if !is_xml_part {
            continue;
        }
        let mut content = String::new();
        entry
            .read_to_string(&mut content)
            .map_err(|e| format!("{label}:{name}: UTF-8: {e}"))?;
        parse_xml_strict(&format!("{label}:{name}"), &content)?;

        if name == "visio/windows.xml" && content.contains("<ShowPageBreaks>0</ShowPageBreaks>") {
            saw_show_page_breaks_zero = true;
        } else if name == "visio/pages/pages.xml" {
            saw_print_fit = content.contains("PrintFitOnPages")
                && content.contains("PrintPagesAcross")
                && content.contains("PrintPagesDown");
            let mut reader = Reader::from_str(&content);
            loop {
                match reader.read_event() {
                    Ok(Event::Eof) => break,
                    Ok(Event::Empty(e) | Event::Start(e)) if e.name().as_ref() == b"Cell" => {
                        let mut cell_n = None;
                        let mut cell_v = None;
                        for attr in e.attributes().flatten() {
                            if let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0) {
                                if attr.key.as_ref() == b"N" {
                                    cell_n = Some(v.into_owned());
                                } else if attr.key.as_ref() == b"V" {
                                    cell_v = Some(v.into_owned());
                                }
                            }
                        }
                        if let (Some(n), Some(v)) = (cell_n.as_deref(), cell_v.as_deref()) {
                            if n == "PageWidth" {
                                page_w = v.parse::<f64>().ok();
                            } else if n == "PageHeight" {
                                page_h = v.parse::<f64>().ok();
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(e) => return Err(format!("{label}: pages.xml error: {e}")),
                }
            }
        } else if name == "visio/pages/page1.xml" {
            // Regression guard for commit 2b9bacc: never emit F="No Formula".
            check(
                !content.contains(r#"F="No Formula""#),
                format!("{label}: page1.xml contains disallowed F=\"No Formula\""),
            )?;
            saw_title_border = content.contains(r#"V="title-border""#);
            lane_dividers = content.matches(r#"V="lane-divider""#).count();

            let mut reader = Reader::from_str(&content);
            let mut in_property_section = false;
            let mut in_cff_container = false;
            let mut shape_depth = 0usize;
            loop {
                match reader.read_event() {
                    Ok(Event::Eof) => break,
                    Ok(Event::Start(e)) => {
                        let tag = e.name();
                        if tag.as_ref() == b"Shape" {
                            shape_depth += 1;
                            if shape_depth == 1 {
                                in_cff_container = e.attributes().flatten().any(|a| {
                                    a.key.as_ref() == b"NameU"
                                        && a.normalized_value(XmlVersion::Implicit1_0)
                                            .is_ok_and(|v| v == "CFF Container")
                                });
                            }
                        } else if tag.as_ref() == b"Section" {
                            if e.attributes().flatten().any(|a| {
                                a.key.as_ref() == b"N"
                                    && a.normalized_value(XmlVersion::Implicit1_0)
                                        .is_ok_and(|v| v == "Property")
                            }) {
                                in_property_section = true;
                            }
                        } else if tag.as_ref() == b"Connect" {
                            connect_count += 1;
                        }
                    }
                    Ok(Event::Empty(e)) => {
                        let tag = e.name();
                        if tag.as_ref() == b"Connect" {
                            connect_count += 1;
                        } else if tag.as_ref() == b"Cell" {
                            let mut cell_n = None;
                            let mut cell_v = None;
                            let mut cell_u = None;
                            for attr in e.attributes().flatten() {
                                if let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0) {
                                    match attr.key.as_ref() {
                                        b"N" => cell_n = Some(v.into_owned()),
                                        b"V" => cell_v = Some(v.into_owned()),
                                        b"U" => cell_u = Some(v.into_owned()),
                                        _ => {}
                                    }
                                }
                            }
                            // Commit 2b9bacc: every Property Value cell must carry U="STR".
                            if in_property_section && cell_n.as_deref() == Some("Value") {
                                check(
                                    cell_u.as_deref() == Some("STR"),
                                    format!(
                                        "{label}: Property Value cell missing U=\"STR\" (got {cell_u:?})"
                                    ),
                                )?;
                            }
                            // Commit 2b9bacc: CFF Container heading height matches first_lane_y.
                            if in_cff_container
                                && shape_depth == 2
                                && cell_n.as_deref() == Some("Height")
                                && let Some(h) =
                                    cell_v.as_deref().and_then(|s| s.parse::<f64>().ok())
                                && (h - expected_title_h_in).abs() < 0.02
                            {
                                saw_cff_title_h = true;
                            }
                        }
                    }
                    Ok(Event::End(e)) => {
                        let tag = e.name();
                        if tag.as_ref() == b"Section" {
                            in_property_section = false;
                        } else if tag.as_ref() == b"Shape" {
                            if shape_depth == 1 {
                                in_cff_container = false;
                            }
                            shape_depth = shape_depth.saturating_sub(1);
                        }
                    }
                    Ok(_) => {}
                    Err(e) => return Err(format!("{label}: page1.xml parse error: {e}")),
                }
            }
        }
    }

    check(
        saw_show_page_breaks_zero,
        format!("{label}: missing ShowPageBreaks=0"),
    )?;
    check(saw_print_fit, format!("{label}: missing PrintFitOnPages"))?;
    check(
        page_w.is_some_and(|w| (w - expected_pw).abs() < 0.02)
            && page_h.is_some_and(|h| (h - expected_ph).abs() < 0.02),
        format!(
            "{label}: page size ({page_w:?}x{page_h:?}) != ({expected_pw:.3}x{expected_ph:.3})"
        ),
    )?;
    check(saw_title_border, format!("{label}: missing title-border"))?;
    check(
        saw_cff_title_h,
        format!("{label}: CFF title subshape height did not match first_lane_y"),
    )?;
    check(
        lane_dividers == flow.lanes.len(),
        format!(
            "{label}: lane divider count {lane_dividers} != {}",
            flow.lanes.len()
        ),
    )?;
    check(
        connect_count == flow.lines.len() * 2,
        format!(
            "{label}: Connect count {connect_count} != {}",
            flow.lines.len() * 2
        ),
    )?;
    Ok(())
}

/// Historical Bugs H11/H12 (`2b9bacc`, `b642009`, `95ce455`):
/// Across generated flows (including `new_flow("sop")`), `.vsdx` export satisfies all Visio
/// geometry, unit, margin, chrome, and glue invariants.
pub(crate) fn prop_vsdx_export_invariants(rng: &mut Rng) -> Result<(), String> {
    let empty_doc = new_flow("sop");
    let empty_vsdx = write_vsdx(&empty_doc).map_err(|e| format!("empty write_vsdx: {e}"))?;
    check_vsdx_properties("prop_vsdx(empty)", &empty_doc, &empty_vsdx)?;

    for trial in 0..20 {
        let flow = gen_valid_flow(rng, 4, 10);
        flow.check_invariants()?;
        let bytes = write_vsdx(&flow).map_err(|e| format!("trial {trial} write_vsdx: {e}"))?;
        check_vsdx_properties(&format!("prop_vsdx({trial})"), &flow, &bytes)?;
    }
    Ok(())
}

/// Historical Bug H13 (`7d00cf6`, `9851c37`, `f1d8393`, `1fa1349`) + Counterexample I-13:
/// Lossless round-trip across `.json`, `.drawio`, and `.vsdx` (including `new_flow("sop")` with
/// empty header fields) plus well-formed `.svg` output.
pub(crate) fn prop_roundtrip_json_drawio_vsdx_svg(rng: &mut Rng) -> Result<(), String> {
    let mut cases: Vec<(String, Flow)> = vec![("new_flow".to_owned(), new_flow("sop"))];
    for trial in 0..20 {
        cases.push((format!("rand-{trial}"), gen_valid_flow(rng, 4, 10)));
    }

    for (label, flow) in cases {
        flow.check_invariants()?;

        // JSON round-trip
        let json = write_flow_json(&flow).map_err(|e| format!("{label} write_json: {e}"))?;
        let from_json = parse_flow_json(&json).map_err(|e| format!("{label} parse_json: {e}"))?;
        check(
            from_json == flow,
            format!("{label}: JSON round-trip mismatch"),
        )?;

        // .drawio round-trip
        let drawio_xml = write_drawio(&flow);
        parse_xml_strict(&format!("{label}.drawio"), &drawio_xml)?;
        let from_drawio = load_flow_bytes(drawio_xml.as_bytes())
            .map_err(|e| format!("{label} load_drawio: {e}"))?;
        from_drawio.check_invariants()?;
        check(
            from_drawio == flow,
            format!(
                "{label}: .drawio round-trip mismatch:\nexpected: {flow:?}\nactual:   {from_drawio:?}"
            ),
        )?;

        // .vsdx round-trip
        let vsdx_bytes = write_vsdx(&flow).map_err(|e| format!("{label} write_vsdx: {e}"))?;
        let from_vsdx =
            load_flow_bytes(&vsdx_bytes).map_err(|e| format!("{label} load_vsdx: {e}"))?;
        from_vsdx.check_invariants()?;
        check(
            from_vsdx == flow,
            format!(
                "{label}: .vsdx round-trip mismatch:\nexpected: {flow:?}\nactual:   {from_vsdx:?}"
            ),
        )?;

        // .svg well-formed XML
        let svg_xml = write_svg(&flow);
        parse_xml_strict(&format!("{label}.svg"), &svg_xml)?;
        check(
            svg_xml.starts_with("<svg ") && svg_xml.trim_end().ends_with("</svg>"),
            format!("{label}: invalid SVG envelope"),
        )?;
    }
    Ok(())
}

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

/// Property check for multi-page print splitting, Off-Page Connector pairing, SVG pages, and
/// multi-page PDF 1.4 export.
pub(crate) fn prop_pagination_and_multipage_exports(rng: &mut Rng) -> Result<(), String> {
    check(
        off_page_tag(0) == "A" && off_page_tag(25) == "Z" && off_page_tag(26) == "AA",
        "off_page_tag sequence mismatch",
    )?;

    for trial in 0..25 {
        // Build a wide multi-page flowchart spanning 8..=15 columns with forward and rework lines.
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
        // Connect forward chain plus a cross-page backward rework edge.
        for pair in step_ids.windows(2) {
            let (next, _) = add_line(&flow, End::auto(&pair[0]), End::auto(&pair[1]));
            flow = next;
        }
        if step_ids.len() >= 6 {
            let (next, _) = add_line(
                &flow,
                End::auto(&step_ids[step_ids.len() - 2]),
                End::auto(&step_ids[1]),
            );
            flow = next;
        }
        flow.check_invariants()?;

        let max_cols = 4u16;
        let pages = split_flow_pages(&flow, max_cols);
        let breaks = page_break_columns(&flow, max_cols);
        check(
            pages.len() >= 2 && breaks.len() + 1 == pages.len(),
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

        // Verify SVG pages are valid XML containing off-page tags and page labels.
        let svgs = write_svg_pages(&flow, max_cols);
        check(
            svgs.len() == pages.len(),
            format!("trial {trial}: SVG page count mismatch"),
        )?;
        for (page, svg) in pages.iter().zip(svgs.iter()) {
            parse_xml_strict(&format!("trial-{trial}-page-{}", page.page_number), svg)?;
            for opc in &page.off_page_connectors {
                check(
                    svg.contains(&format!("p. {}", opc.remote_page)),
                    format!(
                        "trial {trial}: SVG page missing remote caption p. {}",
                        opc.remote_page
                    ),
                )?;
            }
        }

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

    // Reject path-traversal or empty draft IDs.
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

    let listed = store
        .list_drafts()
        .map_err(|e| format!("list_drafts failed: {e}"))?;
    check(
        listed.len() == 2
            && listed[0].id == "draft-2"
            && listed[1].id == "draft-1"
            && DraftStore::next_draft_id(&listed) == "draft-3",
        format!("unexpected draft listing or next_draft_id: {listed:?}"),
    )?;

    store
        .delete_draft("draft-1")
        .map_err(|e| format!("delete_draft failed: {e}"))?;
    let after_del = store
        .list_drafts()
        .map_err(|e| format!("list_drafts after delete failed: {e}"))?;
    check(
        after_del.len() == 1 && after_del[0].id == "draft-2",
        "delete_draft did not remove draft-1 cleanly",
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
    for (label, logo_opt) in [
        ("custom-png", Some(imported)),
        ("hidden", Some(FlowLogo::Hidden)),
    ] {
        let with_logo = set_logo(&sample, logo_opt);
        with_logo.check_invariants()?;

        // JSON round-trip
        let json = write_flow_json(&with_logo).map_err(|e| format!("{label} json: {e}"))?;
        let from_json = parse_flow_json(&json).map_err(|e| format!("{label} parse json: {e}"))?;
        check(from_json == with_logo, format!("{label}: JSON mismatch"))?;

        // draw.io round-trip
        let drawio = write_drawio(&with_logo);
        parse_xml_strict(&format!("{label}.drawio"), &drawio)?;
        let from_drawio =
            load_flow_bytes(drawio.as_bytes()).map_err(|e| format!("{label} load drawio: {e}"))?;
        check(
            from_drawio == with_logo,
            format!("{label}: draw.io round-trip mismatch"),
        )?;

        // VSDX round-trip
        let vsdx = write_vsdx(&with_logo).map_err(|e| format!("{label} write vsdx: {e}"))?;
        let from_vsdx = load_flow_bytes(&vsdx).map_err(|e| format!("{label} load vsdx: {e}"))?;
        check(
            from_vsdx == with_logo,
            format!("{label}: VSDX round-trip mismatch"),
        )?;

        // SVG + PNG rasterization
        let svg = write_svg(&with_logo);
        parse_xml_strict(&format!("{label}.svg"), &svg)?;
        if matches!(with_logo.logo, Some(FlowLogo::Png { .. })) {
            check(
                svg.contains("data:image/png;base64,"),
                "SVG missing embedded custom PNG logo",
            )?;
        }
        let png = write_png(&with_logo).map_err(|e| format!("{label} write_png: {e}"))?;
        check(
            png.starts_with(b"\x89PNG\r\n\x1a\n") && png.len() > 2048,
            format!("{label}: invalid PNG output"),
        )?;
    }
    Ok(())
}
