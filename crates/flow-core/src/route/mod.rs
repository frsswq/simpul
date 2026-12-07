//! Obstacle-aware orthogonal connector routing with track separation and
//! orthogonal-preserving bend updates.

mod astar;

pub(crate) use self::astar::AstarScratch;

use crate::metrics::RouteMetrics;
use crate::model::{Point, Rect, Side};

/// How far a line goes straight out of a side before turning.
pub(crate) const STUB: f64 = 20.0;

/// Clearance kept around step obstacles when routing corridors.
pub(super) const OBSTACLE_CLEARANCE: f64 = 16.0;

/// Spacing between parallel tracks so lines do not visually merge.
pub(super) const TRACK_STEP: f64 = 12.0;

/// Inner exclusion padding on obstacle bounding boxes during segment intersection checks.
pub(super) const OBSTACLE_PAD: f64 = 4.0;

/// Minimum X and Y of the diagram body (outside lane header and title bar).
pub(crate) const BODY_MIN_X: f64 = 128.0;
pub(crate) const BODY_MIN_Y: f64 = 64.0;

/// An axis-aligned segment already used by a previously routed line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OccupiedSegment {
    pub a: Point,
    pub b: Point,
    pub horizontal: bool,
}

impl OccupiedSegment {
    pub fn from_points(a: Point, b: Point) -> Option<Self> {
        if (a.y - b.y).abs() < 0.5 && (a.x - b.x).abs() >= 1.0 {
            Some(Self {
                a,
                b,
                horizontal: true,
            })
        } else if (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() >= 1.0 {
            Some(Self {
                a,
                b,
                horizontal: false,
            })
        } else {
            None
        }
    }
}

/// The occupied segments of one routed line, with the line's two end points.
pub(crate) struct LineTrack {
    start: Point,
    end: Point,
    segments: Vec<OccupiedSegment>,
}

impl LineTrack {
    pub(crate) fn from_path(path: &[Point]) -> Option<Self> {
        let (&start, &end) = (path.first()?, path.last()?);
        let segments = path
            .windows(2)
            .filter_map(|pair| OccupiedSegment::from_points(pair[0], pair[1]))
            .collect();
        Some(Self {
            start,
            end,
            segments,
        })
    }
}

fn same_point(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5
}

/// Collect the segments that a new line from `start` to `end` must not share.
///
/// Lines that enter the same end point (fan-in) or leave the same start point
/// (fan-out) can merge into one trunk, so their segments do not block.
pub(crate) fn blocking_segments_into(
    tracks: &[LineTrack],
    start: Point,
    end: Point,
    out: &mut Vec<OccupiedSegment>,
) {
    out.clear();
    for track in tracks {
        if same_point(track.end, end) || same_point(track.start, start) {
            continue;
        }
        out.extend_from_slice(&track.segments);
    }
}

fn ahead(from: Point, dir: Point, to: Point) -> bool {
    (to.x - from.x) * dir.x + (to.y - from.y) * dir.y >= 0.0
}

/// Simple obstacle-free right-angle path from `start` on `from_side` to `end` on `to_side`.
///
/// Leaves and enters each side straight. Optional `center` shifts the middle segment.
pub fn orthogonal_path(
    start: Point,
    from_side: Side,
    end: Point,
    to_side: Side,
    center: Option<Point>,
) -> Vec<Point> {
    let dir_a = from_side.direction();
    let dir_b = to_side.direction();
    let stub_a = Point::new(start.x + dir_a.x * STUB, start.y + dir_a.y * STUB);
    let stub_b = Point::new(end.x + dir_b.x * STUB, end.y + dir_b.y * STUB);

    let points: Vec<Point> = if from_side == to_side {
        let outer = |u: f64, v: f64| -> f64 {
            if matches!(from_side, Side::Right | Side::Bottom) {
                u.max(v)
            } else {
                u.min(v)
            }
        };
        if from_side.is_horizontal() {
            let mid_x = center.map_or_else(|| outer(stub_a.x, stub_b.x), |c| c.x);
            vec![
                start,
                Point::new(mid_x, start.y),
                Point::new(mid_x, end.y),
                end,
            ]
        } else {
            let mid_y = center.map_or_else(|| outer(stub_a.y, stub_b.y), |c| c.y);
            vec![
                start,
                Point::new(start.x, mid_y),
                Point::new(end.x, mid_y),
                end,
            ]
        }
    } else if from_side.is_horizontal() && to_side.is_horizontal() {
        let mid_x = center.map_or_else(|| f64::midpoint(stub_a.x, stub_b.x), |c| c.x);
        if ahead(start, dir_a, Point::new(mid_x, start.y))
            && ahead(end, dir_b, Point::new(mid_x, end.y))
        {
            vec![
                start,
                Point::new(mid_x, start.y),
                Point::new(mid_x, end.y),
                end,
            ]
        } else {
            let mid_y = center.map_or_else(
                || {
                    if (start.y - end.y).abs() < f64::EPSILON {
                        start.y - 40.0
                    } else {
                        f64::midpoint(start.y, end.y)
                    }
                },
                |c| c.y,
            );
            vec![
                start,
                stub_a,
                Point::new(stub_a.x, mid_y),
                Point::new(stub_b.x, mid_y),
                stub_b,
                end,
            ]
        }
    } else if !from_side.is_horizontal() && !to_side.is_horizontal() {
        let mid_y = center.map_or_else(|| f64::midpoint(stub_a.y, stub_b.y), |c| c.y);
        if ahead(start, dir_a, Point::new(start.x, mid_y))
            && ahead(end, dir_b, Point::new(end.x, mid_y))
        {
            vec![
                start,
                Point::new(start.x, mid_y),
                Point::new(end.x, mid_y),
                end,
            ]
        } else {
            let mid_x = center.map_or_else(
                || {
                    if (start.x - end.x).abs() < f64::EPSILON {
                        start.x + 60.0
                    } else {
                        f64::midpoint(start.x, end.x)
                    }
                },
                |c| c.x,
            );
            vec![
                start,
                stub_a,
                Point::new(mid_x, stub_a.y),
                Point::new(mid_x, stub_b.y),
                stub_b,
                end,
            ]
        }
    } else if from_side.is_horizontal() {
        let corner = Point::new(end.x, start.y);
        if ahead(start, dir_a, corner) && ahead(end, dir_b, corner) {
            vec![start, corner, end]
        } else {
            vec![start, stub_a, Point::new(stub_a.x, stub_b.y), stub_b, end]
        }
    } else {
        let corner = Point::new(start.x, end.y);
        if ahead(start, dir_a, corner) && ahead(end, dir_b, corner) {
            vec![start, corner, end]
        } else {
            vec![start, stub_a, Point::new(stub_b.x, stub_a.y), stub_b, end]
        }
    };

    simplify(&points)
}

/// Obstacle-aware orthogonal router using A* on a visibility channel grid.
///
/// Routes around `obstacles`, minimizes bends, avoids sharing tracks with `occupied`
/// segments from earlier lines, and preserves straight side exits and entries.
pub fn route_orthogonal_avoiding(
    start: Point,
    from_side: Side,
    end: Point,
    to_side: Side,
    obstacles: &[Rect],
    occupied: &[OccupiedSegment],
) -> Vec<Point> {
    route_orthogonal_avoiding_with_metrics(
        start, from_side, end, to_side, obstacles, occupied, None,
    )
}

/// Obstacle-aware orthogonal router that also accumulates deterministic [`RouteMetrics`].
pub(crate) fn route_orthogonal_avoiding_with_metrics(
    start: Point,
    from_side: Side,
    end: Point,
    to_side: Side,
    obstacles: &[Rect],
    occupied: &[OccupiedSegment],
    metrics: Option<&mut RouteMetrics>,
) -> Vec<Point> {
    let mut scratch = AstarScratch::default();
    route_orthogonal_avoiding_with_scratch(
        start,
        from_side,
        end,
        to_side,
        obstacles,
        occupied,
        metrics,
        &mut scratch,
    )
}

pub(crate) fn route_orthogonal_avoiding_with_scratch(
    start: Point,
    from_side: Side,
    end: Point,
    to_side: Side,
    obstacles: &[Rect],
    occupied: &[OccupiedSegment],
    mut metrics: Option<&mut RouteMetrics>,
    scratch: &mut AstarScratch,
) -> Vec<Point> {
    // Fast path: if the simple orthogonal path hits no obstacles, stays in bounds,
    // and shares no track with earlier lines, keep its clean minimal geometry.
    let simple = orthogonal_path(start, from_side, end, to_side, None);
    if path_is_clean(&simple, obstacles, occupied) {
        if let Some(m) = metrics.as_deref_mut() {
            m.fast_path_hits += 1;
        }
        return simple;
    }

    let dir_a = from_side.direction();
    let dir_b = to_side.direction();
    let stub_a = Point::new(start.x + dir_a.x * STUB, start.y + dir_a.y * STUB);
    let stub_b = Point::new(end.x + dir_b.x * STUB, end.y + dir_b.y * STUB);

    astar::build_channel_grid_into(start, stub_a, end, stub_b, obstacles, occupied, scratch);
    let Some(start_ix) = astar::nearest_index(&scratch.xs, stub_a.x) else {
        return simple;
    };
    let Some(start_iy) = astar::nearest_index(&scratch.ys, stub_a.y) else {
        return simple;
    };
    let Some(goal_ix) = astar::nearest_index(&scratch.xs, stub_b.x) else {
        return simple;
    };
    let Some(goal_iy) = astar::nearest_index(&scratch.ys, stub_b.y) else {
        return simple;
    };

    let Some(channel_pts) = astar::astar_channel_search(
        scratch,
        start,
        end,
        (start_ix, start_iy),
        astar::side_to_dir(from_side),
        (goal_ix, goal_iy),
        astar::side_to_dir(to_side.opposite()),
        obstacles,
        occupied,
        metrics,
    ) else {
        return simple;
    };

    let mut full = Vec::with_capacity(channel_pts.len() + 2);
    full.push(start);
    full.extend(channel_pts);
    full.push(end);
    simplify(&ensure_orthogonal(&full))
}

fn path_is_clean(path: &[Point], obstacles: &[Rect], occupied: &[OccupiedSegment]) -> bool {
    if path.len() < 2 {
        return false;
    }
    let last_seg = path.len() - 2;
    for (seg_idx, pair) in path.windows(2).enumerate() {
        let a = pair[0];
        let b = pair[1];
        if seg_idx > 0
            && seg_idx < last_seg
            && (a.x.min(b.x) < BODY_MIN_X || a.y.min(b.y) < BODY_MIN_Y)
        {
            return false;
        }
        // Check obstacle intersections (allow endpoint segments to touch their own shape edge)
        let trim_start = seg_idx == 0;
        let trim_end = seg_idx == last_seg;
        if segment_hits_any_obstacle(a, b, obstacles, trim_start, trim_end) {
            return false;
        }
        if segment_shared_overlap(a, b, occupied) > 0.5 {
            return false;
        }
    }
    true
}

pub(crate) fn segment_hits_any_obstacle(
    a: Point,
    b: Point,
    obstacles: &[Rect],
    trim_start: bool,
    trim_end: bool,
) -> bool {
    let (p1, p2) = trim_endpoints(a, b, trim_start, trim_end);
    let min_x = p1.x.min(p2.x);
    let max_x = p1.x.max(p2.x);
    let min_y = p1.y.min(p2.y);
    let max_y = p1.y.max(p2.y);

    for rect in obstacles {
        let rx0 = rect.x - OBSTACLE_PAD;
        let rx1 = rect.right() + OBSTACLE_PAD;
        let ry0 = rect.y - OBSTACLE_PAD;
        let ry1 = rect.bottom() + OBSTACLE_PAD;

        if (p1.y - p2.y).abs() < 0.5 {
            // Horizontal segment
            if p1.y > ry0 && p1.y < ry1 && max_x > rx0 && min_x < rx1 {
                return true;
            }
        } else if (p1.x - p2.x).abs() < 0.5 {
            // Vertical segment
            if p1.x > rx0 && p1.x < rx1 && max_y > ry0 && min_y < ry1 {
                return true;
            }
        }
    }
    false
}

fn trim_endpoints(a: Point, b: Point, trim_start: bool, trim_end: bool) -> (Point, Point) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = dx.hypot(dy);
    if len < 2.0 {
        return (a, b);
    }
    let trim = (OBSTACLE_PAD + 2.0).min(len * 0.35);
    let ux = dx / len;
    let uy = dy / len;
    let p1 = if trim_start {
        Point::new(a.x + ux * trim, a.y + uy * trim)
    } else {
        a
    };
    let p2 = if trim_end {
        Point::new(b.x - ux * trim, b.y - uy * trim)
    } else {
        b
    };
    (p1, p2)
}

