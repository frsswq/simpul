use std::collections::HashSet;
use std::io::{Cursor, Read as _};
use std::time::{Duration, Instant};

use flow_core::{
    End, FlowError, History, OccupiedSegment, Point, Rect, BRAND_LOGO, Side, StepKind, add_lane,
    add_line, add_step, connect_toward, frame_of, line_hops, move_lane, move_step, new_flow,
    orthogonal_path, parse_flow_json, path_through, quick_add, remove_items, remove_lane, renumber,
    resize_step, route_all_lines, route_orthogonal_avoiding, sample_flow, set_bends, set_document,
    set_field, set_label, set_lanes, step_toward, svg_path_with_hops, unpin, write_drawio,
    write_flow_json, write_vsdx,
};
use quick_xml::Reader;
use quick_xml::events::Event;
use zip::ZipArchive;

fn is_orthogonal(points: &[Point]) -> bool {
    points
        .windows(2)
        .all(|pair| (pair[0].x - pair[1].x).abs() < 1e-6 || (pair[0].y - pair[1].y).abs() < 1e-6)
}

#[test]
fn move_step_pins_and_updates_lane() {
    let sample = sample_flow();
    let moved = move_step(&sample, "3", Point::new(500.0, 420.0));
    let step = moved
        .steps
        .iter()
        .find(|s| s.id == "3")
        .expect("step 3 exists");
    assert_eq!(step.x, 500.0);
    assert_eq!(step.y, 420.0);
    assert_eq!(step.lane, "l2");
    assert!(step.pinned);
}

#[test]
fn remove_step_removes_connected_lines() {
    let sample = sample_flow();
    let ids = HashSet::from(["4".to_owned()]);
    let pruned = remove_items(&sample, &ids);
    assert!(!pruned.steps.iter().any(|s| s.id == "4"));
    assert!(
        !pruned
            .lines
            .iter()
            .any(|l| l.from.step == "4" || l.to.step == "4")
    );
}

#[test]
fn add_line_prevents_duplicates_and_self_loops() {
    let sample = sample_flow();
    let (same, line_id) = add_line(
        &sample,
        End {
            step: "1".to_owned(),
            side: Side::Right,
            at: 0.5,
        },
        End {
            step: "2".to_owned(),
            side: Side::Left,
            at: 0.5,
        },
    );
    assert!(line_id.is_none());
    assert_eq!(same, sample);

    let (self_loop, self_id) = add_line(
        &sample,
        End {
            step: "1".to_owned(),
            side: Side::Right,
            at: 0.5,
        },
        End {
            step: "1".to_owned(),
            side: Side::Left,
            at: 0.5,
        },
    );
    assert!(self_id.is_none());
    assert_eq!(self_loop, sample);
}

#[test]
fn lane_reorder_moves_steps_with_their_lane() {
    let sample = sample_flow();
    let a = sample.lanes[0].clone();
    let b = sample.lanes[1].clone();
    let c = sample.lanes[2].clone();
    let reordered = set_lanes(&sample, vec![c, a.clone(), b.clone()]);
    let before = sample.steps.iter().find(|s| s.id == "5").expect("step 5");
    let after = reordered
        .steps
        .iter()
        .find(|s| s.id == "5")
        .expect("step 5");
    assert_eq!(after.y, before.y - a.height - b.height);

    let moved_up = move_lane(&sample, 2, -1);
    assert_eq!(moved_up.lanes[1].id, "l2");
    assert_eq!(moved_up.lanes[2].id, "l1");
}

#[test]
fn add_and_remove_lane_behaves_correctly() {
    let sample = sample_flow();
    let with_lane = add_lane(&sample, "Audit");
    assert_eq!(with_lane.lanes.len(), 4);
    assert_eq!(with_lane.lanes[3].name, "Audit");

    let removed = remove_lane(&sample, "l1");
    assert_eq!(removed.lanes.len(), 2);
    assert!(!removed.steps.iter().any(|s| s.lane == "l1"));
    assert!(
        !removed
            .lines
            .iter()
            .any(|l| l.from.step == "3" || l.to.step == "3" || l.from.step == "4")
    );
}

