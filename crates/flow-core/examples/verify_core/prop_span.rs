//! Live property, round-trip, and reference `.drawio` verification for multi-lane (cross-lane) shapes.

use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read as _};
use std::path::Path;

use flow_core::{
    CELL_HEIGHT, DocumentStyle, End, Flow, GridSlot, Side, StepKind, add_lane, add_line,
    chain_step, chain_step_same_lane, compact_grid, delete_column, expand_step_lane_span,
    expand_step_row_span, extract_clipboard, insert_column, insert_lane_at, layout_flow,
    load_flow_bytes, move_step_to_new_column, move_step_to_new_track, move_step_to_slot,
    move_steps_by_delta, new_flow, ordered_flow_rows, paste_clipboard, place_step,
    place_step_in_new_track, read_drawio, read_vsdx, remove_lane, reorder_lane, set_document,
    set_document_style, set_line_anchors, set_page_breaks, set_row_gap, set_step_end_lane,
    set_step_lane_span, set_step_row_span, split_flow_pages, step_connection_ports,
    update_step_kind, update_step_text, write_drawio, write_pdf, write_png, write_svg, write_vsdx,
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
    verify_partial_row_spans_and_flexible_glue()?;
    verify_external_drawio_cross_lane_import()?;
    verify_reference_corpus_cross_lane_import()?;
    prop_multi_lane_edits_fuzz()?;
    Ok(())
}

