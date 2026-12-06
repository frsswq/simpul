//! Generative regression property tests locking down every bug fixed across the project:
//! 1. Decision diamond vertex-midpoint anchor invariant (no false obstacle deflection to Top/Bottom).
//! 2. Logo box width flush with swimlane header column at every logo scale (`50%..=200%`).
//! 3. Off-Page Connector 1:1 parity across draw.io (rotated mxGraph entry/exit, tip ratio, fonts),
//!    Visio `.vsdx` (no duplicate XML sections, body-centered tag margins, fonts), and SVG.
//! 4. Native draw.io `childLayout=stackLayout` swimlane pool container + cross-lane step round-trip.
//! 5. Worst-case lane header / title wrapping bounds across ASCII, Unicode, and long compounds.
//! 6. Randomized multi-row/partial cross-lane + flexible `End::anchor` `.drawio`/`.vsdx` round-trip.

use std::collections::HashMap;
use std::io::{Cursor, Read as _};
use std::sync::Arc;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, End, FlowLogo, GridSlot, MAX_LOGO_SCALE_PCT, MIN_LOGO_SCALE_PCT,
    Point, Side, StepKind, add_lane, add_line, compute_header_metrics, end_point_step_at,
    fit_lane_header_lines, layout_flow, load_flow_bytes, logo_fit_rect_scaled,
    nearest_multi_lane_edge_anchor, new_flow, ordered_flow_rows, place_step,
    place_step_in_new_track, resolve_end_anchor_frac, sample_flow, set_field, set_label,
    set_line_anchors, set_line_sides, set_logo, set_logo_scale_pct, set_page_breaks,
    set_step_row_span, split_flow_pages, step_connection_ports, write_drawio, write_svg_pages,
    write_vsdx,
};
use quick_xml::Reader;
use quick_xml::events::Event;
use zip::ZipArchive;

use crate::properties::Rng;
use crate::{check, is_orthogonal};

/// Run every bug-regression property suite.
pub(crate) fn run_regression_properties(rng: &mut Rng) -> Result<(), String> {
    prop_decision_anchors_always_vertex_midpoints(rng)?;
    prop_logo_box_flush_with_lane_header_at_all_scales(rng)?;
    prop_off_page_marker_parity_drawio_vsdx_svg(rng)?;
    prop_drawio_swimlane_stack_pool_and_roundtrip(rng)?;
    prop_lane_header_and_title_wrap_bounds(rng)?;
    prop_flexible_anchor_and_row_span_roundtrip_fuzz(rng)?;
    Ok(())
}

