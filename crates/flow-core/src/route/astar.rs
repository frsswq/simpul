//! Indexed A* orthogonal channel router over visibility grid corridors.
//!
//! Pre-sorts horizontal and vertical occupied segments for O(log M) overlap/crossing
//! queries, builds lazy per-row/per-column obstacle span lists, and memoizes static
//! undirected grid-edge penalties so dense 50-100+ step flowcharts route rapidly while
//! producing the exact same shortest-path costs.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::metrics::RouteMetrics;
use crate::model::{Point, Rect, Side};

use super::{
    BODY_MIN_X, BODY_MIN_Y, OBSTACLE_CLEARANCE, OBSTACLE_PAD, OccupiedSegment, TRACK_STEP,
};

/// Cost penalties for A* orthogonal channel routing.
const BEND_PENALTY: f64 = 40.0;
const CROSSING_PENALTY: f64 = 15.0;
const SHARED_TRACK_BASE: f64 = 2_000.0;
const SHARED_TRACK_PER_PX: f64 = 20.0;
const PORT_JUNCTION_OVERLAP_BASE: f64 = 25.0;
const PORT_JUNCTION_OVERLAP_PER_PX: f64 = 4.0;
const FRAME_MARGIN_PENALTY: f64 = 500.0;
const OBSTACLE_PENALTY: f64 = 100_000.0;

pub(super) fn build_channel_grid(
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

pub(super) fn nearest_index(coords: &[f64], target: f64) -> Option<usize> {
    coords
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - target).abs().total_cmp(&(*b - target).abs()))
        .map(|(idx, _)| idx)
}

pub(super) const fn side_to_dir(side: Side) -> usize {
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

#[derive(Clone, Copy)]
struct IndexedSeg {
    coord: f64,
    lo: f64,
    hi: f64,
}

struct SpatialGrid<'a> {
    obstacles: &'a [Rect],
    occ_h: Vec<IndexedSeg>,
    occ_v: Vec<IndexedSeg>,
    row_obs: Vec<Option<Vec<(f64, f64)>>>,
    col_obs: Vec<Option<Vec<(f64, f64)>>>,
    horiz_penalty: Vec<(f64, f64)>,
    vert_penalty: Vec<(f64, f64)>,
    nx: usize,
    cache_hits: usize,
    cache_misses: usize,
}

impl<'a> SpatialGrid<'a> {
    fn new(nx: usize, ny: usize, obstacles: &'a [Rect], occupied: &[OccupiedSegment]) -> Self {
        let mut occ_h = Vec::new();
        let mut occ_v = Vec::new();
        for seg in occupied {
            if seg.horizontal {
                occ_h.push(IndexedSeg {
                    coord: seg.a.y,
                    lo: seg.a.x.min(seg.b.x),
                    hi: seg.a.x.max(seg.b.x),
                });
            } else {
                occ_v.push(IndexedSeg {
                    coord: seg.a.x,
                    lo: seg.a.y.min(seg.b.y),
                    hi: seg.a.y.max(seg.b.y),
                });
            }
        }
        occ_h.sort_by(|a, b| a.coord.total_cmp(&b.coord));
        occ_v.sort_by(|a, b| a.coord.total_cmp(&b.coord));

        Self {
            obstacles,
            occ_h,
            occ_v,
            row_obs: vec![None; ny],
            col_obs: vec![None; nx],
            horiz_penalty: vec![(f64::NAN, 0.0); nx.saturating_sub(1) * ny],
            vert_penalty: vec![(f64::NAN, 0.0); nx * ny.saturating_sub(1)],
            nx,
            cache_hits: 0,
            cache_misses: 0,
        }
    }

