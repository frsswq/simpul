//! Export artifact validation for `.json`, `.drawio`, and `.vsdx` across sample and stress fixtures.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read as _};
use std::path::Path;

use flow_core::{
    End, Flow, Lane, Line, Point, Side, Step, StepKind, end_point, frame_of, line_hops,
    parse_flow_json, route_all_lines, sample_flow, write_drawio, write_flow_json, write_vsdx,
};
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use zip::ZipArchive;

use crate::{check, is_orthogonal};

/// Rich stress fixture covering `Subprocess`, manual bends, crossing hops, documents,
/// and XML-special characters (`&`, `<`, `>`, `"`).
fn stress_flow() -> Flow {
    let mut fields = BTreeMap::new();
    fields.insert(
        "title".to_owned(),
        "R&D <Review> & \"Approval\" Flow".to_owned(),
    );
    fields.insert("code".to_owned(), "SOP-99.01".to_owned());
    fields.insert("version".to_owned(), "2.0".to_owned());

    let mk_step = |id: &str, kind: StepKind, num: &str, text: &str, lane: &str, x: f64, y: f64| {
        let (width, height) = kind.default_size();
        Step {
            id: id.to_owned(),
            number: num.to_owned(),
            kind,
            text: text.to_owned(),
            lane: lane.to_owned(),
            x,
            y,
            width,
            height,
            document: None,
            pinned: false,
        }
    };

    let mut s2 = mk_step(
        "s2",
        StepKind::Process,
        "1",
        "Draft <Spec> & Check",
        "l0",
        240.0,
        99.0,
    );
    s2.document = Some("Spec \"A&B\"".to_owned());

    let steps = vec![
        mk_step("s1", StepKind::Start, "", "Start", "l0", 100.0, 124.0),
        s2,
        mk_step(
            "s3",
            StepKind::Subprocess,
            "",
            "Run Sub-Audit & Log",
            "l0",
            520.0,
            99.0,
        ),
        mk_step(
            "s4",
            StepKind::Decision,
            "",
            "Pass <QA>?",
            "l1",
            360.0,
            249.0,
        ),
        mk_step(
            "s5",
            StepKind::Process,
            "2",
            "Release & Archive",
            "l1",
            660.0,
            249.0,
        ),
        mk_step("s6", StepKind::End, "", "End", "l1", 840.0, 274.0),
    ];

    let mk_line = |id: &str,
                   from_step: &str,
                   from_side: Side,
                   to_step: &str,
                   to_side: Side,
                   label: Option<&str>,
                   via: Vec<Point>| Line {
        id: id.to_owned(),
        from: End {
            step: from_step.to_owned(),
            side: from_side,
            at: 0.5,
        },
        to: End {
            step: to_step.to_owned(),
            side: to_side,
            at: 0.5,
        },
        label: label.map(ToOwned::to_owned),
        pinned: !via.is_empty(),
        via,
    };

    // Line e2 runs horizontally across y=139 (from s2 right to s3 left).
    // Line e3 runs vertically through x=420 (from s4 top to s3 top via a manual bend)
    // so it crosses e2 and guarantees a crossing hop arc.
    let lines = vec![
        mk_line("e1", "s1", Side::Right, "s2", Side::Left, None, Vec::new()),
        mk_line(
            "e2",
            "s2",
            Side::Right,
            "s3",
            Side::Left,
            Some("A & B"),
            Vec::new(),
        ),
        mk_line(
            "e3",
            "s4",
            Side::Top,
            "s3",
            Side::Top,
            Some("Retry <1>"),
            vec![Point::new(420.0, 80.0), Point::new(580.0, 80.0)],
        ),
        mk_line("e4", "s2", Side::Bottom, "s4", Side::Left, None, Vec::new()),
        mk_line(
            "e5",
            "s4",
            Side::Right,
            "s5",
            Side::Left,
            Some("Yes"),
            Vec::new(),
        ),
        mk_line("e6", "s5", Side::Right, "s6", Side::Left, None, Vec::new()),
    ];

    Flow {
        id: "stress".to_owned(),
        template: "sop".to_owned(),
        fields,
        lanes: vec![
            Lane {
                id: "l0".to_owned(),
                name: "Engineering & R&D".to_owned(),
                height: 150.0,
            },
            Lane {
                id: "l1".to_owned(),
                name: "QA <Sign-Off>".to_owned(),
                height: 150.0,
            },
        ],
        steps,
        lines,
    }
}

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