/// Regression: non-midpoint anchors on `StepKind::Decision` sat inside the bounding box and made
/// `stub_hits_obstacle` falsely reject `Side::Left`/`Side::Right`, deflecting arrows to `Side::Top`.
fn prop_decision_anchors_always_vertex_midpoints(rng: &mut Rng) -> Result<(), String> {
    let anchors: [Option<u16>; 7] = [
        None,
        Some(0),
        Some(120),
        Some(250),
        Some(500),
        Some(780),
        Some(1000),
    ];

    for trial in 0..32 {
        let mut flow = new_flow("Decision Anchor Regression");
        flow = add_lane(&flow, "Lane 2");
        let l0 = flow.lanes[0].id.clone();
        let l1 = flow.lanes[1].id.clone();
        let (f1, dec_opt) = place_step(&flow, StepKind::Decision, GridSlot::new(l0.clone(), 0, 0));
        let dec_id = dec_opt.ok_or_else(|| "failed to place decision".to_owned())?;
        let (f2, proc_opt) = place_step(&f1, StepKind::Process, GridSlot::new(l0.clone(), 0, 1));
        let proc_id = proc_opt.ok_or_else(|| "failed to place process".to_owned())?;
        let (mut cur, _) = place_step_in_new_track(&f2, StepKind::Process, &l0, 1, 2);

        if rng.bool() {
            cur = if rng.bool() {
                set_step_row_span(&cur, &proc_id, &l0, 0, &l1, 0)
            } else {
                set_step_row_span(&cur, &proc_id, &l0, 0, &l0, 1)
            };
        }
        let target_anchor = *rng.pick(&anchors);
        let dec_anchor = *rng.pick(&anchors);
        let side_from = if rng.bool() { Side::Right } else { Side::Left };
        let side_to = if side_from == Side::Right {
            Side::Left
        } else {
            Side::Right
        };
        let (src, dst, src_a, dst_a) = if side_from == Side::Right {
            (dec_id.as_str(), proc_id.as_str(), dec_anchor, target_anchor)
        } else {
            (proc_id.as_str(), dec_id.as_str(), target_anchor, dec_anchor)
        };
        let (c1, line_opt) = add_line(
            &cur,
            End::with_side_and_anchor(src, side_from, src_a),
            End::with_side_and_anchor(dst, side_to, dst_a),
        );
        let line_id = line_opt.ok_or_else(|| "failed to add line".to_owned())?;
        cur = set_line_sides(&c1, &line_id, Some(side_from), Some(side_to));
        cur.check_invariants()?;

        let layout = layout_flow(&cur);
        let dec_step = cur
            .steps
            .iter()
            .find(|s| s.id == dec_id)
            .ok_or_else(|| "missing decision step".to_owned())?;
        let proc_step = cur
            .steps
            .iter()
            .find(|s| s.id == proc_id)
            .ok_or_else(|| "missing process step".to_owned())?;
        let dec_rect = layout
            .step_rect(&dec_id)
            .ok_or_else(|| "missing decision rect".to_owned())?;
        let proc_rect = layout
            .step_rect(&proc_id)
            .ok_or_else(|| "missing process rect".to_owned())?;

        for side in Side::ALL {
            for &raw_anchor in &anchors {
                let frac = resolve_end_anchor_frac(
                    dec_step,
                    dec_rect,
                    side,
                    raw_anchor,
                    Some(proc_step),
                    Some(proc_rect),
                );
                check(
                    (frac - 0.5).abs() < 1e-6,
                    format!("trial {trial}: Decision frac on {side:?} was {frac}, expected 0.5"),
                )?;
                let pt = end_point_step_at(dec_step.kind, dec_rect, side, frac);
                let expected = match side {
                    Side::Top => Point::new(dec_rect.center().x, dec_rect.y),
                    Side::Bottom => Point::new(dec_rect.center().x, dec_rect.bottom()),
                    Side::Left => Point::new(dec_rect.x, dec_rect.center().y),
                    Side::Right => Point::new(dec_rect.right(), dec_rect.center().y),
                };
                check(
                    (pt.x - expected.x).abs() < 1e-6 && (pt.y - expected.y).abs() < 1e-6,
                    format!("trial {trial}: Decision port {pt:?} != vertex {expected:?}"),
                )?;
            }
        }
        let ports = step_connection_ports(&cur, &layout, dec_step);
        check(
            ports.len() == 4 && ports.iter().all(|p| p.anchor.is_none()),
            format!("trial {trial}: Decision exposed non-vertex ports"),
        )?;

        let path = layout
            .line_paths
            .first()
            .ok_or_else(|| "missing routed line path".to_owned())?;
        check(
            is_orthogonal(path),
            format!("trial {trial}: Decision line path not orthogonal"),
        )?;
        let dec_endpoint = if side_from == Side::Right {
            path.first()
        } else {
            path.last()
        }
        .ok_or_else(|| "empty path".to_owned())?;
        check(
            (dec_endpoint.x - dec_rect.right()).abs() < 1.0
                && (dec_endpoint.y - dec_rect.center().y).abs() < 1.0,
            format!("trial {trial}: Decision endpoint {dec_endpoint:?} deflected off Right vertex"),
        )?;
    }
    Ok(())
}

