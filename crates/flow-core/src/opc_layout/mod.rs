//! Off-Page Connector badge placement: one vertical column of badges per page margin.
//!
//! Badges sit in the left or right page gutter, outside the grid. To keep a crowded page clean:
//!
//! 1. Each step side spreads its markers over separate ports (distinct corners on a decision).
//! 2. A connector that has a clear straight run to the margin keeps its badge level with its
//!    port. A connector blocked by other shapes takes a planned three-segment path: out of the
//!    step, vertical in the gap next to it, then straight to a badge placed above or below the
//!    blocking shapes. Farther steps take the outer positions, so these paths nest and never
//!    cross.
//! 3. All badges on one margin keep a minimum pitch, stay inside their swimlane when it has
//!    room, and never leave the swimlane area of the page.
//! 4. A planned path that still meets a shape, a badge, or an earlier connector falls back to the
//!    obstacle-avoiding router.

use std::collections::HashMap;

use crate::anchors::end_point_step_at;
use crate::geometry::{ComputedLayout, LaneLayout, document_box_rect, document_stack_back_rect};
use crate::model::{DocumentStyle, Flow, Point, Rect, Side, StepKind};
use crate::pagination::{OffPageConnector, OffPageDirection};
use crate::route::{OccupiedSegment, route_orthogonal_avoiding, segment_hits_any_obstacle};

mod place;

use self::place::{
    Lean, Slot, badge_run_label_x, blocking_band, center_range, overlaps, place_margin,
};

/// World-space geometry for one rendered horizontal Off-Page Reference badge
/// (home-plate pentagon pointing in the flow direction) and its connecting arrow.
#[derive(Debug, Clone)]
pub struct OpcBadgeLayout {
    pub tag: String,
    pub page_ref: String,
    pub line_label: Option<String>,
    pub badge_rect: Rect,
    /// Five vertices of the horizontal home-plate pentagon pointing in the flow direction.
    pub pentagon: [Point; 5],
    /// Center point for the bold alphabetic tag (`A`, `B`, ...) inside the flat body.
    pub tag_center: Point,
    /// Center point for the `"p. N"` caption below the flat bottom edge.
    pub page_ref_center: Point,
    /// Routed orthogonal polyline from source to target.
    pub connector_path: Vec<Point>,
    /// Label anchor above the connector segment when `line_label` is present.
    pub label_center: Point,
}

/// Horizontal Off-Page Reference badge dimensions (width, height, pointed nose length).
pub(crate) const OPC_BADGE_WIDTH: f64 = 34.0;
pub(crate) const OPC_BADGE_HEIGHT: f64 = 26.0;
pub(crate) const OPC_BADGE_TIP: f64 = 11.0;
/// Height of the `p. N` caption below a badge.
pub(crate) const OPC_CAPTION_HEIGHT: f64 = 12.0;
/// Vertical distance between the centers of two stacked badges (badge, caption, and clear gap).
pub(crate) const OPC_STACK_PITCH: f64 = 44.0;
/// Clear vertical margin between a badge stack and the swimlane edges.
pub(crate) const OPC_LANE_MARGIN: f64 = 8.0;
/// Width of the page gutter reserved on each side that has at least one badge.
const OPC_GUTTER: f64 = 96.0;
/// Horizontal clearance between the gutter edge of the page frame and the badge.
const OPC_EDGE_INSET: f64 = 18.0;
/// Clearance between a planned connector run and the shapes it passes.
const RUN_CLEARANCE: f64 = 12.0;
/// Length of the stub out of a step before a planned connector turns vertical.
const GAP_STUB: f64 = 16.0;
/// Length of the reserved straight run in front of each badge.
const ENTRY_RUN: f64 = 40.0;

/// Return whether an Off-Page Connector belongs in the right margin (`true`) or left margin (`false`).
pub(crate) fn is_opc_on_right(opc: &OffPageConnector) -> bool {
    (opc.direction == OffPageDirection::Outgoing && opc.is_forward)
        || (opc.direction == OffPageDirection::Incoming && !opc.is_forward)
}