fn segment_shared_overlap(a: Point, b: Point, occupied: &[OccupiedSegment]) -> f64 {
    let horizontal = (a.y - b.y).abs() < 0.5;
    let mut overlap = 0.0;
    for seg in occupied {
        if seg.horizontal != horizontal {
            continue;
        }
        if horizontal {
            if (a.y - seg.a.y).abs() < 2.0 {
                let lo = a.x.min(b.x).max(seg.a.x.min(seg.b.x));
                let hi = a.x.max(b.x).min(seg.a.x.max(seg.b.x));
                if hi > lo {
                    overlap += hi - lo;
                }
            }
        } else if (a.x - seg.a.x).abs() < 2.0 {
            let lo = a.y.min(b.y).max(seg.a.y.min(seg.b.y));
            let hi = a.y.max(b.y).min(seg.a.y.max(seg.b.y));
            if hi > lo {
                overlap += hi - lo;
            }
        }
    }
    overlap
}

/// Route a path through user-supplied bend points while strictly preserving orthogonality
/// on every segment even after either connected step moves.
pub fn path_through(
    start: Point,
    from_side: Side,
    via: &[Point],
    end: Point,
    to_side: Side,
) -> Vec<Point> {
    if via.is_empty() {
        return orthogonal_path(start, from_side, end, to_side, None);
    }

    let mut bends = via.to_vec();

    if bends.len() == 1 {
        let single = bends[0];
        let raw = if from_side.is_horizontal() && !to_side.is_horizontal() {
            vec![start, Point::new(end.x, start.y), end]
        } else if !from_side.is_horizontal() && to_side.is_horizontal() {
            vec![start, Point::new(start.x, end.y), end]
        } else if from_side.is_horizontal() {
            vec![
                start,
                Point::new(single.x, start.y),
                Point::new(single.x, end.y),
                end,
            ]
        } else {
            vec![
                start,
                Point::new(start.x, single.y),
                Point::new(end.x, single.y),
                end,
            ]
        };
        return simplify(&ensure_orthogonal(&raw));
    }

    // At least 2 bend points: adapt the start leg without tilting interior segments.
    let first_interior_horizontal = (bends[0].y - bends[1].y).abs() < 0.5;
    let first_interior_vertical = (bends[0].x - bends[1].x).abs() < 0.5;
    let mut prefix: Vec<Point> = vec![start];
    if from_side.is_horizontal() {
        if first_interior_vertical {
            bends[0].y = start.y;
        } else {
            let stub_x = start.x + from_side.direction().x * STUB;
            prefix.push(Point::new(stub_x, start.y));
            prefix.push(Point::new(stub_x, bends[0].y));
        }
    } else if first_interior_horizontal {
        bends[0].x = start.x;
    } else {
        let stub_y = start.y + from_side.direction().y * STUB;
        prefix.push(Point::new(start.x, stub_y));
        prefix.push(Point::new(bends[0].x, stub_y));
    }

    // Adapt the end leg without tilting interior segments.
    let last_idx = bends.len() - 1;
    let last_interior_horizontal = (bends[last_idx - 1].y - bends[last_idx].y).abs() < 0.5;
    let last_interior_vertical = (bends[last_idx - 1].x - bends[last_idx].x).abs() < 0.5;
    let mut suffix: Vec<Point> = Vec::new();
    if to_side.is_horizontal() {
        if last_interior_vertical {
            bends[last_idx].y = end.y;
        } else {
            let stub_x = end.x + to_side.direction().x * STUB;
            suffix.push(Point::new(stub_x, bends[last_idx].y));
            suffix.push(Point::new(stub_x, end.y));
        }
    } else if last_interior_horizontal {
        bends[last_idx].x = end.x;
    } else {
        let stub_y = end.y + to_side.direction().y * STUB;
        suffix.push(Point::new(bends[last_idx].x, stub_y));
        suffix.push(Point::new(end.x, stub_y));
    }
    suffix.push(end);

    let mut raw = Vec::with_capacity(prefix.len() + bends.len() + suffix.len());
    raw.extend(prefix);
    raw.extend(bends);
    raw.extend(suffix);
    simplify(&ensure_orthogonal(&raw))
}

/// Insert orthogonal corner points for any remaining diagonal segment.
fn ensure_orthogonal(points: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for &pt in points {
        if let Some(&prev) = out.last()
            && (prev.x - pt.x).abs() >= 0.01
            && (prev.y - pt.y).abs() >= 0.01
        {
            out.push(Point::new(pt.x, prev.y));
        }
        out.push(pt);
    }
    out
}

/// Remove duplicate points and collinear intermediate points.
pub fn simplify(points: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for &point in points {
        if let Some(&last) = out.last()
            && (last.x - point.x).abs() < 0.01
            && (last.y - point.y).abs() < 0.01
        {
            continue;
        }
        if out.len() >= 2 {
            let before = out[out.len() - 2];
            let last = out[out.len() - 1];
            let straight = ((before.x - last.x).abs() < 0.01 && (last.x - point.x).abs() < 0.01)
                || ((before.y - last.y).abs() < 0.01 && (last.y - point.y).abs() < 0.01);
            if straight {
                out.pop();
            }
        }
        out.push(point);
    }
    out
}