/// Regression: resizing the logo previously widened `frame.logo.width` past `lane.header.width`,
/// violating the vertical divider alignment between Logo/Title and Swimlane Header/Body.
fn prop_logo_box_flush_with_lane_header_at_all_scales(rng: &mut Rng) -> Result<(), String> {
    const TINY_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let base = set_logo(
        &sample_flow(),
        Some(FlowLogo::Png {
            width: 320,
            height: 120,
            data_base64: Arc::from(TINY_PNG_B64),
        }),
    );

    let mut scale = MIN_LOGO_SCALE_PCT;
    while scale <= MAX_LOGO_SCALE_PCT {
        let mut flow = set_logo_scale_pct(&base, Some(scale));
        if rng.bool() {
            flow = set_field(
                &flow,
                "title",
                "Long Enterprise Standard Operating Procedure Title Wrapping Across Two Lines"
                    .to_owned(),
            );
        }
        let layout = layout_flow(&flow);
        let logo_right = layout.frame.logo.right();
        for lane in &layout.frame.lanes {
            check(
                (lane.header.right() - logo_right).abs() < 1e-6,
                format!("scale {scale}%: logo right {logo_right} != lane header right"),
            )?;
        }

        for (img_w, img_h) in [(64.0, 64.0), (400.0, 80.0), (80.0, 320.0), (320.0, 120.0)] {
            let fitted =
                logo_fit_rect_scaled(layout.frame.logo, img_w, img_h, f64::from(scale) / 100.0);
            check(
                fitted.x >= layout.frame.logo.x - 1e-6
                    && fitted.y >= layout.frame.logo.y - 1e-6
                    && fitted.right() <= layout.frame.logo.right() + 1e-6
                    && fitted.bottom() <= layout.frame.logo.bottom() + 1e-6,
                format!("scale {scale}% aspect {img_w}x{img_h}: logo overflows frame.logo"),
            )?;
        }

        if matches!(scale, 50 | 100 | 140 | 200) {
            let xml = write_drawio(&flow);
            let logo_w = find_drawio_cell_geom(&xml, "simpulRole=logo;")?
                .ok_or_else(|| format!("scale {scale}%: missing logo cell in draw.io"))?
                .2;
            let expected_w = layout.frame.logo.width;
            check(
                (logo_w - expected_w).abs() < 0.5,
                format!("scale {scale}%: draw.io logo width {logo_w} != {expected_w}"),
            )?;

            let vsdx = write_vsdx(&flow).map_err(|e| format!("scale {scale}% write_vsdx: {e}"))?;
            let page_xml = read_zip_text(&vsdx, "visio/pages/page1.xml")?;
            let vsdx_logo_w_in = find_vsdx_shape_cell_by_role(&page_xml, "logo", "Width")?
                .ok_or_else(|| format!("scale {scale}%: missing SimpulRole=logo Width in VSDX"))?;
            check(
                (vsdx_logo_w_in - expected_w / 96.0).abs() < 0.01,
                format!("scale {scale}%: VSDX LogoBox width {vsdx_logo_w_in}in drifted"),
            )?;
        }
        scale = scale.saturating_add(15);
    }
    Ok(())
}

/// Regression: draw.io rotated `shape=offPageConnector` (`direction=north`/`south`) previously
/// passed unrotated `entryX`/`exitX`, making arrows stab through `p. N` into the bottom edge or
/// exit out the top, with wrong `size=0.5`, huge `fontSize=14`, and italic `fontStyle=2`; Visio
/// `write_pentagon_shape` emitted duplicate `Character`/`Paragraph`/`TextBlock` sections.
fn prop_off_page_marker_parity_drawio_vsdx_svg(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..8 {
        let flow = sample_flow();
        let l0 = flow.lanes[0].id.clone();
        let l1 = flow.lanes[1].id.clone();
        let (f1, src_opt) = place_step_in_new_track(&flow, StepKind::Process, &l1, 1, 1);
        let extra_src = src_opt.ok_or_else(|| "failed to place extra_src".to_owned())?;
        let (f2, dst_opt) = place_step_in_new_track(&f1, StepKind::Process, &l1, 1, 4);
        let extra_dst = dst_opt.ok_or_else(|| "failed to place extra_dst".to_owned())?;
        let (f3, line_opt) = add_line(
            &f2,
            End::with_side(extra_src.as_str(), Side::Right),
            End::with_side(extra_dst.as_str(), Side::Left),
        );
        let mut cur = match line_opt {
            Some(lid) => set_label(&f3, &lid, Some("Sync".to_owned())),
            None => f3,
        };
        if rng.bool() {
            let (f4, dst2_opt) = place_step_in_new_track(&cur, StepKind::Process, &l0, 1, 4);
            if let Some(extra_dst2) = dst2_opt {
                cur = add_line(
                    &f4,
                    End::with_side(extra_src.as_str(), Side::Right),
                    End::with_side(extra_dst2.as_str(), Side::Left),
                )
                .0;
            }
        }
        let split_col = if trial % 2 == 0 { 3 } else { 2 };
        cur = set_page_breaks(&cur, vec![split_col]);
        cur.check_invariants()?;

        let pages = split_flow_pages(&cur, DEFAULT_MAX_COLS_PER_PAGE);
        check(
            pages.len() >= 2,
            format!("trial {trial}: expected >= 2 pages"),
        )?;

        let drawio_xml = write_drawio(&cur);
        verify_drawio_opc_geometry_and_styles(&drawio_xml, trial)?;

        let vsdx = write_vsdx(&cur).map_err(|e| format!("trial {trial} write_vsdx: {e}"))?;
        verify_vsdx_opc_xml_parity(&vsdx, pages.len(), trial)?;

        let svgs = write_svg_pages(&cur, DEFAULT_MAX_COLS_PER_PAGE);
        check(
            svgs.len() == pages.len(),
            format!("trial {trial}: svg page count mismatch"),
        )?;
        for (page, svg) in pages.iter().zip(svgs.iter()) {
            for opc in &page.off_page_connectors {
                let cap = format!("p. {}", opc.remote_page);
                check(
                    svg.contains(&opc.tag) && svg.contains(&cap),
                    format!("trial {trial}: SVG missing '{}' or '{cap}'", opc.tag),
                )?;
            }
        }
    }
    Ok(())
}

