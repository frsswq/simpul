//! Obstacle-aware orthogonal connector routing with track separation and
//! orthogonal-preserving bend updates.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::model::{Point, Rect, Side};

/// How far a line goes straight out of a side before turning.
pub const STUB: f64 = 20.0;

/// Clearance kept around step obstacles when routing corridors.
const OBSTACLE_CLEARANCE: f64 = 16.0;

/// Spacing between parallel tracks so lines do not visually merge.
const TRACK_STEP: f64 = 12.0;

/// Inner exclusion padding on obstacle bounding boxes during segment intersection checks.
const OBSTACLE_PAD: f64 = 4.0;

/// Cost penalties for A* orthogonal channel routing.
const BEND_PENALTY: f64 = 40.0;
const CROSSING_PENALTY: f64 = 15.0;
const SHARED_TRACK_BASE: f64 = 2_000.0;
const SHARED_TRACK_PER_PX: f64 = 20.0;
const FRAME_MARGIN_PENALTY: f64 = 500.0;
const OBSTACLE_PENALTY: f64 = 100_000.0;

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
    // Fast path: if the simple orthogonal path hits no obstacles, stays in bounds,
    // and shares no track with earlier lines, keep its clean minimal geometry.
    let simple = orthogonal_path(start, from_side, end, to_side, None);
    if path_is_clean(&simple, obstacles, occupied) {
        return simple;
    }

    let dir_a = from_side.direction();
    let dir_b = to_side.direction();
    let stub_a = Point::new(start.x + dir_a.x * STUB, start.y + dir_a.y * STUB);
    let stub_b = Point::new(end.x + dir_b.x * STUB, end.y + dir_b.y * STUB);

    let (xs, ys) = build_channel_grid(start, stub_a, end, stub_b, obstacles, occupied);
    let Some(start_ix) = nearest_index(&xs, stub_a.x) else {
        return simple;
    };
    let Some(start_iy) = nearest_index(&ys, stub_a.y) else {
        return simple;
    };
    let Some(goal_ix) = nearest_index(&xs, stub_b.x) else {
        return simple;
    };
    let Some(goal_iy) = nearest_index(&ys, stub_b.y) else {
        return simple;
    };

    let Some(channel_pts) = astar_channel_search(
        &xs,
        &ys,
        (start_ix, start_iy),
        side_to_dir(from_side),
        (goal_ix, goal_iy),
        side_to_dir(to_side.opposite()),
        obstacles,
        occupied,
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

fn build_channel_grid(
    start: Point,
    stub_a: Point,
    end: Point,
    stub_b: Point,
    obstacles: &[Rect],
    occupied: &[OccupiedSegment],
) -> (Vec<f64>, Vec<f64>) {
    let mut raw_x = vec![start.x, stub_a.x, end.x, stub_b.x];
    let mut raw_y = vec![start.y, stub_a.y, end.y, stub_b.y];

    let mut min_x = start.x.min(end.x);
    let mut max_x = start.x.max(end.x);
    let mut min_y = start.y.min(end.y);
    let mut max_y = start.y.max(end.y);

    for rect in obstacles {
        let left = rect.x - OBSTACLE_CLEARANCE;
        let right = rect.right() + OBSTACLE_CLEARANCE;
        let top = rect.y - OBSTACLE_CLEARANCE;
        let bottom = rect.bottom() + OBSTACLE_CLEARANCE;
        raw_x.push(left);
        raw_x.push(right);
        raw_y.push(top);
        raw_y.push(bottom);
        min_x = min_x.min(left);
        max_x = max_x.max(right);
        min_y = min_y.min(top);
        max_y = max_y.max(bottom);
    }

    // Add parallel offset tracks around already-occupied segments so later lines can separate.
    for seg in occupied {
        if seg.horizontal {
            raw_y.push(seg.a.y - TRACK_STEP);
            raw_y.push(seg.a.y + TRACK_STEP);
        } else {
            raw_x.push(seg.a.x - TRACK_STEP);
            raw_x.push(seg.a.x + TRACK_STEP);
        }
    }

    // Outer escape borders around the entire diagram.
    raw_x.push((min_x - OBSTACLE_CLEARANCE).max(BODY_MIN_X + 8.0));
    raw_x.push(max_x + OBSTACLE_CLEARANCE);
    raw_y.push((min_y - OBSTACLE_CLEARANCE).max(BODY_MIN_Y + 8.0));
    raw_y.push(max_y + OBSTACLE_CLEARANCE);

    let mut xs = dedup_coords(raw_x);
    let mut ys = dedup_coords(raw_y);

    // Add midpoints across wide corridors for natural centered routing.
    xs = add_corridor_midpoints(xs);
    ys = add_corridor_midpoints(ys);

    (xs, ys)
}

fn dedup_coords(mut values: Vec<f64>) -> Vec<f64> {
    values.retain(|v| v.is_finite());
    values.sort_by(f64::total_cmp);
    let mut out: Vec<f64> = Vec::with_capacity(values.len());
    for v in values {
        if out.last().is_none_or(|&prev| (v - prev).abs() >= 1.0) {
            out.push(v);
        }
    }
    out
}

fn add_corridor_midpoints(coords: Vec<f64>) -> Vec<f64> {
    let mut out = Vec::with_capacity(coords.len() * 2);
    for pair in coords.windows(2) {
        out.push(pair[0]);
        if pair[1] - pair[0] >= 24.0 {
            out.push(f64::midpoint(pair[0], pair[1]));
        }
    }
    if let Some(&last) = coords.last() {
        out.push(last);
    }
    out
}

fn nearest_index(coords: &[f64], target: f64) -> Option<usize> {
    coords
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - target).abs().total_cmp(&(*b - target).abs()))
        .map(|(idx, _)| idx)
}