/// Verify partial-lane spans (e.g., row 1 of lane 0 + row 0 of lane 1 with steps above and below
/// in the same column), same-lane multi-row spans, flexible per-row/auto/explicit connector glue,
/// draw.io stackLayout pool export, and lossless `.drawio`/`.vsdx` round-trip.
fn verify_partial_row_spans_and_flexible_glue() -> Result<(), String> {
    let f = new_flow("sop");
    let l0 = f.lanes[0].id.clone();
    let l1 = f.lanes[1].id.clone();

    // Build 2 rows in l0 and 2 rows in l1:
    // col 0: top at (l0, 0), partial cross-lane span at (l0, 1)..=(l1, 0), bottom at (l1, 1)
    // col 1: same-lane 2-row span at (l0, 0)..=(l0, 1), and a target at (l1, 0)
    let (f, Some(s_top)) = place_step(&f, StepKind::Process, GridSlot::new(&l0, 0, 0)) else {
        return Err("failed placing s_top".to_owned());
    };
    let (f, Some(s_mid)) = place_step(&f, StepKind::Process, GridSlot::new(&l0, 1, 0)) else {
        return Err("failed placing s_mid".to_owned());
    };
    let (f, Some(s_r1)) = place_step(&f, StepKind::Process, GridSlot::new(&l0, 0, 1)) else {
        return Err("failed placing s_r1".to_owned());
    };
    let (f, Some(s_r2)) = place_step(&f, StepKind::Process, GridSlot::new(&l1, 0, 1)) else {
        return Err("failed placing s_r2".to_owned());
    };
    let (f, Some(s_bot)) = place_step(&f, StepKind::Process, GridSlot::new(&l1, 1, 0)) else {
        return Err("failed placing s_bot".to_owned());
    };

    // Stretch s_mid across (l0, 1)..=(l1, 0) -> covers 1 row of l0 + 1 row of l1, leaving (l0, 0) and (l1, 1) free!
    let f = set_step_row_span(&f, &s_mid, &l0, 1, &l1, 0);
    // Stretch s_r1 across (l0, 0)..=(l0, 1) -> same-lane 2-row shape!
    let f = set_step_row_span(&f, &s_r1, &l0, 0, &l0, 1);
    f.check_invariants()?;

    // Connect s_mid to s_r2 (aligned on l1 row 0 -> auto anchor near bottom of s_mid, NOT midpoint!)
    // and s_mid to s_r1 with an explicit top-row anchor (250 permille).
    let (f, Some(l_auto)) = add_line(&f, End::auto(&s_mid), End::auto(&s_r2)) else {
        return Err("failed adding l_auto".to_owned());
    };
    let (f, Some(l_exp)) = add_line(
        &f,
        End::with_side_and_anchor(&s_mid, Side::Right, Some(250)),
        End::with_side_and_anchor(&s_r1, Side::Left, Some(750)),
    ) else {
        return Err("failed adding l_exp".to_owned());
    };
    let f = set_line_anchors(&f, &l_exp, Some(250), Some(750));
    f.check_invariants()?;

    let layout = layout_flow(&f);
    let r_top = layout
        .step_rect(&s_top)
        .ok_or_else(|| "missing r_top".to_owned())?;
    let r_mid = layout
        .step_rect(&s_mid)
        .ok_or_else(|| "missing r_mid".to_owned())?;
    let r_bot = layout
        .step_rect(&s_bot)
        .ok_or_else(|| "missing r_bot".to_owned())?;
    let r_r1 = layout
        .step_rect(&s_r1)
        .ok_or_else(|| "missing r_r1".to_owned())?;
    check(
        r_top.bottom() < r_mid.y && r_mid.bottom() < r_bot.y,
        format!(
            "partial cross-lane span rect {r_mid:?} overlapped top {r_top:?} or bottom {r_bot:?}"
        ),
    )?;
    check(
        r_r1.height > CELL_HEIGHT + 20.0,
        format!("same-lane 2-row span rect {r_r1:?} did not stretch across 2 rows"),
    )?;

    // Check flexible connector anchors: auto-aligned connector attaches below midpoint of s_mid,
    // and step_connection_ports exposes > 4 ports on both multi-row shapes.
    let mid_step = f
        .steps
        .iter()
        .find(|s| s.id == s_mid)
        .ok_or_else(|| "missing s_mid".to_owned())?;
    let r1_step = f
        .steps
        .iter()
        .find(|s| s.id == s_r1)
        .ok_or_else(|| "missing s_r1".to_owned())?;
    check(
        step_connection_ports(&f, &layout, mid_step).len() > 4,
        "partial cross-lane shape must expose > 4 connection ports",
    )?;
    check(
        step_connection_ports(&f, &layout, r1_step).len() > 4,
        "same-lane multi-row shape must expose > 4 connection ports",
    )?;
    let auto_idx = f
        .lines
        .iter()
        .position(|l| l.id == l_auto)
        .ok_or_else(|| "missing l_auto".to_owned())?;
    let (auto_from_frac, _) = layout.resolved_anchors[auto_idx];
    check(
        auto_from_frac > 0.6,
        format!("expected auto anchor on s_mid -> s_r2 near bottom (>0.6), got {auto_from_frac}"),
    )?;

    // Round-trip both .drawio (with stackLayout pool!) and .vsdx losslessly.
    let drawio = write_drawio(&f);
    check(
        drawio.contains("childLayout=stackLayout")
            && drawio.contains("simpulEndTrack=1;")
            && drawio.contains("simpulFromAnchor=250;")
            && drawio.contains("simpulToAnchor=750;"),
        "drawio export missing stackLayout pool, simpulEndTrack, or anchor attributes",
    )?;
    let rt_drawio = read_drawio(&drawio).map_err(|e| format!("read_drawio partial: {e}"))?;
    rt_drawio.check_invariants()?;
    let rt_r1 = rt_drawio
        .steps
        .iter()
        .find(|s| s.id == s_r1)
        .ok_or_else(|| "drawio rt missing s_r1".to_owned())?;
    check(
        rt_r1.end_lane.is_none() && rt_r1.end_track == Some(1),
        format!("drawio rt lost same-lane end_track: {rt_r1:?}"),
    )?;
    let rt_line = rt_drawio
        .lines
        .iter()
        .find(|l| l.id == l_exp)
        .ok_or_else(|| "drawio rt missing l_exp".to_owned())?;
    check(
        rt_line.from.anchor == Some(250) && rt_line.to.anchor == Some(750),
        format!("drawio rt lost explicit anchors: {rt_line:?}"),
    )?;

    let vsdx = write_vsdx(&f).map_err(|e| format!("write_vsdx partial: {e}"))?;
    let rt_vsdx = read_vsdx(&vsdx).map_err(|e| format!("read_vsdx partial: {e}"))?;
    rt_vsdx.check_invariants()?;
    let vsdx_r1 = rt_vsdx
        .steps
        .iter()
        .find(|s| s.id == s_r1)
        .ok_or_else(|| "vsdx rt missing s_r1".to_owned())?;
    check(
        vsdx_r1.end_lane.is_none() && vsdx_r1.end_track == Some(1),
        format!("vsdx rt lost same-lane end_track: {vsdx_r1:?}"),
    )?;
    let vsdx_line = rt_vsdx
        .lines
        .iter()
        .find(|l| l.id == l_exp)
        .ok_or_else(|| "vsdx rt missing l_exp".to_owned())?;
    check(
        vsdx_line.from.anchor == Some(250) && vsdx_line.to.anchor == Some(750),
        format!("vsdx rt lost explicit anchors: {vsdx_line:?}"),
    )?;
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

    // 1. .drawio round-trip (verify parent="1" and simpulEndLane)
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
  <mxCell id="st_p2" value="Lane-Parented Span 3" style="whiteSpace=wrap;rounded=0;" vertex="1" parent="lane_a">
    <mxGeometry x="500" y="36" width="120" height="400" as="geometry"/>
  </mxCell>
  <mxCell id="st_d1" value="Tall Decision" style="shape=mxgraph.flowchart.decision;" vertex="1" parent="lane_a">
    <mxGeometry x="700" y="36" width="120" height="400" as="geometry"/>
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
    // A tall decision imports as a multi-lane Decision spanning all three lanes.
    let d1 = flow
        .steps
        .iter()
        .find(|s| s.text == "Tall Decision")
        .ok_or_else(|| "missing Tall Decision".to_owned())?;
    check(
        d1.kind == StepKind::Decision && d1.spanned_lane_range(&flow.lanes) == Some((0, 2)),
        format!(
            "Tall Decision should import as a multi-lane Decision spanning 0..=2, got {:?}",
            d1.spanned_lane_range(&flow.lanes)
        ),
    )?;
    Ok(())
}