fn mxgraph_visual_anchor(direction: &str, lx: f64, ly: f64) -> (f64, f64) {
    match direction {
        "north" => (ly, 1.0 - lx),
        "south" => (1.0 - ly, lx),
        "west" => (1.0 - lx, 1.0 - ly),
        _ => (lx, ly),
    }
}

fn verify_drawio_opc_geometry_and_styles(xml: &str, trial: usize) -> Result<(), String> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut opc_dirs: HashMap<String, String> = HashMap::new();
    let mut edges: Vec<(String, String, String)> = Vec::new();
    let mut opc_count = 0usize;
    let mut ref_count = 0usize;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(elem) | Event::Empty(elem)) if elem.name().as_ref() == b"mxCell" => {
                let (mut id, mut style, mut source, mut target) =
                    (String::new(), String::new(), String::new(), String::new());
                for attr in elem.attributes().flatten() {
                    let val = String::from_utf8_lossy(&attr.value).into_owned();
                    match attr.key.as_ref() {
                        b"id" => id = val,
                        b"style" => style = val,
                        b"source" => source = val,
                        b"target" => target = val,
                        _ => {}
                    }
                }
                if style.contains("simpulRole=off-page-connector;") {
                    opc_count += 1;
                    let tip_size: f64 = parse_style_key(&style, "size")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(-1.0);
                    check(
                        (tip_size - 11.0 / 34.0).abs() < 0.01
                            && style.contains("fontSize=10;")
                            && style.contains("fontStyle=1;"),
                        format!("trial {trial}: opc '{id}' style drifted: {style}"),
                    )?;
                    let dir = parse_style_key(&style, "direction")
                        .ok_or_else(|| format!("trial {trial}: opc '{id}' missing direction"))?;
                    check(
                        dir == "north" || dir == "south",
                        format!("trial {trial}: opc '{id}' unexpected direction '{dir}'"),
                    )?;
                    opc_dirs.insert(id, dir.to_owned());
                } else if style.contains("simpulRole=off-page-ref;") {
                    ref_count += 1;
                    check(
                        style.contains("fontStyle=0;")
                            && !style.contains("fontStyle=2;")
                            && style.contains("fontSize=8.5;"),
                        format!("trial {trial}: opc-ref '{id}' must be non-italic 8.5px: {style}"),
                    )?;
                } else if style.contains("simpulRole=off-page-edge;") {
                    edges.push((source, target, style));
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(format!("trial {trial}: parse draw.io XML failed: {err}")),
        }
        buf.clear();
    }

    check(
        opc_count >= 2 && ref_count == opc_count && edges.len() == opc_count,
        format!("trial {trial}: OPC count mismatch"),
    )?;

    for (src, tgt, style) in edges {
        for (cell_id, x_key, y_key) in [(&tgt, "entryX", "entryY"), (&src, "exitX", "exitY")] {
            if let Some(dir) = opc_dirs.get(cell_id) {
                let ax: f64 = parse_style_key(&style, x_key)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("trial {trial}: missing {x_key}"))?;
                let ay: f64 = parse_style_key(&style, y_key)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("trial {trial}: missing {y_key}"))?;
                let (vx, vy) = mxgraph_visual_anchor(dir, ax, ay);
                check(
                    (vy - 0.5).abs() < 1e-3 && (vx.abs() < 1e-3 || (vx - 1.0).abs() < 1e-3),
                    format!(
                        "trial {trial}: OPC '{cell_id}' (dir={dir}) rotated ({ax},{ay}) -> visual ({vx},{vy}), not Left/Right"
                    ),
                )?;
            }
        }
    }
    Ok(())
}