    /// Return `(base_penalty_without_overlap, overlap_px)` for a horizontal grid edge.
    fn horiz_edge_info(&mut self, ix_lo: usize, iy: usize, x0: f64, x1: f64, y: f64) -> (f64, f64) {
        let idx = iy * (self.nx - 1) + ix_lo;
        let cached = self.horiz_penalty[idx];
        if !cached.0.is_nan() {
            self.cache_hits += 1;
            return cached;
        }
        self.cache_misses += 1;
        let spans = self.row_obs[iy].get_or_insert_with(|| {
            self.obstacles
                .iter()
                .filter_map(|r| {
                    let ry0 = r.y - OBSTACLE_PAD;
                    let ry1 = r.bottom() + OBSTACLE_PAD;
                    (y > ry0 && y < ry1).then_some((r.x - OBSTACLE_PAD, r.right() + OBSTACLE_PAD))
                })
                .collect()
        });

        let mut penalty = 0.0;
        if spans.iter().any(|&(rx0, rx1)| x1 > rx0 && x0 < rx1) {
            penalty += OBSTACLE_PENALTY;
        }

        // Overlap with horizontal occupied segments where |seg.y - y| < 2.0
        let h_start = self.occ_h.partition_point(|s| s.coord <= y - 2.0);
        let mut overlap = 0.0;
        for seg in &self.occ_h[h_start..] {
            if seg.coord >= y + 2.0 {
                break;
            }
            let lo = x0.max(seg.lo);
            let hi = x1.min(seg.hi);
            if hi > lo {
                overlap += hi - lo;
            }
        }

        // Crossings with vertical occupied segments where x in (x0 + 1, x1 - 1)
        let v_start = self.occ_v.partition_point(|s| s.coord <= x0 + 1.0);
        let mut crossings = 0u32;
        for seg in &self.occ_v[v_start..] {
            if seg.coord >= x1 - 1.0 {
                break;
            }
            if y > seg.lo + 1.0 && y < seg.hi - 1.0 {
                crossings += 1;
            }
        }
        if crossings > 0 {
            penalty += f64::from(crossings) * CROSSING_PENALTY;
        }

        self.horiz_penalty[idx] = (penalty, overlap);
        (penalty, overlap)
    }

    /// Return `(base_penalty_without_overlap, overlap_px)` for a vertical grid edge.
    fn vert_edge_info(&mut self, ix: usize, iy_lo: usize, x: f64, y0: f64, y1: f64) -> (f64, f64) {
        let idx = iy_lo * self.nx + ix;
        let cached = self.vert_penalty[idx];
        if !cached.0.is_nan() {
            self.cache_hits += 1;
            return cached;
        }
        self.cache_misses += 1;
        let spans = self.col_obs[ix].get_or_insert_with(|| {
            self.obstacles
                .iter()
                .filter_map(|r| {
                    let rx0 = r.x - OBSTACLE_PAD;
                    let rx1 = r.right() + OBSTACLE_PAD;
                    (x > rx0 && x < rx1).then_some((r.y - OBSTACLE_PAD, r.bottom() + OBSTACLE_PAD))
                })
                .collect()
        });

        let mut penalty = 0.0;
        if spans.iter().any(|&(ry0, ry1)| y1 > ry0 && y0 < ry1) {
            penalty += OBSTACLE_PENALTY;
        }

        // Overlap with vertical occupied segments where |seg.x - x| < 2.0
        let v_start = self.occ_v.partition_point(|s| s.coord <= x - 2.0);
        let mut overlap = 0.0;
        for seg in &self.occ_v[v_start..] {
            if seg.coord >= x + 2.0 {
                break;
            }
            let lo = y0.max(seg.lo);
            let hi = y1.min(seg.hi);
            if hi > lo {
                overlap += hi - lo;
            }
        }

        // Crossings with horizontal occupied segments where y in (y0 + 1, y1 - 1)
        let h_start = self.occ_h.partition_point(|s| s.coord <= y0 + 1.0);
        let mut crossings = 0u32;
        for seg in &self.occ_h[h_start..] {
            if seg.coord >= y1 - 1.0 {
                break;
            }
            if x > seg.lo + 1.0 && x < seg.hi - 1.0 {
                crossings += 1;
            }
        }
        if crossings > 0 {
            penalty += f64::from(crossings) * CROSSING_PENALTY;
        }

        self.vert_penalty[idx] = (penalty, overlap);
        (penalty, overlap)
    }
}