#[test]
fn quick_add_and_connect_toward() {
    let sample = sample_flow();
    let (added_flow, added_id) = quick_add(&sample, "6", Side::Right, StepKind::Process);
    let added_id = added_id.expect("new step created");
    let added = added_flow
        .steps
        .iter()
        .find(|s| s.id == added_id)
        .expect("added step");
    let from = sample.steps.iter().find(|s| s.id == "6").expect("step 6");
    assert_eq!(added.lane, from.lane);
    assert!(added.x > from.x + from.width);
    let line = added_flow.lines.last().expect("line added");
    assert_eq!(line.from.step, "6");
    assert_eq!(line.from.side, Side::Right);
    assert_eq!(line.to.step, added.id);
    assert_eq!(line.to.side, Side::Left);

    let (down_flow, down_id) = quick_add(&sample, "1", Side::Bottom, StepKind::Decision);
    let down_step = down_flow
        .steps
        .iter()
        .find(|s| s.id == down_id.as_deref().unwrap_or(""))
        .expect("down step");
    assert_eq!(down_step.kind, StepKind::Decision);
    assert_eq!(down_step.lane, "l1");

    // Below last lane does nothing
    let (noop, noop_id) = quick_add(&sample, "5", Side::Bottom, StepKind::Process);
    assert!(noop_id.is_none());
    assert_eq!(noop, sample);

    // Connect toward existing step
    let without_c = remove_items(&sample, &HashSet::from(["c".to_owned()]));
    assert_eq!(
        step_toward(&without_c, "3", Side::Right).map(|s| s.id.as_str()),
        Some("4")
    );
    let (reconnected, line_id) = connect_toward(&without_c, "3", Side::Right);
    assert!(line_id.is_some());
    let last = reconnected.lines.last().expect("line");
    assert_eq!(last.from.step, "3");
    assert_eq!(last.to.step, "4");
    assert_eq!(last.to.side, Side::Left);
}

#[test]
fn quick_add_avoids_overlap() {
    let sample = sample_flow();
    let (first, _) = quick_add(&sample, "6", Side::Right, StepKind::Process);
    let (second, second_id) = quick_add(&first, "6", Side::Right, StepKind::Process);
    let s1 = first.steps.last().expect("s1");
    let s2 = second
        .steps
        .iter()
        .find(|s| s.id == second_id.as_deref().unwrap_or(""))
        .expect("s2");
    assert!(s2.x >= s1.x + s1.width);
}

#[test]
fn numbering_rules_and_renumber_in_flow_order() {
    let sample = sample_flow();
    let (with_dec, dec_id) = quick_add(&sample, "6", Side::Right, StepKind::Decision);
    let dec = with_dec
        .steps
        .iter()
        .find(|s| s.id == dec_id.as_deref().unwrap_or(""))
        .expect("decision");
    assert_eq!(dec.number, "");

    let (with_proc, proc_id) = add_step(&with_dec, StepKind::Process, Point::new(500.0, 500.0));
    let proc_step = with_proc
        .steps
        .iter()
        .find(|s| s.id == proc_id)
        .expect("process");
    assert_eq!(proc_step.number, "6");

    let mut shuffled = sample.clone();
    for step in &mut shuffled.steps {
        step.number = if step.kind == StepKind::Process {
            "9".to_owned()
        } else {
            "x".to_owned()
        };
    }
    let numbered = renumber(&shuffled);
    let pairs: Vec<(&str, &str)> = numbered
        .steps
        .iter()
        .map(|s| (s.id.as_str(), s.number.as_str()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("1", ""),
            ("2", "1"),
            ("3", "2"),
            ("4", ""),
            ("5", "3"),
            ("6", ""),
        ]
    );
}

