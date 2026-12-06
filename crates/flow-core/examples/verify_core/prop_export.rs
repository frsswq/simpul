//! Generative export and round-trip property tests for `.vsdx`, `.drawio`, `.json`, and `.svg`
//! covering historical bugs `2b9bacc`, `b642009`, `95ce455`, `7d00cf6`, and `1fa1349`.

use std::io::{Cursor, Read as _};
use std::path::Path;

use flow_core::{
    Flow, frame_of, load_flow_bytes, new_flow, parse_flow_json, write_drawio, write_flow_json,
    write_svg, write_vsdx,
};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use zip::ZipArchive;

use crate::check;
use crate::properties::{Rng, gen_valid_flow};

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
