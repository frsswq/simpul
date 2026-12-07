//! Generative property check for Off-Page Connector badges on crowded split pages.
//!
//! Each trial packs many crossing connectors (both directions, several per row, decisions with
//! several crossings, and several sources into one destination) across a single page break and
//! checks the rendered geometry of every page.

use std::collections::HashSet;

use flow_core::{
    DocumentStyle, End, Flow, Line, OffPageDirection, Point, Rect, Step, StepKind, TextStyle,
    compute_opc_layouts, layout_flow, opc_gutters, sample_flow, split_flow_pages,
};

use crate::check;
use crate::properties::Rng;

fn step(id: String, kind: StepKind, lane: &str, col: u16) -> Step {
    Step {
        id: id.clone(),
        number: String::new(),
        kind,
        text: id,
        lane: lane.to_owned(),
        end_lane: None,
        track: 0,
        end_track: None,
        col,
        document: None,
        document_style: DocumentStyle::Single,
        style: TextStyle::default(),
    }
}

fn line(id: String, from: &str, to: &str, label: Option<&str>) -> Line {
    let end = |s: &str| End {
        step: s.to_owned(),
        side: None,
        anchor: None,
    };
    Line {
        id,
        from: end(from),
        to: end(to),
        label: label.map(ToOwned::to_owned),
        label_offset: None,
        via: Vec::new(),
        style: TextStyle::default(),
    }
}

/// Crowded two-page flow: page 1 holds columns `0..4`, page 2 holds columns `5..9`.
fn crowded_flow(rng: &mut Rng) -> Flow {
    let mut flow = sample_flow();
    let lanes: Vec<String> = flow.lanes.iter().map(|l| l.id.clone()).collect();
    let kinds = [StepKind::Process, StepKind::Decision, StepKind::Subprocess];
    let mut steps: Vec<Step> = Vec::new();
    for lane in &lanes {
        for col in (0..4).chain(5..9) {
            if rng.usize(4) != 0 {
                steps.push(step(format!("s{lane}-{col}"), *rng.pick(&kinds), lane, col));
            }
        }
    }
    let left: Vec<String> = steps
        .iter()
        .filter(|s| s.col < 4)
        .map(|s| s.id.clone())
        .collect();
    let right: Vec<String> = steps
        .iter()
        .filter(|s| s.col >= 5)
        .map(|s| s.id.clone())
        .collect();
    let mut lines = Vec::new();
    let mut pairs: HashSet<(String, String)> = HashSet::new();
    if !left.is_empty() && !right.is_empty() {
        for k in 0..(4 + rng.usize(10)) {
            let (a, b) = if rng.usize(4) == 0 {
                (rng.pick(&right).clone(), rng.pick(&left).clone())
            } else {
                (rng.pick(&left).clone(), rng.pick(&right).clone())
            };
            if pairs.insert((a.clone(), b.clone())) {
                let label = [None, Some("Yes"), Some("No")][rng.usize(3)];
                lines.push(line(format!("x{k}"), &a, &b, label));
            }
        }
    }
    flow.steps = steps;
    flow.lines = lines;
    flow.page_breaks = Some(vec![4]);
    flow
}

/// `true` when an axis-aligned segment passes through the interior of `r`.
fn segment_enters(a: Point, b: Point, r: Rect) -> bool {
    let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
    let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
    x1 > r.x + 1.0 && x0 < r.right() - 1.0 && y1 > r.y + 1.0 && y0 < r.bottom() - 1.0
}

/// `true` when two axis-aligned segments run along the same line and share some length.
fn collinear_overlap(a: (Point, Point), b: (Point, Point)) -> bool {
    let horizontal = |s: (Point, Point)| (s.0.y - s.1.y).abs() < 0.5;
    let vertical = |s: (Point, Point)| (s.0.x - s.1.x).abs() < 0.5;
    if horizontal(a) && horizontal(b) && (a.0.y - b.0.y).abs() < 1.0 {
        let lo = a.0.x.min(a.1.x).max(b.0.x.min(b.1.x));
        let hi = a.0.x.max(a.1.x).min(b.0.x.max(b.1.x));
        return hi - lo > 1.0;
    }
    if vertical(a) && vertical(b) && (a.0.x - b.0.x).abs() < 1.0 {
        let lo = a.0.y.min(a.1.y).max(b.0.y.min(b.1.y));
        let hi = a.0.y.max(a.1.y).min(b.0.y.max(b.1.y));
        return hi - lo > 1.0;
    }
    false
}

/// Number of proper crossings (a horizontal segment crossing a vertical one away from ends).
fn crossings(path_a: &[Point], path_b: &[Point]) -> usize {
    let mut count = 0;
    for seg_a in path_a.windows(2) {
        for seg_b in path_b.windows(2) {
            let is_h = |s: &[Point]| (s[0].y - s[1].y).abs() < 0.5;
            let is_v = |s: &[Point]| (s[0].x - s[1].x).abs() < 0.5;
            let (horiz, vert) = if is_h(seg_a) && is_v(seg_b) {
                (seg_a, seg_b)
            } else if is_h(seg_b) && is_v(seg_a) {
                (seg_b, seg_a)
            } else {
                continue;
            };
            let (hx0, hx1) = (horiz[0].x.min(horiz[1].x), horiz[0].x.max(horiz[1].x));
            let (vy0, vy1) = (vert[0].y.min(vert[1].y), vert[0].y.max(vert[1].y));
            if vert[0].x > hx0 + 1.0
                && vert[0].x < hx1 - 1.0
                && horiz[0].y > vy0 + 1.0
                && horiz[0].y < vy1 - 1.0
            {
                count += 1;
            }
        }
    }
    count
}