fn verify_vsdx_opc_xml_parity(vsdx: &[u8], split_pages: usize, trial: usize) -> Result<(), String> {
    let mut total_opcs = 0usize;
    for page_num in 2..=(split_pages + 1) {
        let part = format!("visio/pages/page{page_num}.xml");
        let xml = read_zip_text(vsdx, &part)?;
        let mut cursor = xml.as_str();
        while let Some(start) = cursor.find("NameU=\"Off-page reference\"") {
            let after = &cursor[start..];
            let end = after
                .find("</Shape>")
                .ok_or_else(|| format!("trial {trial}: unclosed Off-page reference Shape"))?;
            let shape_xml = &after[..end];
            total_opcs += 1;
            let size_in = extract_cell_float(shape_xml, "Size")
                .ok_or_else(|| format!("trial {trial} {part}: missing Size cell"))?;
            check(
                shape_xml.matches("N=\"Character\"").count() == 1
                    && shape_xml.matches("N=\"Paragraph\"").count() == 1
                    && shape_xml.matches("N=\"LeftMargin\"").count() == 1
                    && shape_xml.matches("N=\"RightMargin\"").count() == 1
                    && (size_in - 10.0 / 96.0).abs() < 0.002,
                format!(
                    "trial {trial} {part}: Visio OPC parity mismatch (chars={}, paras={}, size_in={size_in})",
                    shape_xml.matches("N=\"Character\"").count(),
                    shape_xml.matches("N=\"Paragraph\"").count()
                ),
            )?;
            cursor = &after[end + 8..];
        }
    }
    check(
        total_opcs >= 2,
        format!("trial {trial}: expected >= 2 Visio OPCs, got {total_opcs}"),
    )?;
    Ok(())
}

fn extract_cell_float(shape_xml: &str, cell_name: &str) -> Option<f64> {
    let cell_needle = format!("N=\"{cell_name}\" V=\"");
    let pos = shape_xml.find(&cell_needle)?;
    let val_start = &shape_xml[pos + cell_needle.len()..];
    let val_end = val_start.find('"')?;
    val_start[..val_end].parse::<f64>().ok()
}

