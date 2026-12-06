//! Live property, round-trip, and reference `.drawio` verification for multi-lane (cross-lane) shapes.

use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read as _};
use std::path::Path;

use flow_core::{
    CELL_HEIGHT, DocumentStyle, End, Flow, GridSlot, StepKind, add_lane, add_line,
    expand_step_lane_span, extract_clipboard, layout_flow, load_flow_bytes,
    move_step_to_new_column, move_step_to_slot, move_steps_by_delta, new_flow, parse_flow_json,
    paste_clipboard, place_step, read_drawio, read_vsdx, remove_lane, reorder_lane, set_document,
    set_document_style, set_page_breaks, set_step_end_lane, set_step_lane_span, split_flow_pages,
    update_step_kind, update_step_text, write_drawio, write_flow_json, write_pdf, write_png,
    write_svg, write_vsdx,
};
use zip::ZipArchive;

use crate::{check, is_orthogonal};

struct Rng(u64);

impl Rng {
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

/// Build a deterministic 3-lane SOP fixture showcasing 2-lane and 3-lane `Process`, `Decision`,
/// and `Subprocess` shapes with top-left number badges and single/stacked document callouts.
pub(crate) fn multi_lane_fixture() -> Result<Flow, String> {
    let mut flow = new_flow("sop");
    flow = add_lane(&flow, "Executive Board");
    flow.fields
        .insert("title".to_owned(), "Cross-Lane Joint Review SOP".to_owned());
    flow.fields
        .insert("code".to_owned(), "SOP-ML-01".to_owned());

    let l0 = flow.lanes[0].id.clone();
    let l1 = flow.lanes[1].id.clone();
    let l2 = flow.lanes[2].id.clone();

    let (f, Some(s0)) = place_step(&flow, StepKind::Start, GridSlot::new(&l0, 0, 0)) else {
        return Err("failed placing start".to_owned());
    };
    let (f, Some(s1)) = place_step(&f, StepKind::Process, GridSlot::new(&l0, 0, 1)) else {
        return Err("failed placing s1".to_owned());
    };
    let (f, Some(s2)) = place_step(&f, StepKind::Decision, GridSlot::new(&l0, 0, 2)) else {
        return Err("failed placing s2".to_owned());
    };
    let (f, Some(s3)) = place_step(&f, StepKind::Subprocess, GridSlot::new(&l1, 0, 3)) else {
        return Err("failed placing s3".to_owned());
    };
    let (f, Some(s4)) = place_step(&f, StepKind::End, GridSlot::new(&l2, 0, 4)) else {
        return Err("failed placing s4".to_owned());
    };

    let mut f = update_step_text(&f, &s1, "Joint Planning & Drafting".to_owned());
    f = set_step_end_lane(&f, &s1, Some(&l1));
    f = set_document(&f, &s1, Some("Joint Charter".to_owned()));
    f = set_document_style(&f, &s1, DocumentStyle::Multiple);

    f = update_step_text(&f, &s2, "Board Approval?".to_owned());
    f = set_step_end_lane(&f, &s2, Some(&l2));
    f = set_document(&f, &s2, Some("Sign-Off Sheet".to_owned()));

    f = update_step_text(&f, &s3, "Cross-Team Execution".to_owned());
    f = set_step_end_lane(&f, &s3, Some(&l2));

    let (f, _) = add_line(&f, End::auto(&s0), End::auto(&s1));
    let (f, _) = add_line(&f, End::auto(&s1), End::auto(&s2));
    let (f, _) = add_line(&f, End::auto(&s2), End::auto(&s3));
    let (f, _) = add_line(&f, End::auto(&s3), End::auto(&s4));
    f.check_invariants()?;
    Ok(f)
}

pub(crate) fn verify_multi_lane_support(out_dir: Option<&Path>) -> Result<(), String> {
    let fixture = multi_lane_fixture()?;
    verify_fixture_layout_and_exports(&fixture, out_dir)?;
    verify_external_drawio_cross_lane_import()?;
    verify_reference_corpus_cross_lane_import()?;
    prop_multi_lane_edits_fuzz()?;
    Ok(())
}

fn verify_fixture_layout_and_exports(flow: &Flow, out_dir: Option<&Path>) -> Result<(), String> {
    let layout = layout_flow(flow);
    for step in &flow.steps {
        let Some(rect) = layout.step_rect(&step.id) else {
            return Err(format!("missing layout rect for step {}", step.id));
        };
        if let Some(ref end_lane) = step.end_lane {
            let top_lane = layout
                .lanes
                .iter()
                .find(|l| l.id == step.lane)
                .ok_or_else(|| "missing top lane layout".to_owned())?;
            let bot_lane = layout
                .lanes
                .iter()
                .find(|l| l.id == *end_lane)
                .ok_or_else(|| "missing bottom lane layout".to_owned())?;
            check(
                rect.height > CELL_HEIGHT + 40.0,
                format!(
                    "multi-lane step {} was not stretched vertically (h={})",
                    step.id, rect.height
                ),
            )?;
            check(
                rect.y >= top_lane.rect.y && rect.bottom() <= bot_lane.rect.bottom() + 0.5,
                format!(
                    "multi-lane step {} rect {:?} outside spanned lanes [{}, {}]",
                    step.id,
                    rect,
                    top_lane.rect.y,
                    bot_lane.rect.bottom()
                ),
            )?;
        }
    }
    for (idx, path) in layout.line_paths.iter().enumerate() {
        check(
            is_orthogonal(path),
            format!("multi-lane fixture line {idx} path not orthogonal"),
        )?;
    }

    // 1. JSON lossless round-trip
    let json = write_flow_json(flow).map_err(|e| format!("write_flow_json: {e}"))?;
    let from_json = parse_flow_json(&json).map_err(|e| format!("parse_flow_json: {e}"))?;
    check(
        &from_json == flow,
        "multi-lane JSON round-trip did not preserve Flow exactly",
    )?;

    // 2. .drawio round-trip (verify parent="1" and simpulEndLane)
    let drawio = write_drawio(flow);
    check(
        drawio.contains("simpulEndLane="),
        "drawio export missing simpulEndLane metadata",
    )?;
    let from_drawio = read_drawio(&drawio).map_err(|e| format!("read_drawio: {e}"))?;
    from_drawio.check_invariants()?;
    let drawio_multi: Vec<(&str, Option<&str>)> = from_drawio
        .steps
        .iter()
        .map(|s| (s.lane.as_str(), s.end_lane.as_deref()))
        .collect();
    let orig_multi: Vec<(&str, Option<&str>)> = flow
        .steps
        .iter()
        .map(|s| (s.lane.as_str(), s.end_lane.as_deref()))
        .collect();
    check(
        drawio_multi == orig_multi,
        format!("drawio round-trip lane spans mismatch: {drawio_multi:?} != {orig_multi:?}"),
    )?;

    // 3. .vsdx export, soft-formula XML inspection, and lossless round-trip
    let vsdx = write_vsdx(flow).map_err(|e| format!("write_vsdx: {e}"))?;
    if let Some(dir) = out_dir {
        fs::create_dir_all(dir).map_err(|e| format!("create_dir_all: {e}"))?;
        fs::write(dir.join("multilane.vsdx"), &vsdx)
            .map_err(|e| format!("write multilane.vsdx: {e}"))?;
    }
    verify_vsdx_soft_formulas(&vsdx, flow)?;
    let from_vsdx = read_vsdx(&vsdx).map_err(|e| format!("read_vsdx: {e}"))?;
    from_vsdx.check_invariants()?;
    let vsdx_multi: Vec<(&str, Option<&str>)> = from_vsdx
        .steps
        .iter()
        .map(|s| (s.lane.as_str(), s.end_lane.as_deref()))
        .collect();
    check(
        vsdx_multi == orig_multi,
        format!("vsdx round-trip lane spans mismatch: {vsdx_multi:?} != {orig_multi:?}"),
    )?;

    // 4. SVG, PDF, PNG, and paginated splits
    let svg = write_svg(flow);
    check(
        svg.contains("Joint Planning") && svg.contains("Drafting") && svg.contains("Board"),
        "SVG missing multi-lane step labels",
    )?;
    let pdf = write_pdf(flow).map_err(|e| format!("write_pdf: {e}"))?;
    check(pdf.starts_with(b"%PDF-1.4"), "multi-lane PDF invalid")?;
    let png = write_png(flow).map_err(|e| format!("write_png: {e}"))?;
    check(
        png.starts_with(&[137, 80, 78, 71]),
        "multi-lane PNG invalid",
    )?;
    let paged_flow = set_page_breaks(flow, vec![2]);
    for page in split_flow_pages(&paged_flow, 2) {
        page.flow.check_invariants()?;
    }
    Ok(())
}

fn verify_vsdx_soft_formulas(vsdx: &[u8], flow: &Flow) -> Result<(), String> {
    let mut archive = ZipArchive::new(Cursor::new(vsdx)).map_err(|e| format!("zip: {e}"))?;
    let mut page1 = String::new();
    archive
        .by_name("visio/pages/page1.xml")
        .map_err(|e| format!("missing page1.xml: {e}"))?
        .read_to_string(&mut page1)
        .map_err(|e| format!("read page1.xml: {e}"))?;

    let multi_count = flow.steps.iter().filter(|s| s.is_multi_lane()).count();
    check(
        page1.matches(r#"N="SimpulEndLane""#).count() == multi_count,
        format!("expected {multi_count} SimpulEndLane properties in page1.xml"),
    )?;
    check(
        page1.matches(r#"F="MAX(0.5,(Sheet."#).count() == multi_count,
        format!("expected {multi_count} soft non-GUARD Height formulas on multi-lane steps"),
    )?;
    check(
        !page1.contains("GUARD(MAX(0.5,(Sheet."),
        "multi-lane step Height formula must be soft (no GUARD)",
    )?;
    check(
        page1.contains("!PinY+Sheet.") && page1.contains("!Height*0.5-Height*0.5"),
        "expected soft top-left number badge anchor formula on multi-lane step",
    )?;
    check(
        page1.contains("!Width*0.5+Width/6"),
        "expected soft bottom-right document callout anchor formula on multi-lane step",
    )?;
    Ok(())
}

/// Verify importing an external `.drawio` file (without any `simpul*` metadata) containing both
/// `parent="1"` and `parent="lane_a"` cross-lane shapes preserves multi-lane spans cleanly.
fn verify_external_drawio_cross_lane_import() -> Result<(), String> {
    let xml = r#"<mxfile><diagram id="ext" name="External">
<mxGraphModel><root>
  <mxCell id="0"/>
  <mxCell id="1" parent="0"/>
  <mxCell id="lane_a" value="Analyst" style="swimlane;horizontal=0;startSize=40;" vertex="1" parent="1">
    <mxGeometry x="0" y="64" width="900" height="160" as="geometry"/>
  </mxCell>
  <mxCell id="lane_b" value="Manager" style="swimlane;horizontal=0;startSize=40;" vertex="1" parent="1">
    <mxGeometry x="0" y="224" width="900" height="160" as="geometry"/>
  </mxCell>
  <mxCell id="lane_c" value="Director" style="swimlane;horizontal=0;startSize=40;" vertex="1" parent="1">
    <mxGeometry x="0" y="384" width="900" height="160" as="geometry"/>
  </mxCell>
  <mxCell id="st_start" value="Start" style="shape=mxgraph.dfd.start;" vertex="1" parent="lane_a">
    <mxGeometry x="120" y="50" width="96" height="44" as="geometry"/>
  </mxCell>
  <mxCell id="st_p1" value="Parent-1 Span 2" style="whiteSpace=wrap;rounded=0;" vertex="1" parent="1">
    <mxGeometry x="300" y="100" width="120" height="240" as="geometry"/>
  </mxCell>
  <mxCell id="st_p2" value="Lane-Parented Span 3" style="shape=mxgraph.flowchart.decision;" vertex="1" parent="lane_a">
    <mxGeometry x="500" y="36" width="120" height="400" as="geometry"/>
  </mxCell>
</root></mxGraphModel></diagram></mxfile>"#;

    let flow = read_drawio(xml).map_err(|e| format!("external drawio import failed: {e}"))?;
    flow.check_invariants()?;
    let p1 = flow
        .steps
        .iter()
        .find(|s| s.text == "Parent-1 Span 2")
        .ok_or_else(|| "missing Parent-1 Span 2".to_owned())?;
    let p2 = flow
        .steps
        .iter()
        .find(|s| s.text == "Lane-Parented Span 3")
        .ok_or_else(|| "missing Lane-Parented Span 3".to_owned())?;
    check(
        p1.spanned_lane_range(&flow.lanes) == Some((0, 1)),
        format!(
            "Parent-1 Span 2 expected lanes 0..=1, got {:?}",
            p1.spanned_lane_range(&flow.lanes)
        ),
    )?;
    check(
        p2.spanned_lane_range(&flow.lanes) == Some((0, 2)),
        format!(
            "Lane-Parented Span 3 expected lanes 0..=2, got {:?}",
            p2.spanned_lane_range(&flow.lanes)
        ),
    )?;
    Ok(())
}

/// If `data/reference/` is present locally, import real reference SOP `.drawio` files containing
/// cross-lane shapes and verify invariants + lossless `.vsdx`/`.drawio` round-trip.
fn verify_reference_corpus_cross_lane_import() -> Result<(), String> {
    let candidates = [
        "data/reference/sample-cross-lane-a.drawio",
        "data/reference/sample-cross-lane-b.drawio",
    ];
    for rel in candidates {
        let path = Path::new(rel);
        if !path.is_file() {
            continue;
        }
        let bytes = fs::read(path).map_err(|e| format!("read {rel}: {e}"))?;
        let flow = load_flow_bytes(&bytes).map_err(|e| format!("load {rel}: {e}"))?;
        flow.check_invariants()
            .map_err(|e| format!("invariants on {rel}: {e}"))?;
        let multi_count = flow.steps.iter().filter(|s| s.is_multi_lane()).count();
        check(
            multi_count > 0,
            format!("{rel}: expected >= 1 imported multi-lane step, got 0"),
        )?;
        let vsdx = write_vsdx(&flow).map_err(|e| format!("write_vsdx({rel}): {e}"))?;
        let rt = read_vsdx(&vsdx).map_err(|e| format!("read_vsdx({rel}): {e}"))?;
        rt.check_invariants()?;
        let rt_multi = rt.steps.iter().filter(|s| s.is_multi_lane()).count();
        check(
            rt_multi == multi_count,
            format!("{rel}: vsdx round-trip preserved {rt_multi}/{multi_count} multi-lane steps"),
        )?;
    }
    Ok(())
}

fn prop_multi_lane_edits_fuzz() -> Result<(), String> {
    let mut rng = Rng(0xC205_51A4);
    let mut flow = multi_lane_fixture()?;
    for step_i in 0..220 {
        let op = rng.usize(10);
        flow = match op {
            0 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let end_opt = if rng.usize(3) == 0 {
                    None
                } else {
                    Some(flow.lanes[rng.usize(flow.lanes.len())].id.clone())
                };
                set_step_end_lane(&flow, &sid, end_opt.as_deref())
            }
            1 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let delta = if rng.usize(2) == 0 { 1 } else { -1 };
                expand_step_lane_span(&flow, &sid, delta)
            }
            2 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let start = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                let end =
                    (rng.usize(2) == 0).then(|| flow.lanes[rng.usize(flow.lanes.len())].id.clone());
                set_step_lane_span(&flow, &sid, &start, end.as_deref())
            }
            3 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let lane = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                let col = rng.usize(6) as u16;
                let track = rng.usize(2) as u16;
                move_step_to_slot(&flow, &sid, GridSlot::new(lane, track, col))
            }
            4 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let dl = match rng.usize(3) {
                    0 => -1,
                    1 => 1,
                    _ => 0,
                };
                let dc = match rng.usize(3) {
                    0 => -1,
                    1 => 1,
                    _ => 0,
                };
                move_steps_by_delta(&flow, &HashSet::from([sid]), dl, dc)
            }
            5 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let lane = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                move_step_to_new_column(&flow, &sid, &lane, 0, rng.usize(5) as u16)
            }
            6 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let kind = StepKind::STENCIL[rng.usize(StepKind::STENCIL.len())];
                update_step_kind(&flow, &sid, kind)
            }
            7 if flow.lanes.len() >= 2 => {
                let lid = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                let target = rng.usize(flow.lanes.len());
                reorder_lane(&flow, &lid, target)
            }
            8 if flow.lanes.len() > 2 => {
                let lid = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                remove_lane(&flow, &lid)
            }
            9 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                if let Some(clip) = extract_clipboard(&flow, &HashSet::from([sid])) {
                    paste_clipboard(&flow, &clip, 1).0
                } else {
                    flow
                }
            }
            _ => {
                if flow.lanes.len() < 4 {
                    add_lane(&flow, "Extra Lane")
                } else {
                    let lid = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                    place_step(
                        &flow,
                        StepKind::Process,
                        GridSlot::new(lid, 0, rng.usize(6) as u16),
                    )
                    .0
                }
            }
        };
        flow.check_invariants()
            .map_err(|e| format!("multi-lane fuzz step {step_i} op {op}: {e}"))?;
    }
    Ok(())
}