fn segments_properly_cross(a1: Point, a2: Point, b1: Point, b2: Point) -> bool {
    let a_horiz = (a1.y - a2.y).abs() < 0.5;
    let b_horiz = (b1.y - b2.y).abs() < 0.5;
    if a_horiz == b_horiz {
        return false;
    }
    let (h1, h2, v1, v2) = if a_horiz {
        (a1, a2, b1, b2)
    } else {
        (b1, b2, a1, a2)
    };
    let hx0 = h1.x.min(h2.x);
    let hx1 = h1.x.max(h2.x);
    let vy0 = v1.y.min(v2.y);
    let vy1 = v1.y.max(v2.y);
    v1.x > hx0 + 0.5 && v1.x < hx1 - 0.5 && h1.y > vy0 + 0.5 && h1.y < vy1 - 0.5
}

#[allow(clippy::too_many_arguments)]
pub(super) fn astar_channel_search(
    xs: &[f64],
    ys: &[f64],
    start_anchor: Point,
    end_anchor: Point,
    start: (usize, usize),
    start_dir: usize,
    goal: (usize, usize),
    goal_dir: usize,
    obstacles: &[Rect],
    occupied: &[OccupiedSegment],
    metrics: Option<&mut RouteMetrics>,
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

    let mut spatial = SpatialGrid::new(nx, ny, obstacles, occupied);
    let start_stub = Point::new(xs[start.0], ys[start.1]);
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
    let mut states_pushed = 1usize;
    let mut states_popped = 0usize;

    let mut best_goal_state: Option<(usize, f64)> = None;

    while let Some(HeapEntry {
        g_score,
        state,
        f_score,
    }) = heap.pop()
    {
        states_popped += 1;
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

        let x1 = xs[ix];
        let y1 = ys[iy];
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
            let x2 = xs[nix];
            let y2 = ys[niy];
            let step_len = (x2 - x1).abs() + (y2 - y1).abs();
            let mut edge_cost = step_len;

            if next_dir != dir {
                edge_cost += BEND_PENALTY;
            }
            let (base_penalty, overlap) = if niy == iy {
                let ix_lo = ix.min(nix);
                spatial.horiz_edge_info(ix_lo, iy, x1.min(x2), x1.max(x2), y1)
            } else {
                let iy_lo = iy.min(niy);
                spatial.vert_edge_info(ix, iy_lo, x1, y1.min(y2), y1.max(y2))
            };
            edge_cost += base_penalty;
            if overlap > 0.5 {
                let is_port_junction = step_len <= TRACK_STEP + 2.0
                    && (((ix, iy) == start && next_dir != start_dir)
                        || ((nix, niy) == goal && next_dir != goal_dir));
                if is_port_junction {
                    edge_cost +=
                        PORT_JUNCTION_OVERLAP_BASE + overlap * PORT_JUNCTION_OVERLAP_PER_PX;
                } else {
                    edge_cost += SHARED_TRACK_BASE + overlap * SHARED_TRACK_PER_PX;
                }
            }
            let p1 = Point::new(x1, y1);
            let p2 = Point::new(x2, y2);
            if segments_properly_cross(p1, p2, start_anchor, start_stub)
                || segments_properly_cross(p1, p2, goal_pt, end_anchor)
            {
                edge_cost += OBSTACLE_PENALTY;
            }
            if x2 < BODY_MIN_X || y2 < BODY_MIN_Y {
                edge_cost += FRAME_MARGIN_PENALTY;
            }

            let next_g = g_score + edge_cost;
            let next_state = encode(nix, niy, next_dir);
            if next_g < dist[next_state] {
                dist[next_state] = next_g;
                parent[next_state] = state;
                let h = (x2 - goal_pt.x).abs() + (y2 - goal_pt.y).abs();
                heap.push(HeapEntry {
                    f_score: next_g + h,
                    g_score: next_g,
                    state: next_state,
                });
                states_pushed += 1;
            }
        }
    }

    if let Some(m) = metrics {
        m.astar_runs += 1;
        m.astar_states_popped += states_popped;
        m.astar_states_pushed += states_pushed;
        m.astar_grid_cells_total += nx * ny;
        m.edge_penalty_cache_hits += spatial.cache_hits;
        m.edge_penalty_cache_misses += spatial.cache_misses;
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
