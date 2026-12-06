//! Generative export and round-trip property tests for `.vsdx`, `.drawio`, and `.svg`
//! covering historical bugs `2b9bacc`, `b642009`, `95ce455`, `7d00cf6`, and `1fa1349`.

use std::collections::HashSet;
use std::io::{Cursor, Read as _};
use std::path::Path;

use flow_core::{
    DocumentStyle, End, Flow, LayoutSpacing, Point, Rect, Side, TextStylePatch,
    apply_text_style_to_items, apply_text_style_to_lane, document_box_rect,
    document_stack_back_rect, drag_path_segment, frame_of, has_manual_routing, layout_flow,
    load_flow_bytes, new_flow, reconnect_line, reset_layout_spacing, reset_line_routing,
    reset_line_via, sample_flow, set_layout_spacing, set_line_sides, set_line_via, write_drawio,
    write_svg, write_vsdx,
};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use zip::ZipArchive;

use crate::properties::{Rng, gen_valid_flow};
use crate::{check, is_orthogonal};

pub(crate) fn parse_xml_strict(label: &str, xml: &str) -> Result<(), String> {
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
    let mut dynamic_connect_count = 0usize;
    let mut point_connect_count = 0usize;
    let mut step_shape_count = 0usize;
    let mut step_conn_row_counts: Vec<usize> = Vec::new();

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
            let bound_dividers = content
                .matches(r#"N="BeginY""#)
                .count()
                .min(content.matches("!PinY-Sheet.").count() / 2);
            check(
                bound_dividers >= lane_dividers,
                format!(
                    "{label}: expected all {lane_dividers} lane-divider shapes to bind BeginY/EndY via GUARD formula to their Swimlane (found {bound_dividers})"
                ),
            )?;
            if let (Some(last_conn), Some(first_step)) = (
                content.rfind(r#"N="LineId""#),
                content.find(r#"N="StepId""#),
            ) {
                check(
                    last_conn < first_step,
                    format!("{label}: VSDX connector emitted after step (z-order violation)"),
                )?;
            }

            let mut reader = Reader::from_str(&content);
            let mut in_property_section = false;
            let mut in_connection_section = false;
            let mut in_cff_container = false;
            let mut shape_depth = 0usize;
            let mut shape_is_step = false;
            let mut shape_conn_rows = 0usize;
            loop {
                match reader.read_event() {
                    Ok(Event::Eof) => break,
                    Ok(Event::Start(e)) => {
                        let tag = e.name();
                        if tag.as_ref() == b"Shape" {
                            shape_depth += 1;
                            if shape_depth == 1 {
                                shape_is_step = false;
                                shape_conn_rows = 0;
                                in_cff_container = e.attributes().flatten().any(|a| {
                                    a.key.as_ref() == b"NameU"
                                        && a.normalized_value(XmlVersion::Implicit1_0)
                                            .is_ok_and(|v| v == "CFF Container")
                                });
                            }
                        } else if tag.as_ref() == b"Section" {
                            for attr in e.attributes().flatten() {
                                if attr.key.as_ref() == b"N"
                                    && let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0)
                                {
                                    if v == "Property" {
                                        in_property_section = true;
                                    } else if v == "Connection" {
                                        in_connection_section = true;
                                    }
                                }
                            }
                        } else if tag.as_ref() == b"Row" {
                            if in_property_section
                                && shape_depth == 1
                                && e.attributes().flatten().any(|a| {
                                    a.key.as_ref() == b"N"
                                        && a.normalized_value(XmlVersion::Implicit1_0)
                                            .is_ok_and(|v| v == "StepId")
                                })
                            {
                                shape_is_step = true;
                            } else if in_connection_section && shape_depth == 1 {
                                shape_conn_rows += 1;
                            }
                        } else if tag.as_ref() == b"Connect" {
                            connect_count += 1;
                        }
                    }
                    Ok(Event::Empty(e)) => {
                        let tag = e.name();
                        if tag.as_ref() == b"Connect" {
                            connect_count += 1;
                            let mut to_cell = None;
                            let mut to_part = None;
                            for attr in e.attributes().flatten() {
                                if let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0) {
                                    if attr.key.as_ref() == b"ToCell" {
                                        to_cell = Some(v.into_owned());
                                    } else if attr.key.as_ref() == b"ToPart" {
                                        to_part = Some(v.into_owned());
                                    }
                                }
                            }
                            if to_cell.as_deref() == Some("PinX") && to_part.as_deref() == Some("3")
                            {
                                dynamic_connect_count += 1;
                            } else if to_cell
                                .as_deref()
                                .is_some_and(|c| c.starts_with("Connections.X"))
                                && to_part
                                    .as_deref()
                                    .and_then(|p| p.parse::<usize>().ok())
                                    .is_some_and(|p| (100..=103).contains(&p))
                            {
                                point_connect_count += 1;
                            }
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
                            in_connection_section = false;
                        } else if tag.as_ref() == b"Shape" {
                            if shape_depth == 1 {
                                if shape_is_step {
                                    step_shape_count += 1;
                                    step_conn_row_counts.push(shape_conn_rows);
                                }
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
    check(
        step_shape_count == flow.steps.len() && step_conn_row_counts.iter().all(|&rows| rows == 4),
        format!(
            "{label}: expected all {} step shapes to have 4 Connection points, got {step_conn_row_counts:?}",
            flow.steps.len()
        ),
    )?;
    let expected_dynamic: usize = flow
        .lines
        .iter()
        .map(|l| {
            usize::from(l.via.is_empty() && l.from.side.is_none())
                + usize::from(l.via.is_empty() && l.to.side.is_none())
        })
        .sum();
    let expected_point = flow.lines.len() * 2 - expected_dynamic;
    check(
        dynamic_connect_count == expected_dynamic && point_connect_count == expected_point,
        format!(
            "{label}: glue mismatch dynamic={dynamic_connect_count} (exp {expected_dynamic}) point={point_connect_count} (exp {expected_point})"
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
/// Lossless round-trip across `.drawio` and `.vsdx` (including `new_flow("sop")` with
/// empty header fields) plus well-formed `.svg` output.
pub(crate) fn prop_roundtrip_drawio_vsdx_svg(rng: &mut Rng) -> Result<(), String> {
    let mut cases: Vec<(String, Flow)> = vec![("new_flow".to_owned(), new_flow("sop"))];
    for trial in 0..20 {
        cases.push((format!("rand-{trial}"), gen_valid_flow(rng, 4, 10)));
    }

    for (label, flow) in cases {
        flow.check_invariants()?;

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

fn seg_intersects_rect_interior(a: Point, b: Point, rect: Rect) -> bool {
    let min_x = a.x.min(b.x);
    let max_x = a.x.max(b.x);
    let min_y = a.y.min(b.y);
    let max_y = a.y.max(b.y);
    if (a.y - b.y).abs() < 0.5 {
        a.y > rect.y + 1.0
            && a.y < rect.bottom() - 1.0
            && max_x > rect.x + 1.0
            && min_x < rect.right() - 1.0
    } else if (a.x - b.x).abs() < 0.5 {
        a.x > rect.x + 1.0
            && a.x < rect.right() - 1.0
            && max_y > rect.y + 1.0
            && min_y < rect.bottom() - 1.0
    } else {
        true
    }
}

/// Verify document callouts act as auto-routing obstacles and Visio-style manual segment
/// dragging preserves orthogonality and round-trips losslessly across `.drawio` and `.vsdx`.
pub(crate) fn prop_manual_connector_routing_and_doc_obstacles() -> Result<(), String> {
    let sample = sample_flow();
    let layout = layout_flow(&sample);

    // 1. Auto-routed connectors on `sample_flow()` must not slice through any Document callout.
    let mut doc_rects = Vec::new();
    for step in &sample.steps {
        if step.kind.allows_document()
            && step.document.is_some()
            && let Some(rect) = layout.step_rect(&step.id)
        {
            doc_rects.push(document_box_rect(rect, step.document.as_deref()));
            if step.document_style == DocumentStyle::Multiple {
                doc_rects.push(document_stack_back_rect(rect, step.document.as_deref()));
            }
        }
    }
    check(
        !doc_rects.is_empty(),
        "sample_flow expected at least one document callout",
    )?;
    for (idx, path) in layout.line_paths.iter().enumerate() {
        check(
            is_orthogonal(path),
            format!("sample line {idx} path is not orthogonal"),
        )?;
        for pair in path.windows(2) {
            for &doc_rect in &doc_rects {
                check(
                    !seg_intersects_rect_interior(pair[0], pair[1], doc_rect),
                    format!(
                        "sample line {idx} segment {:?}->{:?} intersected document callout {doc_rect:?}",
                        pair[0], pair[1]
                    ),
                )?;
            }
        }
    }

    // 2. Drag segments on straight (`len == 2`), L-bend (`len == 3`), and multi-segment (`len >= 4`)
    // connectors and verify orthogonality + lossless `.drawio`/`.vsdx` round-trip.
    let mut dragged_flow = sample.clone();
    let mut exercised_count = 0usize;
    for (idx, line) in sample.lines.iter().enumerate() {
        let path = &layout.line_paths[idx];
        let (from_side, to_side) = layout.resolved_ends[idx];
        let seg_idx = usize::from(path.len() >= 4);
        if seg_idx + 1 >= path.len() {
            continue;
        }
        let a = path[seg_idx];
        let b = path[seg_idx + 1];
        let horizontal = (a.y - b.y).abs() <= (a.x - b.x).abs();
        let target = if horizontal {
            Point::new(f64::midpoint(a.x, b.x), a.y + 32.0)
        } else {
            Point::new(a.x + 28.0, f64::midpoint(a.y, b.y))
        };
        let via = drag_path_segment(path, from_side, to_side, seg_idx, target);
        check(
            !via.is_empty(),
            format!("drag_path_segment on line {} produced empty via", line.id),
        )?;
        dragged_flow = set_line_via(&dragged_flow, &line.id, via);
        exercised_count += 1;
        if exercised_count >= 3 {
            break;
        }
    }
    check(exercised_count >= 3, "expected >= 3 dragged sample lines")?;
    dragged_flow.check_invariants()?;

    let dragged_layout = layout_flow(&dragged_flow);
    for (idx, path) in dragged_layout.line_paths.iter().enumerate() {
        check(
            is_orthogonal(path),
            format!("manually dragged line {idx} path is not orthogonal: {path:?}"),
        )?;
    }

    // Lossless round-trip of `Line::via` across `.drawio` and `.vsdx`.
    let drawio_xml = write_drawio(&dragged_flow);
    parse_xml_strict("via.drawio", &drawio_xml)?;
    let from_drawio =
        load_flow_bytes(drawio_xml.as_bytes()).map_err(|e| format!("via load drawio: {e}"))?;
    check(
        from_drawio == dragged_flow,
        "Line::via .drawio round-trip mismatch",
    )?;

    let vsdx_bytes = write_vsdx(&dragged_flow).map_err(|e| format!("via write vsdx: {e}"))?;
    check_vsdx_properties("via.vsdx", &dragged_flow, &vsdx_bytes)?;
    let from_vsdx = load_flow_bytes(&vsdx_bytes).map_err(|e| format!("via load vsdx: {e}"))?;
    check(
        from_vsdx == dragged_flow,
        "Line::via .vsdx round-trip mismatch",
    )?;

    // Reset & reconnect semantics clear manual `via` cleanly.
    let first_id = dragged_flow.lines[0].id.clone();
    check(
        has_manual_routing(&dragged_flow.lines[0]),
        "dragged line should report has_manual_routing",
    )?;
    let after_reset_via = reset_line_via(&dragged_flow, &first_id);
    check(
        after_reset_via.lines[0].via.is_empty(),
        "reset_line_via did not clear manual waypoints",
    )?;
    let with_side = set_line_sides(&dragged_flow, &first_id, Some(Side::Top), None);
    check(
        with_side.lines[0].via.is_empty() && with_side.lines[0].from.side == Some(Side::Top),
        "set_line_sides did not clear via and set side",
    )?;
    let after_reset_all = reset_line_routing(&with_side, &first_id);
    check(
        !has_manual_routing(&after_reset_all.lines[0]),
        "reset_line_routing did not clear both sides and via",
    )?;
    let reconnected = reconnect_line(
        &dragged_flow,
        &first_id,
        End::with_side(&dragged_flow.lines[0].from.step, Side::Right),
        End::auto(&dragged_flow.lines[0].to.step),
    );
    check(
        reconnected.lines[0].via.is_empty() && reconnected.lines[0].from.side == Some(Side::Right),
        "reconnect_line did not preserve static/dynamic ends and clear via",
    )?;

    // 3. Batch single/multi-select and swimlane typography (Font, Size, StepSize, Bold, Reset)
    // round-trips losslessly across `.drawio` and `.vsdx`.
    let batch_ids = HashSet::from([
        sample.steps[1].id.clone(),
        sample.steps[2].id.clone(),
        sample.lines[0].id.clone(),
    ]);
    let mut styled = apply_text_style_to_items(
        &sample,
        &batch_ids,
        &TextStylePatch::Font(Some("Calibri".to_owned())),
    );
    styled = apply_text_style_to_items(&styled, &batch_ids, &TextStylePatch::Size(Some(14)));
    styled = apply_text_style_to_items(&styled, &batch_ids, &TextStylePatch::StepSize(2));
    styled = apply_text_style_to_items(&styled, &batch_ids, &TextStylePatch::Bold(Some(true)));
    styled = apply_text_style_to_lane(
        &styled,
        &sample.lanes[0].id,
        &TextStylePatch::Font(Some("Georgia".to_owned())),
    );
    styled = apply_text_style_to_lane(
        &styled,
        &sample.lanes[0].id,
        &TextStylePatch::Size(Some(13)),
    );
    styled = apply_text_style_to_lane(
        &styled,
        &sample.lanes[0].id,
        &TextStylePatch::Bold(Some(false)),
    );
    styled.check_invariants()?;
    check(
        styled.steps[1].effective_font() == "Calibri"
            && styled.steps[1].effective_font_size() == 16.0
            && styled.steps[1].effective_bold()
            && styled.lines[0].effective_font() == "Calibri"
            && styled.lanes[0].effective_font() == "Georgia"
            && !styled.lanes[0].effective_bold(),
        "batch typography patch did not apply to multi-selected items and swimlane",
    )?;

    let styled_drawio = write_drawio(&styled);
    parse_xml_strict("styled.drawio", &styled_drawio)?;
    check(
        load_flow_bytes(styled_drawio.as_bytes()).map_err(|e| format!("styled drawio: {e}"))?
            == styled,
        "TextStyle .drawio round-trip mismatch",
    )?;
    let styled_vsdx = write_vsdx(&styled).map_err(|e| format!("styled vsdx: {e}"))?;
    check_vsdx_properties("styled.vsdx", &styled, &styled_vsdx)?;
    check(
        load_flow_bytes(&styled_vsdx).map_err(|e| format!("styled load vsdx: {e}"))? == styled,
        "TextStyle .vsdx round-trip mismatch",
    )?;
    let styled_svg = write_svg(&styled);
    parse_xml_strict("styled.svg", &styled_svg)?;
    check(
        styled_svg.contains("Calibri") && styled_svg.contains("Georgia"),
        "TextStyle SVG did not emit custom font families",
    )?;

    let reset_items = apply_text_style_to_items(&styled, &batch_ids, &TextStylePatch::Reset);
    check(
        reset_items.steps[1].style.is_default() && reset_items.lines[0].style.is_default(),
        "TextStylePatch::Reset did not clear item overrides",
    )?;

    // 3b. Arbitrary system font family names (spaces, quotes, XML entities, `;`, `=`, `%`)
    // sanitize control characters and round-trip losslessly across `.drawio`, `.vsdx`, and `.svg`.
    let exotic_font = "IBM Plex \"Sans\" & 'Co' <v=2; 100%>";
    let dirty_font = format!("  {exotic_font}\n\t ");
    let exotic_styled = apply_text_style_to_items(
        &sample,
        &HashSet::from([sample.steps[1].id.clone()]),
        &TextStylePatch::Font(Some(dirty_font)),
    );
    exotic_styled.check_invariants()?;
    check(
        exotic_styled.steps[1].style.font.as_deref() == Some(exotic_font),
        format!(
            "exotic font sanitization mismatch: {:?}",
            exotic_styled.steps[1].style.font
        ),
    )?;
    let exotic_drawio = write_drawio(&exotic_styled);
    parse_xml_strict("exotic-font.drawio", &exotic_drawio)?;
    check(
        load_flow_bytes(exotic_drawio.as_bytes()).map_err(|e| format!("exotic drawio: {e}"))?
            == exotic_styled,
        "exotic font family .drawio round-trip mismatch",
    )?;
    let exotic_vsdx = write_vsdx(&exotic_styled).map_err(|e| format!("exotic vsdx: {e}"))?;
    check(
        load_flow_bytes(&exotic_vsdx).map_err(|e| format!("exotic load vsdx: {e}"))?
            == exotic_styled,
        "exotic font family .vsdx round-trip mismatch",
    )?;
    let exotic_svg = write_svg(&exotic_styled);
    parse_xml_strict("exotic-font.svg", &exotic_svg)?;

    // 4. Custom horizontal and vertical margin spacing changes frame geometry and round-trips
    // losslessly across `.drawio` and `.vsdx`.
    let base_frame = frame_of(&sample);
    let compact = set_layout_spacing(
        &sample,
        LayoutSpacing {
            horizontal: Some(48),
            vertical: Some(32),
            ..LayoutSpacing::default()
        },
    );
    let spacious = set_layout_spacing(
        &sample,
        LayoutSpacing {
            horizontal: Some(120),
            vertical: Some(88),
            ..LayoutSpacing::default()
        },
    );
    compact.check_invariants()?;
    spacious.check_invariants()?;
    let compact_frame = frame_of(&compact);
    let spacious_frame = frame_of(&spacious);
    check(
        compact_frame.width < base_frame.width
            && compact_frame.height < base_frame.height
            && spacious_frame.width > base_frame.width
            && spacious_frame.height > base_frame.height,
        format!(
            "LayoutSpacing did not resize frame as expected: compact={compact_frame:?}, base={base_frame:?}, spacious={spacious_frame:?}"
        ),
    )?;
    let sp_drawio = write_drawio(&compact);
    parse_xml_strict("spacing.drawio", &sp_drawio)?;
    check(
        load_flow_bytes(sp_drawio.as_bytes()).map_err(|e| format!("spacing drawio: {e}"))?
            == compact,
        "LayoutSpacing .drawio round-trip mismatch",
    )?;
    let sp_vsdx = write_vsdx(&compact).map_err(|e| format!("spacing vsdx: {e}"))?;
    check_vsdx_properties("spacing.vsdx", &compact, &sp_vsdx)?;
    check(
        load_flow_bytes(&sp_vsdx).map_err(|e| format!("spacing load vsdx: {e}"))? == compact,
        "LayoutSpacing .vsdx round-trip mismatch",
    )?;
    let sp_reset = reset_layout_spacing(&compact);
    check(
        sp_reset.spacing.is_default() && frame_of(&sp_reset) == base_frame,
        "reset_layout_spacing did not restore default layout",
    )?;

    Ok(())
}