/// Regression: draw.io swimlanes previously lived directly on `parent="1"`, so resizing one lane
/// overlapped siblings instead of pushing them and synchronizing widths.
fn prop_drawio_swimlane_stack_pool_and_roundtrip(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..16 {
        let mut flow = new_flow("Stack Pool Test");
        let extra_lanes = 1 + rng.usize(4);
        for idx in 0..extra_lanes {
            let name = format!("Department {}", idx + 2);
            flow = add_lane(&flow, &name);
        }
        let mut step_ids = Vec::new();
        for col in 0..4u16 {
            let lane_id = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
            let kind = if col == 0 {
                StepKind::Start
            } else {
                StepKind::Process
            };
            let (next, sid_opt) = place_step(&flow, kind, GridSlot::new(lane_id, 0, col));
            flow = next;
            if let Some(sid) = sid_opt {
                step_ids.push(sid);
            }
        }
        if flow.lanes.len() >= 2 && step_ids.len() >= 2 {
            let l0 = flow.lanes[0].id.clone();
            let l1 = flow.lanes[1].id.clone();
            flow = set_step_row_span(&flow, &step_ids[1], &l0, 0, &l1, 0);
        }
        flow.check_invariants()?;

        let xml = write_drawio(&flow);
        let mut reader = Reader::from_str(&xml);
        let mut buf = Vec::new();
        let mut pool_id: Option<String> = None;
        let mut lane_parents: Vec<(String, String)> = Vec::new();
        let mut step_parents_ok = 0usize;
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(elem) | Event::Empty(elem))
                    if elem.name().as_ref() == b"mxCell" =>
                {
                    let (mut id, mut style, mut parent) =
                        (String::new(), String::new(), String::new());
                    for attr in elem.attributes().flatten() {
                        let val = String::from_utf8_lossy(&attr.value).into_owned();
                        match attr.key.as_ref() {
                            b"id" => id = val,
                            b"style" => style = val,
                            b"parent" => parent = val,
                            _ => {}
                        }
                    }
                    if style.contains("simpulRole=pool;") {
                        pool_id = Some(id);
                        check(
                            style.contains("childLayout=stackLayout;")
                                && style.contains("horizontalStack=0;")
                                && style.contains("resizeParent=1;")
                                && parent == "1",
                            format!("trial {trial}: pool missing stackLayout attrs"),
                        )?;
                    } else if style.contains("swimlane;") && style.contains("simpulRole=lane;") {
                        lane_parents.push((id, parent));
                    } else if let Some(sid) = id.strip_prefix("step-")
                        && let Some(step) = flow.steps.iter().find(|s| s.id == sid)
                    {
                        let expected_parent = if step.is_multi_lane() {
                            "1".to_owned()
                        } else {
                            format!("lane-{}", step.lane)
                        };
                        check(
                            parent == expected_parent,
                            format!(
                                "trial {trial}: step '{id}' parent='{parent}' != '{expected_parent}'"
                            ),
                        )?;
                        step_parents_ok += 1;
                    }
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(err) => return Err(format!("trial {trial}: XML parse failed: {err}")),
            }
            buf.clear();
        }
        let expected_pool = pool_id.ok_or_else(|| format!("trial {trial}: missing lane-pool"))?;
        let all_under_pool = lane_parents.iter().all(|(_, p)| p == &expected_pool);
        check(
            all_under_pool
                && lane_parents.len() == flow.lanes.len()
                && step_parents_ok == flow.steps.len(),
            format!("trial {trial}: stack-pool hierarchy mismatch (pool={expected_pool})"),
        )?;

        let reloaded = load_flow_bytes(xml.as_bytes())
            .map_err(|e| format!("trial {trial}: reload draw.io stack-pool failed: {e}"))?;
        check(
            reloaded == flow,
            format!("trial {trial}: stack-pool draw.io round-trip altered flow"),
        )?;
    }
    Ok(())
}

/// Regression: worst-case long compound German/Unicode lane headers & titles must never produce
/// NaN/tiny fonts or overflow `avail_thickness`.
fn prop_lane_header_and_title_wrap_bounds(rng: &mut Rng) -> Result<(), String> {
    const NAMES: [&str; 8] = [
        "Requester",
        "Benachrichtigungseinstellungen",
        "Governance, Risk Management, Internal Audit & Compliance Department",
        "Wiśniewska's Cross-Border Settlement & Treasury Operations",
        "SOP-FIN-TREASURY-2026-REV14-APAC-LONG-CODE",
        "A",
        "   ",
        "Multi\nLine\nHeader\nWith\nMany\nBreaks",
    ];
    let base_flow = sample_flow();
    for trial in 0..80 {
        let name = *rng.pick(&NAMES);
        let avail_len = 24.0 + (rng.usize(400) as f64);
        let avail_thick = 16.0 + (rng.usize(160) as f64);
        let base_size = 7.0 + (rng.usize(24) as f64);
        let (lines, font_size) =
            fit_lane_header_lines(name, avail_len, avail_thick, base_size, rng.bool());
        check(
            font_size.is_finite() && font_size >= 7.0 && font_size <= base_size.max(7.0) + 0.01,
            format!("trial {trial}: invalid lane header font size {font_size}"),
        )?;
        if !name.trim().is_empty() {
            let max_lines = (avail_thick / (font_size * 1.15)).floor().max(1.0) as usize;
            check(
                !lines.is_empty() && lines.len() <= max_lines,
                format!(
                    "trial {trial}: fitted lines {} > max {max_lines}",
                    lines.len()
                ),
            )?;
        }

        let flow = set_field(
            &set_field(&base_flow, "title", (*rng.pick(&NAMES)).to_owned()),
            "code",
            (*rng.pick(&NAMES)).to_owned(),
        );
        let metrics = compute_header_metrics(&flow, 420.0 + (rng.usize(1200) as f64), Some((1, 3)));
        check(
            metrics.title_height.is_finite()
                && metrics.title_height >= 52.0
                && (metrics.logo_width - 128.0).abs() < 1e-6
                && metrics.code_width > 0.0,
            format!("trial {trial}: invalid header metrics {metrics:?}"),
        )?;
    }
    Ok(())
}