/// Local, gitignored corpus of real reference `.drawio` files.
const REFERENCE_CORPUS_DIR: &str = "data/reference";

/// If `data/reference/` is present locally, import every reference `.drawio` file, verify
/// invariants, and verify that `.vsdx` round-trip keeps every imported cross-lane shape.
/// The corpus must contain at least one file with cross-lane shapes.
fn verify_reference_corpus_cross_lane_import() -> Result<(), String> {
    let root = Path::new(REFERENCE_CORPUS_DIR);
    if !root.is_dir() {
        return Ok(());
    }
    let mut paths = Vec::new();
    collect_drawio_files(root, &mut paths)?;
    paths.sort();
    let mut files_with_multi_lane = 0usize;
    for path in &paths {
        let rel = path.display();
        let bytes = fs::read(path).map_err(|e| format!("read {rel}: {e}"))?;
        let flow = load_flow_bytes(&bytes).map_err(|e| format!("load {rel}: {e}"))?;
        flow.check_invariants()
            .map_err(|e| format!("invariants on {rel}: {e}"))?;
        let multi_count = flow.steps.iter().filter(|s| s.is_multi_lane()).count();
        if multi_count == 0 {
            continue;
        }
        files_with_multi_lane += 1;
        let vsdx = write_vsdx(&flow).map_err(|e| format!("write_vsdx({rel}): {e}"))?;
        let rt = read_vsdx(&vsdx).map_err(|e| format!("read_vsdx({rel}): {e}"))?;
        rt.check_invariants()?;
        let rt_multi = rt.steps.iter().filter(|s| s.is_multi_lane()).count();
        check(
            rt_multi == multi_count,
            format!("{rel}: vsdx round-trip preserved {rt_multi}/{multi_count} multi-lane steps"),
        )?;
    }
    check(
        paths.is_empty() || files_with_multi_lane > 0,
        format!(
            "{REFERENCE_CORPUS_DIR}: expected >= 1 file with imported multi-lane steps among {} files",
            paths.len()
        ),
    )
}