#[test]
fn resize_clamps_minimum_and_pins() {
    let sample = sample_flow();
    let resized = resize_step(&sample, "3", Rect::new(470.0, 240.0, 160.0, 100.0));
    let step = resized.steps.iter().find(|s| s.id == "3").expect("step 3");
    assert_eq!(step.x, 470.0);
    assert_eq!(step.width, 160.0);
    assert_eq!(step.height, 100.0);
    assert!(step.pinned);

    let clamped = resize_step(&sample, "3", Rect::new(470.0, 240.0, 10.0, 5.0));
    let small = clamped.steps.iter().find(|s| s.id == "3").expect("step 3");
    assert_eq!(small.width, 40.0);
    assert_eq!(small.height, 24.0);
}

#[test]
fn orthogonal_routing_and_bends() {
    let facing = orthogonal_path(
        Point::new(0.0, 0.0),
        Side::Right,
        Point::new(100.0, 50.0),
        Side::Left,
        None,
    );
    assert_eq!(
        facing,
        vec![
            Point::new(0.0, 0.0),
            Point::new(50.0, 0.0),
            Point::new(50.0, 50.0),
            Point::new(100.0, 50.0),
        ]
    );

    let behind = orthogonal_path(
        Point::new(100.0, 0.0),
        Side::Right,
        Point::new(0.0, 80.0),
        Side::Left,
        None,
    );
    assert!(is_orthogonal(&behind));
    assert_eq!(behind[1], Point::new(120.0, 0.0));
    assert_eq!(behind[behind.len() - 2], Point::new(-20.0, 80.0));

    let same_top = orthogonal_path(
        Point::new(300.0, 200.0),
        Side::Top,
        Point::new(0.0, 100.0),
        Side::Top,
        None,
    );
    assert_eq!(
        same_top,
        vec![
            Point::new(300.0, 200.0),
            Point::new(300.0, 80.0),
            Point::new(0.0, 80.0),
            Point::new(0.0, 100.0),
        ]
    );

    let via = vec![Point::new(50.0, 0.0), Point::new(50.0, 90.0)];
    let routed = path_through(
        Point::new(0.0, 10.0),
        Side::Right,
        &via,
        Point::new(100.0, 90.0),
        Side::Left,
    );
    assert!(is_orthogonal(&routed));
}

#[test]
fn line_hops_detect_crossings_and_ignore_touches() {
    let level = vec![Point::new(0.0, 50.0), Point::new(100.0, 50.0)];
    let upright = vec![Point::new(50.0, 0.0), Point::new(50.0, 100.0)];
    let hops = line_hops(&[level.clone(), upright.clone()]);
    assert_eq!(hops[0].len(), 0);
    assert_eq!(hops[1].len(), 1);
    assert_eq!(hops[1][0].segment, 0);
    assert_eq!(hops[1][0].at, Point::new(50.0, 50.0));

    let svg = svg_path_with_hops(&upright, &hops[1]);
    assert!(svg.contains("A4 4 0 0 1 50 54"));

    let touching = vec![Point::new(100.0, 0.0), Point::new(100.0, 100.0)];
    let no_hops = line_hops(&[level, touching]);
    assert_eq!(no_hops[0].len(), 0);
    assert_eq!(no_hops[1].len(), 0);
}

#[test]
fn json_round_trip_and_validation() {
    let sample = sample_flow();
    let json = write_flow_json(&sample).expect("serialize");
    let parsed = parse_flow_json(&json).expect("parse back");
    assert_eq!(parsed, sample);

    // Reject dangling line reference
    let mut bad = sample.clone();
    bad.steps.retain(|s| s.id != "6");
    let bad_json = write_flow_json(&bad).expect("serialize bad");
    let err = parse_flow_json(&bad_json).expect_err("must reject missing step");
    assert!(matches!(err, FlowError::Validation(_)));
}

#[test]
fn history_undo_redo_works() {
    let sample = sample_flow();
    let mut history = History::new(sample.clone());
    assert!(!history.can_undo());
    assert!(!history.can_redo());

    let renamed = set_field(history.current(), "title", "Updated".to_owned());
    assert!(history.push(renamed));
    assert!(history.can_undo());
    assert_eq!(
        history.current().fields.get("title").map(String::as_str),
        Some("Updated")
    );

    assert!(history.undo());
    assert_eq!(
        history.current().fields.get("title").map(String::as_str),
        Some("Request Review")
    );
    assert!(history.can_redo());

    assert!(history.redo());
    assert_eq!(
        history.current().fields.get("title").map(String::as_str),
        Some("Updated")
    );
}