/// Return `(left_gutter, right_gutter)` world-pixel expansion required by Off-Page Connectors.
pub fn opc_gutters(connectors: &[OffPageConnector]) -> (f64, f64) {
    let has_right = connectors.iter().any(is_opc_on_right);
    let has_left = connectors.iter().any(|opc| !is_opc_on_right(opc));
    (
        if has_left { OPC_GUTTER } else { 0.0 },
        if has_right { OPC_GUTTER } else { 0.0 },
    )
}

/// Extra vertical space a swimlane row needs below it so blocked runs can clear their shapes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RowShortfall {
    pub lane_id: String,
    pub track: u16,
    pub px: f64,
}

/// Ports on one side of a step for `count` markers, ordered top to bottom.
fn side_ports(kind: StepKind, rect: Rect, side: Side, count: usize) -> Vec<(Side, Point)> {
    if kind == StepKind::Decision {
        let vertex = |s: Side| (s, end_point_step_at(kind, rect, s, 0.5));
        return match count {
            0 => Vec::new(),
            1 => vec![vertex(side)],
            2 => vec![vertex(side), vertex(Side::Bottom)],
            3 => vec![vertex(Side::Top), vertex(side), vertex(Side::Bottom)],
            // More markers: the top and bottom vertices, plus distinct points spread along the
            // two edges of the side (never two markers on one point).
            n => {
                let middle = n - 2;
                let mut ports = vec![vertex(Side::Top)];
                ports.extend((0..middle).map(|j| {
                    let frac = 0.2 + 0.6 * (j as f64 + 0.5) / middle as f64;
                    (side, end_point_step_at(kind, rect, side, frac))
                }));
                ports.push(vertex(Side::Bottom));
                ports
            }
        };
    }
    (0..count)
        .map(|j| {
            let frac = (j as f64 + 1.0) / (count as f64 + 1.0);
            (side, end_point_step_at(kind, rect, side, frac))
        })
        .collect()
}

struct PlacedBadges<'a> {
    shapes: Vec<(&'a str, Rect)>,
    placed: Vec<Option<(Slot, f64)>>,
    route_order: Vec<usize>,
    shortfalls: Vec<RowShortfall>,
}

fn opc_badge_x(on_right: bool, frame_width: f64, lane_header_r: f64) -> f64 {
    if on_right {
        frame_width - OPC_BADGE_WIDTH - OPC_EDGE_INSET
    } else {
        lane_header_r + OPC_EDGE_INSET
    }
}