/// Recursively collect `.drawio` files below `dir`.
fn collect_drawio_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|e| format!("read_dir {}: {e}", dir.display()))?
            .path();
        if path.is_dir() {
            collect_drawio_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "drawio") {
            out.push(path);
        }
    }
    Ok(())
}

fn prop_multi_lane_edits_fuzz() -> Result<(), String> {
    let mut rng = Rng(0xC205_51A4);
    let mut flow = multi_lane_fixture()?;
    for step_i in 0..420 {
        let op = rng.usize(19);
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
                let rows = ordered_flow_rows(&flow);
                if rows.is_empty() {
                    flow
                } else {
                    let (sl, st) = rows[rng.usize(rows.len())].clone();
                    let (el, et) = rows[rng.usize(rows.len())].clone();
                    set_step_row_span(&flow, &sid, &sl, st, &el, et)
                }
            }
            4 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let delta = if rng.usize(2) == 0 { 1 } else { -1 };
                expand_step_row_span(&flow, &sid, delta)
            }
            5 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let lane = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                let col = rng.usize(6) as u16;
                let track = rng.usize(3) as u16;
                move_step_to_slot(&flow, &sid, GridSlot::new(lane, track, col))
            }
            6 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let lane = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                let track = rng.usize(3) as u16;
                let col = rng.usize(6) as u16;
                move_step_to_new_track(&flow, &sid, &lane, track, col)
            }
            7 if flow.steps.len() < 16 => {
                let lane = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                let track = rng.usize(3) as u16;
                let col = rng.usize(6) as u16;
                place_step_in_new_track(&flow, StepKind::Process, &lane, track, col).0
            }
            8 if !flow.steps.is_empty() && flow.steps.len() < 16 => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let side = Side::ALL[rng.usize(4)];
                chain_step(&flow, &sid, side, StepKind::Process, None).0
            }
            9 if !flow.steps.is_empty() && flow.steps.len() < 16 => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let below = rng.usize(2) == 0;
                chain_step_same_lane(&flow, &sid, below, StepKind::Process, None).0
            }
            10 if !flow.steps.is_empty() => {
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
            11 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let lane = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                move_step_to_new_column(&flow, &sid, &lane, 0, rng.usize(5) as u16)
            }
            12 if !flow.steps.is_empty() => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                let kind = StepKind::STENCIL[rng.usize(StepKind::STENCIL.len())];
                update_step_kind(&flow, &sid, kind)
            }
            13 if flow.lanes.len() >= 2 => {
                let lid = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                let target = rng.usize(flow.lanes.len());
                reorder_lane(&flow, &lid, target)
            }
            14 if flow.lanes.len() > 2 => {
                let lid = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                remove_lane(&flow, &lid)
            }
            15 if flow.lanes.len() < 4 => {
                let pos = rng.usize(flow.lanes.len() + 1);
                insert_lane_at(&flow, pos, "Inserted Lane").0
            }
            16 => {
                let lid = flow.lanes[rng.usize(flow.lanes.len())].id.clone();
                let track = rng.usize(3) as u16;
                let gap = (rng.usize(2) == 0).then_some(52);
                set_row_gap(&flow, &lid, track, gap)
            }
            17 => {
                let col = rng.usize(5) as u16;
                if rng.usize(2) == 0 {
                    insert_column(&flow, col)
                } else {
                    delete_column(&flow, col)
                }
            }
            18 if !flow.steps.is_empty() && flow.steps.len() < 16 => {
                let sid = flow.steps[rng.usize(flow.steps.len())].id.clone();
                if let Some(clip) = extract_clipboard(&flow, &HashSet::from([sid])) {
                    paste_clipboard(&flow, &clip, 1).0
                } else {
                    compact_grid(&flow)
                }
            }
            _ => compact_grid(&flow),
        };
        flow.check_invariants()
            .map_err(|e| format!("multi-lane fuzz step {step_i} op {op}: {e}"))?;
        if step_i % 25 == 0 {
            let layout = layout_flow(&flow);
            for (l_idx, path) in layout.line_paths.iter().enumerate() {
                check(
                    is_orthogonal(path),
                    format!("fuzz step {step_i} line {l_idx} not orthogonal"),
                )?;
            }
        }
    }
    Ok(())
}