/// Property: on crowded pages every badge stays inside its own swimlane, badges never overlap,
/// marker connectors stay orthogonal, never pass through a shape, and never share a segment.
pub(crate) fn prop_opc_crowded_pages(rng: &mut Rng) -> Result<(), String> {
    let mut total_crossings = 0usize;
    let mut total_markers = 0usize;
    for trial in 0..60 {
        let flow = crowded_flow(rng);
        if flow.check_invariants().is_err() {
            continue;
        }
        for page in split_flow_pages(&flow, 6) {
            let label = format!("opc crowded trial {trial} page {}", page.page_number);
            let opcs = &page.off_page_connectors;
            if opcs.is_empty() {
                continue;
            }
            total_markers += opcs.len();
            let incoming: Vec<_> = opcs
                .iter()
                .filter(|o| o.direction == OffPageDirection::Incoming)
                .map(|o| (o.local_step_id.as_str(), o.remote_page))
                .collect();
            let unique: HashSet<_> = incoming.iter().collect();
            check(
                unique.len() == incoming.len(),
                format!("{label}: two Incoming markers for one destination"),
            )?;

            let layout = layout_flow(&page.flow);
            let (lg, rg) = opc_gutters(opcs);
            let badges =
                compute_opc_layouts(&page.flow, &layout, opcs, layout.frame.width + lg + rg, lg);
            check(
                badges.len() == opcs.len(),
                format!("{label}: badge count mismatch"),
            )?;
            // A lane must keep its badges when every lane on that margin can hold its count.
            let capacity = |h: f64| ((h - 2.0 * 8.0 - 26.0 - 12.0) / 44.0).floor() as i64 + 1;
            let mut per_margin: std::collections::HashMap<(&str, bool), i64> =
                std::collections::HashMap::new();
            for opc in opcs {
                let right = (opc.direction == OffPageDirection::Outgoing && opc.is_forward)
                    || (opc.direction == OffPageDirection::Incoming && !opc.is_forward);
                *per_margin.entry((opc.lane.as_str(), right)).or_insert(0) += 1;
            }
            let all_fit = per_margin.iter().all(|((lane_id, _), &n)| {
                layout
                    .lanes
                    .iter()
                    .find(|l| l.id == *lane_id)
                    .is_some_and(|l| n <= capacity(l.rect.height))
            });
            let area_top = layout.lanes.first().map_or(0.0, |l| l.rect.y);
            let area_bottom = layout.lanes.last().map_or(0.0, |l| l.rect.bottom());
            // The swimlane area holds every badge unless one margin has more badges than it fits.
            let area_fits = [true, false].iter().all(|&right| {
                let n: i64 = per_margin
                    .iter()
                    .filter(|((_, r), _)| *r == right)
                    .map(|(_, &n)| n)
                    .sum();
                n <= capacity(area_bottom - area_top)
            });
            for (opc, badge) in opcs.iter().zip(&badges) {
                check(
                    !area_fits
                        || (badge.badge_rect.y >= area_top - 0.5
                            && badge.badge_rect.bottom() + 12.0 <= area_bottom + 0.5),
                    format!("{label}: badge {} leaves the swimlane area", badge.tag),
                )?;
                let lane = layout.lanes.iter().find(|l| l.id == opc.lane);
                let in_lane = lane.is_some_and(|l| {
                    badge.badge_rect.y >= l.rect.y - 0.5
                        && badge.badge_rect.bottom() + 12.0 <= l.rect.bottom() + 0.5
                });
                check(
                    in_lane || !all_fit,
                    format!(
                        "{label}: badge {} {:?} leaves its swimlane",
                        badge.tag, badge.badge_rect
                    ),
                )?;
                check(
                    crate::is_orthogonal(&badge.connector_path),
                    format!("{label}: badge {} connector is not orthogonal", badge.tag),
                )?;
                for w in badge.connector_path.windows(2) {
                    for s in &page.flow.steps {
                        if s.id == opc.local_step_id {
                            continue;
                        }
                        let Some(raw) = layout.step_rect(&s.id) else {
                            continue;
                        };
                        let r = Rect::new(raw.x + lg, raw.y, raw.width, raw.height);
                        check(
                            !segment_enters(w[0], w[1], r),
                            format!(
                                "{label}: badge {} connector passes through {}",
                                badge.tag, s.id
                            ),
                        )?;
                    }
                }
            }
            for (i, a) in badges.iter().enumerate() {
                for b in &badges[i + 1..] {
                    let (ra, rb) = (a.badge_rect, b.badge_rect);
                    let overlap = ra.x < rb.right()
                        && ra.right() > rb.x
                        && ra.y < rb.bottom() + 12.0
                        && ra.bottom() + 12.0 > rb.y;
                    check(
                        !overlap,
                        format!("{label}: badges {} and {} overlap", a.tag, b.tag),
                    )?;
                    for sa in a.connector_path.windows(2) {
                        for sb in b.connector_path.windows(2) {
                            check(
                                !collinear_overlap((sa[0], sa[1]), (sb[0], sb[1])),
                                format!(
                                    "{label}: connectors of {} and {} share a segment: {:?} vs {:?}",
                                    a.tag, b.tag, a.connector_path, b.connector_path
                                ),
                            )?;
                        }
                    }
                    total_crossings += crossings(&a.connector_path, &b.connector_path);
                }
            }
        }
    }
    println!(
        "  [work] opc crowded: markers={total_markers} marker_connector_crossings={total_crossings}"
    );
    Ok(())
}