/// Regression: partial cross-lane spans (`end_track`) + flexible `End::anchor` permille values
/// must survive `.drawio` AND `.vsdx` round-trips with zero drift and orthogonal routing.
fn prop_flexible_anchor_and_row_span_roundtrip_fuzz(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..16 {
        let mut flow = new_flow("Flexible Anchor Fuzz");
        flow = add_lane(&flow, "Lane 2");
        flow = add_lane(&flow, "Lane 3");
        let l0 = flow.lanes[0].id.clone();
        let l1 = flow.lanes[1].id.clone();
        let l2 = flow.lanes[2].id.clone();

        let (f1, tall_opt) = place_step(&flow, StepKind::Process, GridSlot::new(l0.clone(), 0, 1));
        let s_tall = tall_opt.ok_or_else(|| "missing s_tall".to_owned())?;
        let (f2, _) = place_step_in_new_track(&f1, StepKind::Process, &l0, 1, 0);
        let (f3, left_opt) = place_step(&f2, StepKind::Process, GridSlot::new(l1.clone(), 0, 0));
        let s_left = left_opt.ok_or_else(|| "missing s_left".to_owned())?;
        let (f4, right_opt) =
            place_step(&f3, StepKind::Subprocess, GridSlot::new(l1.clone(), 0, 2));
        let s_right = right_opt.ok_or_else(|| "missing s_right".to_owned())?;
        let (f5, _) = place_step_in_new_track(&f4, StepKind::Process, &l1, 1, 2);
        let (f6, _) = place_step(&f5, StepKind::Process, GridSlot::new(l2, 0, 2));

        let rows = ordered_flow_rows(&f6);
        let start_idx = rng.usize(rows.len().saturating_sub(1).max(1));
        let end_idx = (start_idx + 1 + rng.usize(2)).min(rows.len() - 1);
        let (sl, st) = rows[start_idx].clone();
        let (el, et) = rows[end_idx].clone();
        let cur = set_step_row_span(&f6, &s_tall, &sl, st, &el, et);

        let a1 = Some(150 + (rng.usize(700) as u16));
        let a2 = Some(150 + (rng.usize(700) as u16));
        let (c1, l_in_opt) = add_line(
            &cur,
            End::with_side(s_left.as_str(), Side::Right),
            End::with_side_and_anchor(s_tall.as_str(), Side::Left, a1),
        );
        let (c2, l_out_opt) = add_line(
            &c1,
            End::with_side_and_anchor(s_tall.as_str(), Side::Right, a2),
            End::with_side(s_right.as_str(), Side::Left),
        );
        let mut cur = c2;
        if let Some(l_in) = l_in_opt {
            cur = set_line_anchors(&cur, &l_in, None, a1);
        }
        if let Some(l_out) = l_out_opt {
            cur = set_line_anchors(&cur, &l_out, a2, None);
        }
        cur.check_invariants()?;

        let layout = layout_flow(&cur);
        if let (Some(step), Some(rect)) = (
            cur.steps.iter().find(|s| s.id == s_tall),
            layout.step_rect(&s_tall),
        ) {
            let probe_y = rect.y + rect.height * ((rng.usize(100) as f64) / 100.0);
            if let Some((side, anchor_opt)) =
                nearest_multi_lane_edge_anchor(step, rect, Point::new(rect.x + 2.0, probe_y), 16.0)
            {
                let anchor_ok = anchor_opt.is_none_or(|pm| (50..=950).contains(&pm));
                check(
                    matches!(side, Side::Left | Side::Right) && anchor_ok,
                    format!("trial {trial}: edge snap out of range: {side:?} {anchor_opt:?}"),
                )?;
            }
        }
        for (idx, path) in layout.line_paths.iter().enumerate() {
            check(
                is_orthogonal(path),
                format!("trial {trial}: line {idx} path not orthogonal"),
            )?;
        }

        let drawio_xml = write_drawio(&cur);
        let from_drawio = load_flow_bytes(drawio_xml.as_bytes())
            .map_err(|e| format!("trial {trial}: draw.io reload failed: {e}"))?;
        check(
            from_drawio == cur,
            format!("trial {trial}: draw.io round-trip lost end_track or anchor"),
        )?;

        let vsdx =
            write_vsdx(&cur).map_err(|e| format!("trial {trial}: write_vsdx failed: {e}"))?;
        let from_vsdx = load_flow_bytes(&vsdx)
            .map_err(|e| format!("trial {trial}: vsdx reload failed: {e}"))?;
        check(
            from_vsdx == cur,
            format!("trial {trial}: vsdx round-trip lost end_track or anchor"),
        )?;
    }
    Ok(())
}