/// Compute badge positions and any swimlane row shortfalls using only step/lane geometry
/// (no connector routing required).
fn place_slots<'a>(
    flow: &'a Flow,
    lanes: &[LaneLayout],
    step_rects: &HashMap<String, Rect>,
    connectors: &[OffPageConnector],
    frame_width: f64,
    left_gutter: f64,
) -> PlacedBadges<'a> {
    let mut shortfalls: Vec<RowShortfall> = Vec::new();
    if connectors.is_empty() {
        return PlacedBadges {
            shapes: Vec::new(),
            placed: Vec::new(),
            route_order: Vec::new(),
            shortfalls,
        };
    }
    let shift = |r: Rect| Rect::new(r.x + left_gutter, r.y, r.width, r.height);
    let lane_header_r = lanes.first().map_or(128.0, |lane| lane.header.right());
    let badge_x = |on_right: bool| opc_badge_x(on_right, frame_width, lane_header_r);

    // Shapes a connector must avoid: every step and its document callouts, keyed by owner.
    let mut shapes: Vec<(&'a str, Rect)> = Vec::with_capacity(flow.steps.len() * 2);
    for step in &flow.steps {
        let Some(&rect) = step_rects.get(&step.id) else {
            continue;
        };
        shapes.push((step.id.as_str(), shift(rect)));
        if step.kind.allows_document() && step.document.is_some() {
            shapes.push((
                step.id.as_str(),
                shift(document_box_rect(rect, step.document.as_deref())),
            ));
            if step.document_style == DocumentStyle::Multiple {
                shapes.push((
                    step.id.as_str(),
                    shift(document_stack_back_rect(rect, step.document.as_deref())),
                ));
            }
        }
    }
    let others = |own: &str| -> Vec<Rect> {
        shapes
            .iter()
            .filter(|(id, _)| *id != own)
            .map(|(_, r)| *r)
            .collect()
    };

    // 1. Ports and leans: spread the markers of each step side over distinct ports, then decide
    // whether each badge can sit level with its port or must clear blocking shapes.
    let mut side_members: Vec<((&str, bool), Vec<usize>)> = Vec::new();
    for (i, opc) in connectors.iter().enumerate() {
        let key = (opc.local_step_id.as_str(), is_opc_on_right(opc));
        match side_members.iter_mut().find(|(k, _)| *k == key) {
            Some((_, members)) => members.push(i),
            None => side_members.push((key, vec![i])),
        }
    }
    let step_kinds: HashMap<&str, StepKind> =
        flow.steps.iter().map(|s| (s.id.as_str(), s.kind)).collect();
    let mut slots: Vec<Slot> = Vec::with_capacity(connectors.len());
    for ((step_id, on_right), members) in &side_members {
        let Some(rect) = step_rects.get(*step_id).copied().map(shift) else {
            continue;
        };
        let kind = step_kinds
            .get(step_id)
            .copied()
            .unwrap_or(StepKind::Process);
        let side = if *on_right { Side::Right } else { Side::Left };
        let ports = side_ports(kind, rect, side, members.len());
        let lane_id = connectors[members[0]].lane.as_str();
        let (lane_idx, lane_lo, lane_hi) = lanes
            .iter()
            .enumerate()
            .find(|(_, l)| l.id == lane_id)
            .map_or((usize::MAX, rect.y, rect.bottom()), |(k, l)| {
                (k, l.rect.y, l.rect.bottom())
            });
        let edge = badge_x(*on_right) + if *on_right { 0.0 } else { OPC_BADGE_WIDTH };
        let reach = (edge - if *on_right { rect.right() } else { rect.x }).abs();
        let blockers = others(step_id);
        for (port_order, (&index, &(port_side, port))) in members.iter().zip(&ports).enumerate() {
            let (lean, want) = match port_side {
                Side::Top => (Lean::Above, port.y - GAP_STUB),
                Side::Bottom => (Lean::Below, port.y + GAP_STUB),
                Side::Left | Side::Right => {
                    let dir = if *on_right { 1.0 } else { -1.0 };
                    let gap_x = port.x + dir * GAP_STUB;
                    match blocking_band(&blockers, gap_x, edge, port.y) {
                        None => (Lean::Level, port.y),
                        // Provisional; step 2 alternates blocked slots above and below.
                        Some((top, _)) => (Lean::Above, top - RUN_CLEARANCE),
                    }
                }
            };
            slots.push(Slot {
                index,
                on_right: *on_right,
                port,
                port_side,
                reach,
                port_order,
                lane_idx,
                lane_lo,
                lane_hi,
                lean,
                want,
                step_rect: rect,
                step_kind: kind,
                track: connectors[index].track,
            });
        }
    }

    // 2. Blocked runs from one row alternate from the outside in: the farthest step above, the
    // next farthest below, and so on, so that nearer steps get the inner positions.
    let mut blocked: Vec<usize> = (0..slots.len())
        .filter(|&k| {
            matches!(slots[k].port_side, Side::Left | Side::Right) && slots[k].lean == Lean::Above
        })
        .collect();
    blocked.sort_by(|&a, &b| {
        let (sa, sb) = (slots[a], slots[b]);
        sa.on_right
            .cmp(&sb.on_right)
            .then(sa.lane_idx.cmp(&sb.lane_idx))
            .then(sa.port.y.total_cmp(&sb.port.y))
            .then(sb.reach.total_cmp(&sa.reach))
    });
    let mut rank = 0usize;
    let (mut used_above, mut used_below) = (0usize, 0usize);
    for (pos, &k) in blocked.iter().enumerate() {
        let same_row = pos > 0 && {
            let p = slots[blocked[pos - 1]];
            let s = slots[k];
            p.on_right == s.on_right
                && p.lane_idx == s.lane_idx
                && (p.port.y - s.port.y).abs() < 1.0
        };
        if same_row {
            rank += 1;
        } else {
            rank = 0;
            used_above = 0;
            used_below = 0;
        }
        let s = slots[k];
        let dir = if s.on_right { 1.0 } else { -1.0 };
        let edge = badge_x(s.on_right) + if s.on_right { 0.0 } else { OPC_BADGE_WIDTH };
        let own = connectors[s.index].local_step_id.as_str();
        let Some((top, bottom)) =
            blocking_band(&others(own), s.port.x + dir * GAP_STUB, edge, s.port.y)
        else {
            continue;
        };
        let (above_y, below_y) = (top - RUN_CLEARANCE, bottom + RUN_CLEARANCE);
        let (lo, hi) = center_range(s.lane_lo, s.lane_hi);
        // Room for one more badge above (stacking upward) or below (stacking downward).
        let above_ok = above_y - used_above as f64 * OPC_STACK_PITCH >= lo;
        let below_end = below_y + used_below as f64 * OPC_STACK_PITCH;
        let below_ok = below_end <= hi;
        let go_above = above_ok && (rank.is_multiple_of(2) || !below_ok);
        if go_above {
            used_above += 1;
        } else {
            used_below += 1;
            if !below_ok {
                shortfalls.push(RowShortfall {
                    lane_id: connectors[s.index].lane.clone(),
                    track: s.track,
                    px: below_end - hi,
                });
            }
        }
        slots[k].lean = if go_above { Lean::Above } else { Lean::Below };
        slots[k].want = if go_above { above_y } else { below_y };
    }

    // 3. Order each margin top to bottom and place the badges. Within a band, `Above` badges of
    // farther steps go outermost (top), `Below` badges of farther steps go outermost (bottom).
    let mut placed: Vec<Option<(Slot, f64)>> = vec![None; connectors.len()];
    let mut route_order: Vec<usize> = Vec::with_capacity(connectors.len());
    for on_right in [true, false] {
        let mut margin: Vec<Slot> = slots
            .iter()
            .copied()
            .filter(|s| s.on_right == on_right)
            .collect();
        margin.sort_by(|a, b| {
            let lean_rank = |l: Lean| match l {
                Lean::Above => 0,
                Lean::Level => 1,
                Lean::Below => 2,
            };
            a.lane_idx
                .cmp(&b.lane_idx)
                .then(a.want.total_cmp(&b.want))
                .then(lean_rank(a.lean).cmp(&lean_rank(b.lean)))
                .then(match a.lean {
                    Lean::Above => b.reach.total_cmp(&a.reach),
                    Lean::Below => a.reach.total_cmp(&b.reach),
                    Lean::Level => a.port_order.cmp(&b.port_order),
                })
                .then(a.index.cmp(&b.index))
        });
        let area_hi = lanes.last().map_or(f64::MAX, |l| l.rect.bottom());
        let (mut centers, overflows) = place_margin(&margin, area_hi);
        for (lane_idx, px) in overflows {
            if let Some(lane) = lanes.get(lane_idx) {
                let last = lane.track_ys.len().saturating_sub(1);
                shortfalls.push(RowShortfall {
                    lane_id: lane.id.clone(),
                    track: last.min(usize::from(u16::MAX)) as u16,
                    px,
                });
            }
        }
        // Snap a level badge onto its port when it is only a few pixels off and the stack
        // pitch still holds, so a fixed corner (decision vertex) gets a straight run.
        for k in 0..margin.len() {
            let s = margin[k];
            let target = s.port.y;
            if s.lean != Lean::Level || (centers[k] - target).abs() >= 4.0 {
                continue;
            }
            let fits = centers
                .iter()
                .enumerate()
                .all(|(j, &c)| j == k || (c - target).abs() >= OPC_STACK_PITCH - 0.5);
            if fits {
                centers[k] = target;
            }
        }
        for (s, y) in margin.iter().zip(centers) {
            placed[s.index] = Some((*s, y));
        }
        // Route level runs first, then planned paths from the nearest step outward.
        let mut order: Vec<Slot> = margin;
        order.sort_by(|a, b| {
            (a.lean != Lean::Level)
                .cmp(&(b.lean != Lean::Level))
                .then(a.reach.total_cmp(&b.reach))
        });
        route_order.extend(order.iter().map(|s| s.index));
    }

    PlacedBadges {
        shapes,
        placed,
        route_order,
        shortfalls,
    }
}