const fn side_to_dir(side: Side) -> usize {
    match side {
        Side::Right => 0,
        Side::Left => 1,
        Side::Bottom => 2,
        Side::Top => 3,
    }
}

const fn opposite_dir(dir: usize) -> usize {
    match dir {
        0 => 1,
        1 => 0,
        2 => 3,
        _ => 2,
    }
}

#[derive(Debug, Clone, Copy)]
struct HeapEntry {
    f_score: f64,
    g_score: f64,
    state: usize,
}

impl PartialEq for HeapEntry {
    fn eq(&self, other: &Self) -> bool {
        self.f_score.to_bits() == other.f_score.to_bits() && self.state == other.state
    }
}

impl Eq for HeapEntry {}

impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .total_cmp(&self.f_score)
            .then_with(|| other.g_score.total_cmp(&self.g_score))
            .then_with(|| self.state.cmp(&other.state))
    }
}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[allow(clippy::too_many_arguments)]
fn astar_channel_search(
    xs: &[f64],
    ys: &[f64],
    start: (usize, usize),
    start_dir: usize,
    goal: (usize, usize),
    goal_dir: usize,
    obstacles: &[Rect],
    occupied: &[OccupiedSegment],
) -> Option<Vec<Point>> {
    let nx = xs.len();
    let ny = ys.len();
    let total_states = nx * ny * 4;
    let encode = |ix: usize, iy: usize, dir: usize| -> usize { (iy * nx + ix) * 4 + dir };
    let decode = |s: usize| -> (usize, usize, usize) {
        let dir = s % 4;
        let cell = s / 4;
        (cell % nx, cell / nx, dir)
    };

    let goal_pt = Point::new(xs[goal.0], ys[goal.1]);
    let mut dist = vec![f64::INFINITY; total_states];
    let mut parent = vec![usize::MAX; total_states];
    let mut heap = BinaryHeap::new();

    let start_state = encode(start.0, start.1, start_dir);
    let h0 = (xs[start.0] - goal_pt.x).abs() + (ys[start.1] - goal_pt.y).abs();
    dist[start_state] = 0.0;
    heap.push(HeapEntry {
        f_score: h0,
        g_score: 0.0,
        state: start_state,
    });

    let mut best_goal_state: Option<(usize, f64)> = None;

    while let Some(HeapEntry {
        g_score,
        state,
        f_score,
    }) = heap.pop()
    {
        if g_score > dist[state] {
            continue;
        }
        if let Some((_, best_cost)) = best_goal_state
            && f_score >= best_cost
        {
            break;
        }

        let (ix, iy, dir) = decode(state);
        if ix == goal.0 && iy == goal.1 {
            let align_penalty = if dir == goal_dir {
                0.0
            } else if dir == opposite_dir(goal_dir) {
                BEND_PENALTY * 2.0
            } else {
                BEND_PENALTY
            };
            let total = g_score + align_penalty;
            if best_goal_state.is_none_or(|(_, best)| total < best) {
                best_goal_state = Some((state, total));
            }
            continue;
        }

        let p1 = Point::new(xs[ix], ys[iy]);
        let neighbors: [(Option<usize>, Option<usize>, usize); 4] = [
            ((ix + 1 < nx).then_some(ix + 1), Some(iy), 0), // Right
            (ix.checked_sub(1), Some(iy), 1),               // Left
            (Some(ix), (iy + 1 < ny).then_some(iy + 1), 2), // Down
            (Some(ix), iy.checked_sub(1), 3),               // Up
        ];

        for (next_ix_opt, next_iy_opt, next_dir) in neighbors {
            let (Some(nix), Some(niy)) = (next_ix_opt, next_iy_opt) else {
                continue;
            };
            // Do not immediately reverse 180 degrees onto the same segment.
            if next_dir == opposite_dir(dir) {
                continue;
            }
            let p2 = Point::new(xs[nix], ys[niy]);
            let step_len = (p2.x - p1.x).abs() + (p2.y - p1.y).abs();
            let mut edge_cost = step_len;

            if next_dir != dir {
                edge_cost += BEND_PENALTY;
            }
            if segment_hits_any_obstacle(p1, p2, obstacles, false, false) {
                edge_cost += OBSTACLE_PENALTY;
            }
            let overlap = segment_shared_overlap(p1, p2, occupied);
            if overlap > 0.5 {
                edge_cost += SHARED_TRACK_BASE + overlap * SHARED_TRACK_PER_PX;
            }
            let crossings = segment_crossing_count(p1, p2, occupied);
            if crossings > 0 {
                edge_cost += f64::from(crossings) * CROSSING_PENALTY;
            }
            if p2.x < BODY_MIN_X || p2.y < BODY_MIN_Y {
                edge_cost += FRAME_MARGIN_PENALTY;
            }

            let next_g = g_score + edge_cost;
            let next_state = encode(nix, niy, next_dir);
            if next_g < dist[next_state] {
                dist[next_state] = next_g;
                parent[next_state] = state;
                let h = (p2.x - goal_pt.x).abs() + (p2.y - goal_pt.y).abs();
                heap.push(HeapEntry {
                    f_score: next_g + h,
                    g_score: next_g,
                    state: next_state,
                });
            }
        }
    }

    let (mut cur, _) = best_goal_state?;
    let mut rev_points = Vec::new();
    while cur != usize::MAX {
        let (ix, iy, _) = decode(cur);
        rev_points.push(Point::new(xs[ix], ys[iy]));
        if cur == start_state {
            break;
        }
        cur = parent[cur];
    }
    rev_points.reverse();
    Some(rev_points)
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

fn segment_crossing_count(a: Point, b: Point, occupied: &[OccupiedSegment]) -> u32 {
    let horizontal = (a.y - b.y).abs() < 0.5;
    let mut count = 0u32;
    for seg in occupied {
        if seg.horizontal == horizontal {
            continue;
        }
        if horizontal {
            let x = seg.a.x;
            let y = a.y;
            if x > a.x.min(b.x) + 1.0
                && x < a.x.max(b.x) - 1.0
                && y > seg.a.y.min(seg.b.y) + 1.0
                && y < seg.a.y.max(seg.b.y) - 1.0
            {
                count += 1;
            }
        } else {
            let x = a.x;
            let y = seg.a.y;
            if y > a.y.min(b.y) + 1.0
                && y < a.y.max(b.y) - 1.0
                && x > seg.a.x.min(seg.b.x) + 1.0
                && x < seg.a.x.max(seg.b.x) - 1.0
            {
                count += 1;
            }
        }
    }
    count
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