fn parse_style_key<'a>(style: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    style.split(';').find_map(|part| part.strip_prefix(&prefix))
}

fn find_drawio_cell_geom(
    xml: &str,
    style_needle: &str,
) -> Result<Option<(f64, f64, f64, f64)>, String> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut in_target = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(elem)) if elem.name().as_ref() == b"mxCell" => {
                in_target = elem.attributes().flatten().any(|attr| {
                    attr.key.as_ref() == b"style"
                        && String::from_utf8_lossy(&attr.value).contains(style_needle)
                });
            }
            Ok(Event::Empty(elem) | Event::Start(elem))
                if in_target && elem.name().as_ref() == b"mxGeometry" =>
            {
                let (mut gx, mut gy, mut gw, mut gh) = (0.0, 0.0, 0.0, 0.0);
                for attr in elem.attributes().flatten() {
                    let parsed = String::from_utf8_lossy(&attr.value)
                        .parse::<f64>()
                        .unwrap_or(0.0);
                    match attr.key.as_ref() {
                        b"x" => gx = parsed,
                        b"y" => gy = parsed,
                        b"width" => gw = parsed,
                        b"height" => gh = parsed,
                        _ => {}
                    }
                }
                return Ok(Some((gx, gy, gw, gh)));
            }
            Ok(Event::End(elem)) if elem.name().as_ref() == b"mxCell" => in_target = false,
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(format!("find_drawio_cell_geom parse error: {err}")),
        }
        buf.clear();
    }
    Ok(None)
}

fn read_zip_text(bytes: &[u8], part_name: &str) -> Result<String, String> {
    let mut zip =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("open zip failed: {e}"))?;
    let mut entry = zip
        .by_name(part_name)
        .map_err(|e| format!("missing zip entry {part_name}: {e}"))?;
    let mut out = String::new();
    entry
        .read_to_string(&mut out)
        .map_err(|e| format!("read zip entry {part_name}: {e}"))?;
    Ok(out)
}

fn find_vsdx_shape_cell_by_role(
    xml: &str,
    role: &str,
    cell_name: &str,
) -> Result<Option<f64>, String> {
    let role_needle = format!("V=\"{role}\"");
    let cell_needle = format!("N=\"{cell_name}\" V=\"");
    let mut cursor = xml;
    while let Some(start) = cursor.find("<Shape ") {
        let rest = &cursor[start..];
        let Some(end) = rest.find("</Shape>") else {
            break;
        };
        let shape_xml = &rest[..end];
        if shape_xml.contains("N=\"SimpulRole\"") && shape_xml.contains(&role_needle) {
            let Some(c_pos) = shape_xml.find(&cell_needle) else {
                return Ok(None);
            };
            let val_start = &shape_xml[c_pos + cell_needle.len()..];
            let Some(val_end) = val_start.find('"') else {
                return Ok(None);
            };
            return val_start[..val_end]
                .parse::<f64>()
                .map(Some)
                .map_err(|e| format!("parse role={role}.{cell_name} float failed: {e}"));
        }
        cursor = &rest[end + 8..];
    }
    Ok(None)
}