/// Return rows needing extra space below them for blocked badge runs without running connector A*.
pub(crate) fn badge_row_shortfalls(
    flow: &Flow,
    lanes: &[LaneLayout],
    step_rects: &HashMap<String, Rect>,
    connectors: &[OffPageConnector],
    frame_width: f64,
    left_gutter: f64,
) -> Vec<RowShortfall> {
    place_slots(
        flow,
        lanes,
        step_rects,
        connectors,
        frame_width,
        left_gutter,
    )
    .shortfalls
}

/// Compute flow-direction Off-Page Reference pentagons and their connectors for every badge on
/// a page. The result has one entry per connector, in the same order as `connectors`.
pub fn compute_opc_layouts(
    flow: &Flow,
    layout: &ComputedLayout,
    connectors: &[OffPageConnector],
    frame_width: f64,
    left_gutter: f64,
) -> Vec<OpcBadgeLayout> {
    if connectors.is_empty() {
        return Vec::new();
    }
    let lane_header_r = layout
        .frame
        .lanes
        .first()
        .map_or(128.0, |lane| lane.header.right());
    let badge_x = |on_right: bool| opc_badge_x(on_right, frame_width, lane_header_r);
    let PlacedBadges {
        shapes,
        placed,
        route_order,
        ..
    } = place_slots(
        flow,
        &layout.lanes,
        &layout.step_rects,
        connectors,
        frame_width,
        left_gutter,
    );
    let others = |own: &str| -> Vec<Rect> {
        shapes
            .iter()
            .filter(|(id, _)| *id != own)
            .map(|(_, r)| *r)
            .collect()
    };

    // 4. Connectors: a planned path when it is clear, otherwise the obstacle-avoiding router.
    let badge_cells: Vec<Option<Rect>> = placed
        .iter()
        .map(|p| {
            p.map(|(s, y)| {
                Rect::new(
                    badge_x(s.on_right),
                    y - OPC_BADGE_HEIGHT * 0.5,
                    OPC_BADGE_WIDTH,
                    OPC_BADGE_HEIGHT + OPC_CAPTION_HEIGHT,
                )
            })
        })
        .collect();
    let line_occupied: Vec<OccupiedSegment> = layout
        .line_paths
        .iter()
        .flat_map(|path| {
            path.windows(2).filter_map(|w| {
                OccupiedSegment::from_points(
                    Point::new(w[0].x + left_gutter, w[0].y),
                    Point::new(w[1].x + left_gutter, w[1].y),
                )
            })
        })
        .collect();
    let mut marker_occupied: Vec<OccupiedSegment> = Vec::new();
    // Reserve a short entry run in front of every badge so no other connector runs beside it.
    let entry_runs: Vec<Option<OccupiedSegment>> = placed
        .iter()
        .zip(&badge_cells)
        .map(|(p, cell)| {
            let ((s, y), cell) = ((*p)?, (*cell)?);
            let (edge, dir) = if s.on_right {
                (cell.x, -1.0)
            } else {
                (cell.right(), 1.0)
            };
            OccupiedSegment::from_points(Point::new(edge, y), Point::new(edge + dir * ENTRY_RUN, y))
        })
        .collect();
    let mut paths: Vec<Vec<Point>> = vec![Vec::new(); connectors.len()];
    for &i in &route_order {
        let (Some((slot, center_y)), Some(cell)) = (placed[i], badge_cells[i]) else {
            continue;
        };
        let opc = &connectors[i];
        let badge_port = Point::new(if slot.on_right { cell.x } else { cell.right() }, center_y);
        let badge_side = if slot.on_right {
            Side::Left
        } else {
            Side::Right
        };
        let mut obstacles = others(opc.local_step_id.as_str());
        obstacles.extend(
            badge_cells
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != i)
                .filter_map(|(_, r)| *r),
        );

        // Earlier connectors plus the entry runs reserved for every other badge.
        let taken: Vec<OccupiedSegment> = marker_occupied
            .iter()
            .copied()
            .chain(
                entry_runs
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != i)
                    .filter_map(|(_, r)| *r),
            )
            .collect();

        // A level run slides its port to the badge height when the side allows it, so a small
        // stack shift never leaves a kink in a straight connector.
        let port = slide_port(&slot, center_y, &obstacles, badge_port.x);
        let mut planned = match slot.port_side {
            Side::Top | Side::Bottom => vec![port, Point::new(port.x, center_y), badge_port],
            Side::Left | Side::Right if (port.y - center_y).abs() < 0.5 => vec![port, badge_port],
            Side::Left | Side::Right => {
                let dir = if slot.on_right { 1.0 } else { -1.0 };
                let gap_x = port.x + dir * GAP_STUB;
                vec![
                    port,
                    Point::new(gap_x, port.y),
                    Point::new(gap_x, center_y),
                    badge_port,
                ]
            }
        };
        let clear = planned
            .windows(2)
            .all(|w| !segment_hits_any_obstacle(w[0], w[1], &obstacles, false, false))
            && planned.windows(2).all(|w| {
                OccupiedSegment::from_points(w[0], w[1]).is_none_or(|seg| {
                    !line_occupied
                        .iter()
                        .chain(&taken)
                        .any(|o| overlaps(o, &seg))
                })
            });
        let path = if clear {
            if opc.direction == OffPageDirection::Incoming {
                planned.reverse();
            }
            planned
        } else {
            route_fallback(
                (port, slot.port_side),
                (badge_port, badge_side),
                opc.direction == OffPageDirection::Outgoing,
                &obstacles,
                &line_occupied,
                &taken,
            )
        };
        marker_occupied.extend(
            path.windows(2)
                .filter_map(|w| OccupiedSegment::from_points(w[0], w[1])),
        );
        paths[i] = path;
    }

    // 5. Badge shapes and labels, in input order.
    let mut result = Vec::with_capacity(connectors.len());
    for (i, opc) in connectors.iter().enumerate() {
        let (Some((slot, center_y)), Some(cell)) = (placed[i], badge_cells[i]) else {
            continue;
        };
        let badge_rect = Rect::new(cell.x, cell.y, OPC_BADGE_WIDTH, OPC_BADGE_HEIGHT);
        let (x0, y0, x1, y1) = (
            badge_rect.x,
            badge_rect.y,
            badge_rect.right(),
            badge_rect.bottom(),
        );
        let tip = OPC_BADGE_TIP;
        // Forward (`is_forward`) points right `[A>`; return (`!is_forward`) points left `<B]`.
        let pentagon = if opc.is_forward {
            [
                Point::new(x0, y0),
                Point::new(x1 - tip, y0),
                Point::new(x1, center_y),
                Point::new(x1 - tip, y1),
                Point::new(x0, y1),
            ]
        } else {
            [
                Point::new(x0 + tip, y0),
                Point::new(x1, y0),
                Point::new(x1, y1),
                Point::new(x0 + tip, y1),
                Point::new(x0, center_y),
            ]
        };
        let tag_cx = if opc.is_forward {
            x0 + (OPC_BADGE_WIDTH - tip * 0.65) * 0.5
        } else {
            x1 - (OPC_BADGE_WIDTH - tip * 0.65) * 0.5
        };
        let badge_port_x = if slot.on_right { x0 } else { x1 };
        let label_x = badge_run_label_x(&paths[i], badge_port_x, center_y, slot.on_right);
        result.push(OpcBadgeLayout {
            tag: opc.tag.clone(),
            page_ref: format!("p. {}", opc.remote_page),
            line_label: opc.line_label.clone(),
            badge_rect,
            pentagon,
            tag_center: Point::new(tag_cx, center_y),
            page_ref_center: Point::new(badge_rect.center().x, y1 + 7.5),
            connector_path: std::mem::take(&mut paths[i]),
            label_center: Point::new(label_x, center_y - 9.0),
        });
    }
    result
}