fn verify_drawio(label: &str, flow: &Flow, xml: &str) -> Result<(), String> {
    parse_xml_strict(label, xml)?;
    let mut reader = Reader::from_str(xml);
    let mut vertices = 0usize;
    let mut edges = 0usize;
    let mut has_jump_arc = false;
    let mut values = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Start(e) | Event::Empty(e)) if e.name().as_ref() == b"mxCell" => {
                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    let val = attr
                        .normalized_value(XmlVersion::Implicit1_0)
                        .map_err(|err| format!("{label}: attribute decode error: {err}"))?;
                    if key == b"vertex" && val == "1" {
                        vertices += 1;
                    } else if key == b"edge" && val == "1" {
                        edges += 1;
                    } else if key == b"style" && val.contains("jumpStyle=arc") {
                        has_jump_arc = true;
                    } else if key == b"value" && !val.is_empty() {
                        values.push(val.into_owned());
                    }
                }
            }
            Ok(_) => {}
            Err(err) => return Err(format!("{label}: XML error: {err}")),
        }
    }

    check(
        vertices >= flow.steps.len() + flow.lanes.len(),
        format!("{label}: too few vertices ({vertices})"),
    )?;
    check(
        edges == flow.lines.len(),
        format!(
            "{label}: expected {} edges, found {edges}",
            flow.lines.len()
        ),
    )?;
    check(
        flow.lines.is_empty() || has_jump_arc,
        format!("{label}: expected jumpStyle=arc on connectors"),
    )?;
    for step in &flow.steps {
        check(
            values.iter().any(|v| v == &step.text),
            format!("{label}: missing step text {:?}", step.text),
        )?;
        if let Some(ref doc) = step.document {
            check(
                values.iter().any(|v| v == doc),
                format!("{label}: missing document text {doc:?}"),
            )?;
        }
    }
    Ok(())
}

fn read_core_title(label: &str, xml: &str) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    let mut in_title = false;
    let mut collected = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => return Ok(collected),
            Ok(Event::Start(e)) if e.name().as_ref() == b"dc:title" => {
                in_title = true;
                collected.clear();
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"dc:title" => {
                in_title = false;
            }
            Ok(Event::Text(t)) if in_title => {
                let part = t
                    .decode()
                    .map_err(|e| format!("{label}: core text decode: {e}"))?;
                collected.push_str(part.as_ref());
            }
            Ok(Event::GeneralRef(r)) if in_title => {
                let entity = r
                    .decode()
                    .map_err(|e| format!("{label}: core ref decode: {e}"))?;
                if let Some(resolved) = resolve_predefined_entity(entity.as_ref()) {
                    collected.push_str(resolved);
                } else {
                    return Err(format!("{label}: unknown entity &{entity}; in dc:title"));
                }
            }
            Ok(_) => {}
            Err(e) => return Err(format!("{label}: core XML error: {e}")),
        }
    }
}