#[test]
fn drawio_export_contains_frame_steps_numbers_docs_and_lines() {
    let sample = sample_flow();
    let xml = write_drawio(&sample);
    assert!(xml.starts_with(r#"<mxfile host="flowchart-editor">"#));
    assert!(xml.contains(r#"id="title" value="Request Review""#));
    assert!(xml.contains(r#"id="code" value="SOP-01.02.03""#));
    assert!(xml.contains("data:image/svg+xml,"));
    assert!(xml.contains(r#"id="lane-l0" value="Requester""#));
    assert!(xml.contains(r#"id="step-2" value="Prepare request""#));
    assert!(xml.contains(r#"id="number-2" value="2""#));
    assert!(!xml.contains(r#"id="number-1""#));
    assert!(!xml.contains(r#"id="number-4""#));
    assert!(xml.contains(r#"id="document-2" value="Request form""#));
    assert!(xml.contains(r#"id="line-d" value="Yes""#));
    assert!(xml.contains("jumpStyle=arc;jumpSize=8;"));
}

#[test]
fn vsdx_export_glues_lines_cleans_metadata_and_escapes_text() {
    let mut flow = sample_flow();
    flow = set_field(&flow, "title", r#"A & B <"C">"#.to_owned());
    flow = set_document(&flow, "3", Some("Checklist".to_owned()));
    flow = set_label(&flow, "a", Some("Go".to_owned()));
    flow = set_bends(
        &flow,
        "e",
        &[Point::new(740.0, 80.0), Point::new(360.0, 80.0)],
    );
    let unpinned = unpin(&flow, "e");
    assert_eq!(
        unpinned
            .lines
            .iter()
            .find(|l| l.id == "e")
            .expect("e")
            .via
            .len(),
        0
    );

    let bytes = write_vsdx(&flow).expect("write vsdx");
    let mut archive = ZipArchive::new(Cursor::new(bytes)).expect("open zip");

    // [Content_Types].xml must be first
    assert_eq!(
        archive.by_index(0).expect("entry 0").name(),
        "[Content_Types].xml"
    );

    // No thumbnail or custom.xml
    assert!(archive.by_name("docProps/thumbnail.emf").is_err());
    assert!(archive.by_name("docProps/custom.xml").is_err());

    let mut page_xml = String::new();
    archive
        .by_name("visio/pages/page1.xml")
        .expect("page1.xml")
        .read_to_string(&mut page_xml)
        .expect("read page1");

    // Parse page1.xml structurally with quick-xml to validate well-formed XML & glue counts
    let mut reader = Reader::from_str(&page_xml);
    let mut connect_count = 0usize;
    let mut found_title_text = false;
    let mut in_text = false;
    let mut current_text = String::new();
    loop {
        match reader.read_event().expect("valid page1.xml") {
            Event::Eof => break,
            Event::Empty(e) if e.name().as_ref() == b"Connect" => {
                connect_count += 1;
            }
            Event::Start(e) if e.name().as_ref() == b"Text" => {
                in_text = true;
                current_text.clear();
            }
            Event::Text(t) if in_text => {
                let decoded = t
                    .xml_content(quick_xml::XmlVersion::Implicit1_0)
                    .expect("decode text");
                current_text.push_str(&decoded);
            }
            Event::GeneralRef(r) if in_text => {
                let name = r.decode().expect("decode entity");
                match name.as_ref() {
                    "amp" => current_text.push('&'),
                    "lt" => current_text.push('<'),
                    "gt" => current_text.push('>'),
                    "quot" => current_text.push('"'),
                    "apos" => current_text.push('\''),
                    other => panic!("unexpected XML entity: &{other};"),
                }
            }
            Event::End(e) if e.name().as_ref() == b"Text" => {
                if current_text == r#"A & B <"C">"# {
                    found_title_text = true;
                }
                in_text = false;
            }
            _ => {}
        }
    }
    assert_eq!(connect_count, flow.lines.len() * 2);
    assert!(found_title_text, "title text must round-trip through XML");

    // Clean metadata in docProps
    let mut core_xml = String::new();
    archive
        .by_name("docProps/core.xml")
        .expect("core.xml")
        .read_to_string(&mut core_xml)
        .expect("read core");
    assert!(!core_xml.contains("creator"));
    assert!(!core_xml.contains("lastModifiedBy"));
    assert!(!core_xml.contains("Company"));

    // Parse pages.xml structurally and verify line jump settings
    let mut pages_xml = String::new();
    archive
        .by_name("visio/pages/pages.xml")
        .expect("pages.xml")
        .read_to_string(&mut pages_xml)
        .expect("read pages");
    let mut pages_reader = Reader::from_str(&pages_xml);
    let mut found_cells: HashSet<(String, String)> = HashSet::new();
    loop {
        match pages_reader.read_event().expect("valid pages.xml") {
            Event::Eof => break,
            Event::Empty(e) if e.name().as_ref() == b"Cell" => {
                let mut n = None;
                let mut v = None;
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == b"N" {
                        n = attr
                            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .ok()
                            .map(std::borrow::Cow::into_owned);
                    } else if attr.key.as_ref() == b"V" {
                        v = attr
                            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .ok()
                            .map(std::borrow::Cow::into_owned);
                    }
                }
                if let (Some(n), Some(v)) = (n, v) {
                    found_cells.insert((n, v));
                }
            }
            _ => {}
        }
    }
    assert!(found_cells.contains(&("LineJumpCode".to_owned(), "4".to_owned())));
    assert!(found_cells.contains(&("LineJumpStyle".to_owned(), "1".to_owned())));
    assert!(found_cells.contains(&("PageLineJumpDirX".to_owned(), "1".to_owned())));
    assert!(found_cells.contains(&("PageLineJumpDirY".to_owned(), "2".to_owned())));
}

#[test]
fn obstacle_aware_router_routes_around_blocking_step() {
    let start_rect = Rect::new(160.0, 100.0, 120.0, 80.0);
    let blocker = Rect::new(360.0, 100.0, 120.0, 80.0);
    let end_rect = Rect::new(560.0, 100.0, 120.0, 80.0);
    let obstacles = [start_rect, blocker, end_rect];

    let path = route_orthogonal_avoiding(
        Point::new(280.0, 140.0),
        Side::Right,
        Point::new(560.0, 140.0),
        Side::Left,
        &obstacles,
        &[],
    );
    assert!(is_orthogonal(&path));
    for pair in path.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let min_x = a.x.min(b.x);
        let max_x = a.x.max(b.x);
        let min_y = a.y.min(b.y);
        let max_y = a.y.max(b.y);
        let cuts_blocker = if (a.y - b.y).abs() < 0.5 {
            a.y > blocker.y
                && a.y < blocker.bottom()
                && max_x > blocker.x
                && min_x < blocker.right()
        } else {
            a.x > blocker.x
                && a.x < blocker.right()
                && max_y > blocker.y
                && min_y < blocker.bottom()
        };
        assert!(!cuts_blocker, "routed path cut through blocker: {path:?}");
    }
}

#[test]
fn router_separates_parallel_tracks_from_occupied_segments() {
    let start = Point::new(280.0, 140.0);
    let end = Point::new(560.0, 260.0);
    let first = route_orthogonal_avoiding(start, Side::Right, end, Side::Left, &[], &[]);
    let occupied: Vec<OccupiedSegment> = first
        .windows(2)
        .filter_map(|p| OccupiedSegment::from_points(p[0], p[1]))
        .collect();
    let second = route_orthogonal_avoiding(start, Side::Right, end, Side::Left, &[], &occupied);
    assert!(is_orthogonal(&second));
    assert_ne!(first, second, "second line should pick a separate track");
}

#[test]
fn path_through_preserves_orthogonality_for_all_bend_cases() {
    let one_bend = path_through(
        Point::new(100.0, 120.0),
        Side::Right,
        &[Point::new(200.0, 100.0)],
        Point::new(300.0, 220.0),
        Side::Left,
    );
    assert!(is_orthogonal(&one_bend));

    let horiz_interior = path_through(
        Point::new(100.0, 150.0),
        Side::Right,
        &[Point::new(180.0, 90.0), Point::new(320.0, 90.0)],
        Point::new(400.0, 200.0),
        Side::Left,
    );
    assert!(is_orthogonal(&horiz_interior));
}

#[test]
fn boundary_clamping_and_lane_auto_growth() {
    let sample = sample_flow();
    let clamped = move_step(&sample, "2", Point::new(10.0, 5.0));
    let step2 = clamped.steps.iter().find(|s| s.id == "2").expect("step 2");
    assert!(step2.x >= 140.0, "step x must stay right of lane header");
    assert!(step2.y >= 72.0, "step y must stay below title bar");

    let lane0_height_before = sample.lanes[0].height;
    let step3_y_before = sample.steps.iter().find(|s| s.id == "3").expect("step 3").y;
    let grown = move_step(&sample, "2", Point::new(300.0, 170.0));
    assert!(grown.lanes[0].height > lane0_height_before);
    let step3_y_after = grown.steps.iter().find(|s| s.id == "3").expect("step 3").y;
    assert_eq!(
        step3_y_after - step3_y_before,
        grown.lanes[0].height - lane0_height_before
    );
}

#[test]
fn lane_reorder_resets_cross_lane_bends_and_keeps_same_lane_bends() {
    let mut flow = sample_flow();
    flow = set_bends(
        &flow,
        "a",
        &[Point::new(270.0, 139.0), Point::new(270.0, 139.0)],
    );
    flow = set_bends(
        &flow,
        "b",
        &[Point::new(360.0, 220.0), Point::new(440.0, 220.0)],
    );

    let swapped = move_lane(&flow, 0, 1);
    let line_a = swapped.lines.iter().find(|l| l.id == "a").expect("line a");
    let line_b = swapped.lines.iter().find(|l| l.id == "b").expect("line b");
    assert!(line_a.pinned, "same-lane line keeps its bends");
    assert!(
        (line_a.via[0].y - (139.0 + 150.0)).abs() < 0.5,
        "same-lane bends shift with their lane"
    );
    assert!(
        !line_b.pinned,
        "cross-lane line resets stale bends on reorder"
    );
    assert_eq!(line_b.via.len(), 0);

    for path in route_all_lines(&swapped) {
        assert!(is_orthogonal(&path));
    }
}

#[test]
fn history_coalesces_rapid_text_edits_in_same_group() {
    let sample = sample_flow();
    let mut history = History::new(sample);
    let t0 = Instant::now();
    let window = Duration::from_millis(1200);

    let f1 = set_field(history.current(), "title", "A".to_owned());
    assert!(history.push_coalesced("field:title", f1, t0, window));
    let f2 = set_field(history.current(), "title", "AB".to_owned());
    assert!(history.push_coalesced("field:title", f2, t0 + Duration::from_millis(200), window));
    let f3 = set_field(history.current(), "title", "ABC".to_owned());
    assert!(history.push_coalesced("field:title", f3, t0 + Duration::from_millis(400), window));

    assert!(history.undo());
    assert_eq!(
        history.current().fields.get("title").map(String::as_str),
        Some("Request Review")
    );
    assert!(!history.can_undo());
}

#[test]
fn brand_logo_paths_parse_cleanly_and_new_flow_has_template_frame() {
    for path in BRAND_LOGO.paths {
        let polys = flow_core::svg_path::path_polygons(path).expect("logo path parses");
        assert!(!polys.is_empty(), "logo path must yield polygons");
    }
    let fresh = new_flow("sop");
    assert_eq!(fresh.lanes.len(), 3);
    let frame = frame_of(&fresh);
    assert!(frame.width >= 528.0);
    assert!(frame.height > 450.0);
}