/// Obstacle-avoiding route between a step port and a badge port. The router always enters the
/// badge through a fixed stub, so neighboring fallbacks could share that vertical column; each
/// retry moves the badge entry point 8 px farther out, and the path that shares the fewest
/// segments with earlier connectors wins.
fn route_fallback(
    (port, port_side): (Point, Side),
    (badge_port, badge_side): (Point, Side),
    outgoing: bool,
    obstacles: &[Rect],
    line_occupied: &[OccupiedSegment],
    marker_occupied: &[OccupiedSegment],
) -> Vec<Point> {
    let occupied: Vec<OccupiedSegment> = line_occupied
        .iter()
        .chain(marker_occupied)
        .copied()
        .collect();
    let out_dir = badge_side.direction();
    // Fewest segments shared with earlier connectors wins; ties keep the earliest attempt.
    let mut best: Option<(usize, Vec<Point>)> = None;
    for attempt in 0..8 {
        let offset = f64::from(attempt) * 8.0;
        let entry = Point::new(badge_port.x + out_dir.x * offset, badge_port.y);
        let mut path = if outgoing {
            route_orthogonal_avoiding(port, port_side, entry, badge_side, obstacles, &occupied)
        } else {
            route_orthogonal_avoiding(entry, badge_side, port, port_side, obstacles, &occupied)
        };
        if attempt > 0 {
            // Extend the straight run from the entry point into the badge.
            if outgoing {
                if path
                    .last()
                    .is_some_and(|p| (p.y - badge_port.y).abs() < 0.5)
                {
                    path.pop();
                }
                path.push(badge_port);
            } else {
                if path
                    .first()
                    .is_some_and(|p| (p.y - badge_port.y).abs() < 0.5)
                {
                    path.remove(0);
                }
                path.insert(0, badge_port);
            }
        }
        let shared = path
            .windows(2)
            .filter_map(|w| OccupiedSegment::from_points(w[0], w[1]))
            .map(|seg| {
                // Sharing a segment with another marker connector weighs far more than sharing
                // one with a regular connector.
                let markers = marker_occupied.iter().filter(|o| overlaps(o, &seg)).count();
                let lines = line_occupied.iter().filter(|o| overlaps(o, &seg)).count();
                markers * 1000 + lines
            })
            .sum::<usize>();
        if shared == 0 {
            return path;
        }
        if best.as_ref().is_none_or(|(n, _)| shared < *n) {
            best = Some((shared, path));
        }
    }
    best.map_or_else(Vec::new, |(_, path)| path)
}

/// Port moved to `center_y` along a straight step side when the run there is still clear.
fn slide_port(slot: &Slot, center_y: f64, obstacles: &[Rect], badge_edge_x: f64) -> Point {
    let rect = slot.step_rect;
    let slidable = slot.lean == Lean::Level
        && slot.step_kind != StepKind::Decision
        && matches!(slot.port_side, Side::Left | Side::Right)
        && (slot.port.y - center_y).abs() >= 0.5
        && center_y >= rect.y + 10.0
        && center_y <= rect.bottom() - 10.0
        && rect.height > 1.0;
    if !slidable {
        return slot.port;
    }
    let moved = end_point_step_at(
        slot.step_kind,
        rect,
        slot.port_side,
        (center_y - rect.y) / rect.height,
    );
    let dir = if slot.on_right { 1.0 } else { -1.0 };
    if blocking_band(obstacles, moved.x + dir * GAP_STUB, badge_edge_x, center_y).is_some() {
        slot.port
    } else {
        moved
    }
}