fn verify_vsdx(label: &str, flow: &Flow, bytes: &[u8], expect_hops: bool) -> Result<(), String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("{label}: invalid zip: {e}"))?;
    let mut saw_page1 = false;
    let mut saw_pages = false;
    let mut saw_windows = false;
    let mut saw_line_jump_code = false;
    let mut saw_print_fit = false;
    let mut saw_core = false;
    let mut saw_title_border = false;
    let mut lane_divider_count = 0usize;
    let mut connect_count = 0usize;
    let mut master_shape_count = 0usize;
    let mut shape_count = 0usize;
    let frame = frame_of(flow);
    let expected_pw = (frame.width + 48.0) / 96.0;
    let expected_ph = (frame.height + 48.0) / 96.0;
    let mut page_width_in: Option<f64> = None;
    let mut page_height_in: Option<f64> = None;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("{label}: zip read error: {e}"))?;
        let name = entry.name().to_owned();
        check(
            name != "docProps/thumbnail.emf" && name != "docProps/custom.xml",
            format!("{label}: starter metadata part not stripped: {name}"),
        )?;

        let is_xml_part = Path::new(&name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xml") || ext.eq_ignore_ascii_case("rels"));
        if is_xml_part {
            let mut content = String::new();
            entry
                .read_to_string(&mut content)
                .map_err(|e| format!("{label}: UTF-8 error in {name}: {e}"))?;
            parse_xml_strict(&format!("{label}:{name}"), &content)?;

            if name == "[Content_Types].xml" {
                check(
                    !content.contains("/docProps/custom.xml"),
                    format!("{label}: [Content_Types].xml still references custom.xml"),
                )?;
            } else if name == "docProps/core.xml" {
                saw_core = true;
                if let Some(title) = flow.fields.get("title")
                    && !title.is_empty()
                {
                    let actual = read_core_title(label, &content)?;
                    check(
                        actual == *title,
                        format!("{label}: docProps/core.xml dc:title {actual:?} != {title:?}"),
                    )?;
                }
            } else if name == "visio/pages/pages.xml" {
                saw_pages = true;
                if content.contains("LineJumpCode") && content.contains("LineJumpStyle") {
                    saw_line_jump_code = true;
                }
                if content.contains("PrintFitOnPages")
                    && content.contains("PrintPagesAcross")
                    && content.contains("PrintPagesDown")
                {
                    saw_print_fit = true;
                }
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
                                    page_width_in = v.parse::<f64>().ok();
                                } else if n == "PageHeight" {
                                    page_height_in = v.parse::<f64>().ok();
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(e) => return Err(format!("{label}: pages.xml error: {e}")),
                    }
                }
            } else if name == "visio/windows.xml" {
                saw_windows = true;
                check(
                    content.contains("<ShowPageBreaks>0</ShowPageBreaks>"),
                    format!("{label}: visio/windows.xml must disable ShowPageBreaks"),
                )?;
            } else if name == "visio/pages/page1.xml" {
                saw_page1 = true;
                if content.contains(r#"V="title-border""#) {
                    saw_title_border = true;
                }
                lane_divider_count = content.matches(r#"V="lane-divider""#).count();
                let mut reader = Reader::from_str(&content);
                loop {
                    match reader.read_event() {
                        Ok(Event::Eof) => break,
                        Ok(Event::Start(e) | Event::Empty(e)) => {
                            let tag = e.name();
                            if tag.as_ref() == b"Connect" {
                                connect_count += 1;
                            } else if tag.as_ref() == b"Shape" {
                                shape_count += 1;
                                if e.attributes()
                                    .flatten()
                                    .any(|a| a.key.as_ref() == b"Master")
                                {
                                    master_shape_count += 1;
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(e) => return Err(format!("{label}: page1.xml error: {e}")),
                    }
                }
            }
        }
    }

    check(saw_page1, format!("{label}: missing visio/pages/page1.xml"))?;
    check(saw_pages, format!("{label}: missing visio/pages/pages.xml"))?;
    check(saw_windows, format!("{label}: missing visio/windows.xml"))?;
    check(saw_core, format!("{label}: missing docProps/core.xml"))?;
    check(
        saw_print_fit,
        format!("{label}: expected PrintFitOnPages/PrintPagesAcross/PrintPagesDown in pages.xml"),
    )?;
    check(
        page_width_in.is_some_and(|w| (w - expected_pw).abs() < 0.02)
            && page_height_in.is_some_and(|h| (h - expected_ph).abs() < 0.02),
        format!(
            "{label}: page size ({page_width_in:?} x {page_height_in:?}) != expected ({expected_pw:.3} x {expected_ph:.3}) with 24px sheet margin"
        ),
    )?;
    check(
        saw_title_border,
        format!("{label}: missing 52px title-border chrome shape"),
    )?;
    check(
        lane_divider_count == flow.lanes.len(),
        format!(
            "{label}: expected {} lane-divider shapes, found {lane_divider_count}",
            flow.lanes.len()
        ),
    )?;
    check(
        shape_count >= flow.steps.len() + flow.lines.len(),
        format!("{label}: unexpectedly low shape count {shape_count}"),
    )?;
    check(
        master_shape_count >= 2 + flow.lanes.len() + flow.steps.len() + flow.lines.len(),
        format!(
            "{label}: expected native Visio master shapes for CFF, lanes, steps, and lines, found {master_shape_count}"
        ),
    )?;
    check(
        connect_count == flow.lines.len() * 2,
        format!(
            "{label}: expected {} Connect records, found {connect_count}",
            flow.lines.len() * 2
        ),
    )?;
    if expect_hops {
        check(
            saw_line_jump_code,
            format!("{label}: expected native Visio LineJumpCode/LineJumpStyle in pages.xml"),
        )?;
    }
    Ok(())
}

pub(crate) fn verify_exports_and_parse(out_dir: Option<&Path>) -> Result<(), String> {
    let cases = [
        ("sample", sample_flow(), false),
        ("stress", stress_flow(), true),
    ];
    for (name, flow, expect_hops) in cases {
        flow.check_invariants()?;

        let paths = route_all_lines(&flow);
        check(
            paths.len() == flow.lines.len(),
            format!("{name}: routed path count mismatch"),
        )?;
        for (line, path) in flow.lines.iter().zip(&paths) {
            check(
                is_orthogonal(path),
                format!("{name}: line {} is not orthogonal: {path:?}", line.id),
            )?;
            let from_step = flow
                .steps
                .iter()
                .find(|s| s.id == line.from.step)
                .ok_or_else(|| format!("{name}: missing from step"))?;
            let to_step = flow
                .steps
                .iter()
                .find(|s| s.id == line.to.step)
                .ok_or_else(|| format!("{name}: missing to step"))?;
            let expected_start = end_point(from_step, &line.from);
            let expected_end = end_point(to_step, &line.to);
            let first = path
                .first()
                .ok_or_else(|| format!("{name}: empty path for {}", line.id))?;
            let last = path
                .last()
                .ok_or_else(|| format!("{name}: empty path for {}", line.id))?;
            check(
                first.distance(expected_start) < 0.5 && last.distance(expected_end) < 0.5,
                format!("{name}: line {} endpoints drifted from anchors", line.id),
            )?;
        }

        let hops = line_hops(&paths);
        if expect_hops {
            let total_hops: usize = hops.iter().map(Vec::len).sum();
            check(
                total_hops > 0,
                format!("{name}: expected crossing hops on stress fixture, found 0"),
            )?;
        }

        let json = write_flow_json(&flow).map_err(|e| format!("{name}: write_flow_json: {e}"))?;
        let reparsed = parse_flow_json(&json).map_err(|e| format!("{name}: reparse: {e}"))?;
        check(
            reparsed == flow,
            format!("{name}: JSON round-trip mismatch"),
        )?;

        let drawio = write_drawio(&flow);
        verify_drawio(&format!("{name}.drawio"), &flow, &drawio)?;

        let vsdx = write_vsdx(&flow).map_err(|e| format!("{name}: write_vsdx: {e}"))?;
        verify_vsdx(&format!("{name}.vsdx"), &flow, &vsdx, expect_hops)?;

        if let Some(dir) = out_dir {
            fs::create_dir_all(dir).map_err(|e| format!("create_dir_all: {e}"))?;
            fs::write(dir.join(format!("{name}.json")), &json)
                .map_err(|e| format!("write {name}.json: {e}"))?;
            fs::write(dir.join(format!("{name}.drawio")), &drawio)
                .map_err(|e| format!("write {name}.drawio: {e}"))?;
            fs::write(dir.join(format!("{name}.vsdx")), &vsdx)
                .map_err(|e| format!("write {name}.vsdx: {e}"))?;
        }
    }

    let bad_inputs = [
        (
            "empty lanes",
            r#"{"id":"x","template":"sop","lanes":[],"steps":[],"lines":[]}"#,
        ),
        (
            "duplicate lane id",
            r#"{"id":"x","template":"sop","lanes":[{"id":"l1","name":"A","height":150},{"id":"l1","name":"B","height":150}],"steps":[],"lines":[]}"#,
        ),
        (
            "duplicate step id",
            r#"{"id":"x","template":"sop","lanes":[{"id":"l1","name":"A","height":150}],"steps":[{"id":"s1","number":"1","kind":"process","text":"A","lane":"l1","x":100,"y":100,"width":120,"height":80},{"id":"s1","number":"2","kind":"process","text":"B","lane":"l1","x":300,"y":100,"width":120,"height":80}],"lines":[]}"#,
        ),
        (
            "missing line endpoint",
            r#"{"id":"x","template":"sop","lanes":[{"id":"l1","name":"A","height":150}],"steps":[{"id":"s1","number":"1","kind":"process","text":"A","lane":"l1","x":100,"y":100,"width":120,"height":80}],"lines":[{"id":"e1","from":{"step":"s1","side":"right","at":0.5},"to":{"step":"ghost","side":"left","at":0.5}}]}"#,
        ),
        (
            "self-loop line",
            r#"{"id":"x","template":"sop","lanes":[{"id":"l1","name":"A","height":150}],"steps":[{"id":"s1","number":"1","kind":"process","text":"A","lane":"l1","x":100,"y":100,"width":120,"height":80}],"lines":[{"id":"e1","from":{"step":"s1","side":"right","at":0.5},"to":{"step":"s1","side":"left","at":0.5}}]}"#,
        ),
        (
            "duplicate directed line",
            r#"{"id":"x","template":"sop","lanes":[{"id":"l1","name":"A","height":150}],"steps":[{"id":"s1","number":"1","kind":"process","text":"A","lane":"l1","x":100,"y":100,"width":120,"height":80},{"id":"s2","number":"2","kind":"process","text":"B","lane":"l1","x":300,"y":100,"width":120,"height":80}],"lines":[{"id":"e1","from":{"step":"s1","side":"right","at":0.5},"to":{"step":"s2","side":"left","at":0.5}},{"id":"e2","from":{"step":"s1","side":"bottom","at":0.5},"to":{"step":"s2","side":"top","at":0.5}}]}"#,
        ),
        (
            "duplicate line id",
            r#"{"id":"x","template":"sop","lanes":[{"id":"l1","name":"A","height":150}],"steps":[{"id":"s1","number":"1","kind":"process","text":"A","lane":"l1","x":100,"y":100,"width":120,"height":80},{"id":"s2","number":"2","kind":"process","text":"B","lane":"l1","x":300,"y":100,"width":120,"height":80}],"lines":[{"id":"e1","from":{"step":"s1","side":"right","at":0.5},"to":{"step":"s2","side":"left","at":0.5}},{"id":"e1","from":{"step":"s2","side":"left","at":0.5},"to":{"step":"s1","side":"right","at":0.5}}]}"#,
        ),
    ];
    for (case_name, raw) in bad_inputs {
        check(
            parse_flow_json(raw).is_err(),
            format!("parse_flow_json accepted invalid input ({case_name})"),
        )?;
    }

    Ok(())
}
