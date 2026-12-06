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

pub(super) fn build_channel_grid_into(
    start: Point,
    stub_a: Point,
    end: Point,
    stub_b: Point,
    obstacles: &[Rect],
    occupied: &[OccupiedSegment],
    scratch: &mut AstarScratch,
) {
    scratch.raw_x.clear();
    scratch.raw_y.clear();
    scratch
        .raw_x
        .extend_from_slice(&[start.x, stub_a.x, end.x, stub_b.x]);
    scratch
        .raw_y
        .extend_from_slice(&[start.y, stub_a.y, end.y, stub_b.y]);

    let mut min_x = start.x.min(end.x);
    let mut max_x = start.x.max(end.x);
    let mut min_y = start.y.min(end.y);
    let mut max_y = start.y.max(end.y);

    for rect in obstacles {
        let left = rect.x - OBSTACLE_CLEARANCE;
        let right = rect.right() + OBSTACLE_CLEARANCE;
        let top = rect.y - OBSTACLE_CLEARANCE;
        let bottom = rect.bottom() + OBSTACLE_CLEARANCE;
        scratch.raw_x.push(left);
        scratch.raw_x.push(right);
        scratch.raw_y.push(top);
        scratch.raw_y.push(bottom);
        min_x = min_x.min(left);
        max_x = max_x.max(right);
        min_y = min_y.min(top);
        max_y = max_y.max(bottom);
    }

    // Add parallel offset tracks around already-occupied segments so later lines can separate.
    for seg in occupied {
        if seg.horizontal {
            scratch.raw_y.push(seg.a.y - TRACK_STEP);
            scratch.raw_y.push(seg.a.y + TRACK_STEP);
        } else {
            scratch.raw_x.push(seg.a.x - TRACK_STEP);
            scratch.raw_x.push(seg.a.x + TRACK_STEP);
        }
    }

    // Outer escape borders around the entire diagram.
    scratch
        .raw_x
        .push((min_x - OBSTACLE_CLEARANCE).max(BODY_MIN_X + 8.0));
    scratch.raw_x.push(max_x + OBSTACLE_CLEARANCE);
    scratch
        .raw_y
        .push((min_y - OBSTACLE_CLEARANCE).max(BODY_MIN_Y + 8.0));
    scratch.raw_y.push(max_y + OBSTACLE_CLEARANCE);

    dedup_coords_in_place(&mut scratch.raw_x);
    dedup_coords_in_place(&mut scratch.raw_y);

    // Add midpoints across wide corridors for natural centered routing.
    add_corridor_midpoints_into(&scratch.raw_x, &mut scratch.xs);
    add_corridor_midpoints_into(&scratch.raw_y, &mut scratch.ys);
}

fn dedup_coords_in_place(values: &mut Vec<f64>) {
    values.retain(|v| v.is_finite());
    values.sort_by(f64::total_cmp);
    let mut write = 0usize;
    for read in 0..values.len() {
        let v = values[read];
        if write == 0 || (v - values[write - 1]).abs() >= 1.0 {
            values[write] = v;
            write += 1;
        }
    }
    values.truncate(write);
}

fn add_corridor_midpoints_into(coords: &[f64], out: &mut Vec<f64>) {
    out.clear();
    out.reserve(coords.len().saturating_mul(2));
    for pair in coords.windows(2) {
        out.push(pair[0]);
        if pair[1] - pair[0] >= 24.0 {
            out.push(f64::midpoint(pair[0], pair[1]));
        }
    }
    if let Some(&last) = coords.last() {
        out.push(last);
    }
}

pub(super) fn nearest_index(coords: &[f64], target: f64) -> Option<usize> {
    if coords.is_empty() {
        return None;
    }
    let pos = coords.partition_point(|&v| v < target);
    if pos == 0 {
        Some(0)
    } else if pos >= coords.len() {
        Some(coords.len() - 1)
    } else {
        let dl = (coords[pos - 1] - target).abs();
        let dr = (coords[pos] - target).abs();
        if dl <= dr { Some(pos - 1) } else { Some(pos) }
    }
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

#[derive(Clone, Copy)]
struct StampedDist {
    dist: f64,
    parent: u32,
    stamp: u32,
}

impl Default for StampedDist {
    fn default() -> Self {
        Self {
            dist: f64::INFINITY,
            parent: u32::MAX,
            stamp: 0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct StampedPenalty {
    base: f64,
    overlap: f64,
    stamp: u32,
}

/// Reusable generation-stamped scratch buffers for A* orthogonal routing.
///
/// Packs `(dist, parent, stamp)` into a single 16-byte entry and `(base, overlap, stamp)`
/// into a single contiguous entry so A* relaxations touch one cache line per state/edge
/// while eliminating per-line allocations and `O(nx * ny)` initialization passes.
#[derive(Default)]
pub(crate) struct AstarScratch {
    raw_x: Vec<f64>,
    raw_y: Vec<f64>,
    pub(super) xs: Vec<f64>,
    pub(super) ys: Vec<f64>,
    occ_h: Vec<IndexedSeg>,
    occ_v: Vec<IndexedSeg>,
    row_obs: Vec<Vec<(f64, f64)>>,
    row_obs_stamp: Vec<u32>,
    col_obs: Vec<Vec<(f64, f64)>>,
    col_obs_stamp: Vec<u32>,
    horiz_penalty: Vec<StampedPenalty>,
    vert_penalty: Vec<StampedPenalty>,
    states: Vec<StampedDist>,
    heap: BinaryHeap<HeapEntry>,
    stamp: u32,
}

impl AstarScratch {
    fn next_stamp(&mut self, nx: usize, ny: usize, total_states: usize) -> u32 {
        if self.stamp == u32::MAX {
            self.row_obs_stamp.fill(0);
            self.col_obs_stamp.fill(0);
            for p in &mut self.horiz_penalty {
                p.stamp = 0;
            }
            for p in &mut self.vert_penalty {
                p.stamp = 0;
            }
            for s in &mut self.states {
                s.stamp = 0;
            }
            self.stamp = 1;
        } else {
            self.stamp += 1;
        }
        if self.row_obs.len() < ny {
            self.row_obs.resize_with(ny, Vec::new);
            self.row_obs_stamp.resize(ny, 0);
        }
        if self.col_obs.len() < nx {
            self.col_obs.resize_with(nx, Vec::new);
            self.col_obs_stamp.resize(nx, 0);
        }
        let h_len = nx.saturating_sub(1) * ny;
        if self.horiz_penalty.len() < h_len {
            self.horiz_penalty.resize(h_len, StampedPenalty::default());
        }
        let v_len = nx * ny.saturating_sub(1);
        if self.vert_penalty.len() < v_len {
            self.vert_penalty.resize(v_len, StampedPenalty::default());
        }
        if self.states.len() < total_states {
            self.states.resize(total_states, StampedDist::default());
        }
        self.heap.clear();
        self.stamp
    }

    fn prepare_occupied(&mut self, occupied: &[OccupiedSegment]) {
        self.occ_h.clear();
        self.occ_v.clear();
        for seg in occupied {
            if seg.horizontal {
                self.occ_h.push(IndexedSeg {
                    coord: seg.a.y,
                    lo: seg.a.x.min(seg.b.x),
                    hi: seg.a.x.max(seg.b.x),
                });
            } else {
                self.occ_v.push(IndexedSeg {
                    coord: seg.a.x,
                    lo: seg.a.y.min(seg.b.y),
                    hi: seg.a.y.max(seg.b.y),
                });
            }
        }
        self.occ_h.sort_by(|a, b| a.coord.total_cmp(&b.coord));
        self.occ_v.sort_by(|a, b| a.coord.total_cmp(&b.coord));
    }

    /// Return `(base_penalty_without_overlap, overlap_px)` for a horizontal grid edge.
    #[allow(clippy::too_many_arguments)]
    fn horiz_edge_info(
        &mut self,
        stamp: u32,
        nx: usize,
        obstacles: &[Rect],
        ix_lo: usize,
        iy: usize,
        x0: f64,
        x1: f64,
        y: f64,
        cache_hits: &mut usize,
        cache_misses: &mut usize,
    ) -> (f64, f64) {
        let idx = iy * (nx - 1) + ix_lo;
        let cached = self.horiz_penalty[idx];
        if cached.stamp == stamp {
            *cache_hits += 1;
            return (cached.base, cached.overlap);
        }
        *cache_misses += 1;
        if self.row_obs_stamp[iy] != stamp {
            let spans = &mut self.row_obs[iy];
            spans.clear();
            for r in obstacles {
                let ry0 = r.y - OBSTACLE_PAD;
                let ry1 = r.bottom() + OBSTACLE_PAD;
                if y > ry0 && y < ry1 {
                    spans.push((r.x - OBSTACLE_PAD, r.right() + OBSTACLE_PAD));
                }
            }
            self.row_obs_stamp[iy] = stamp;
        }

        let mut penalty = 0.0;
        if self.row_obs[iy]
            .iter()
            .any(|&(rx0, rx1)| x1 > rx0 && x0 < rx1)
        {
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

        self.horiz_penalty[idx] = StampedPenalty {
            base: penalty,
            overlap,
            stamp,
        };
        (penalty, overlap)
    }

    /// Return `(base_penalty_without_overlap, overlap_px)` for a vertical grid edge.
    #[allow(clippy::too_many_arguments)]
    fn vert_edge_info(
        &mut self,
        stamp: u32,
        nx: usize,
        obstacles: &[Rect],
        ix: usize,
        iy_lo: usize,
        x: f64,
        y0: f64,
        y1: f64,
        cache_hits: &mut usize,
        cache_misses: &mut usize,
    ) -> (f64, f64) {
        let idx = iy_lo * nx + ix;
        let cached = self.vert_penalty[idx];
        if cached.stamp == stamp {
            *cache_hits += 1;
            return (cached.base, cached.overlap);
        }
        *cache_misses += 1;
        if self.col_obs_stamp[ix] != stamp {
            let spans = &mut self.col_obs[ix];
            spans.clear();
            for r in obstacles {
                let rx0 = r.x - OBSTACLE_PAD;
                let rx1 = r.right() + OBSTACLE_PAD;
                if x > rx0 && x < rx1 {
                    spans.push((r.y - OBSTACLE_PAD, r.bottom() + OBSTACLE_PAD));
                }
            }
            self.col_obs_stamp[ix] = stamp;
        }

        let mut penalty = 0.0;
        if self.col_obs[ix]
            .iter()
            .any(|&(ry0, ry1)| y1 > ry0 && y0 < ry1)
        {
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

        self.vert_penalty[idx] = StampedPenalty {
            base: penalty,
            overlap,
            stamp,
        };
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
    scratch: &mut AstarScratch,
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
    let nx = scratch.xs.len();
    let ny = scratch.ys.len();
    let total_states = nx * ny * 4;
    let encode = |ix: usize, iy: usize, dir: usize| -> usize { (iy * nx + ix) * 4 + dir };
    let decode = |s: usize| -> (usize, usize, usize) {
        let dir = s % 4;
        let cell = s / 4;
        (cell % nx, cell / nx, dir)
    };

    let stamp = scratch.next_stamp(nx, ny, total_states);
    scratch.prepare_occupied(occupied);
    let start_stub = Point::new(scratch.xs[start.0], scratch.ys[start.1]);
    let goal_pt = Point::new(scratch.xs[goal.0], scratch.ys[goal.1]);

    let start_state = encode(start.0, start.1, start_dir);
    let h0 = (scratch.xs[start.0] - goal_pt.x).abs() + (scratch.ys[start.1] - goal_pt.y).abs();
    scratch.states[start_state] = StampedDist {
        dist: 0.0,
        parent: u32::MAX,
        stamp,
    };
    scratch.heap.push(HeapEntry {
        f_score: h0,
        g_score: 0.0,
        state: start_state,
    });
    let mut states_pushed = 1usize;
    let mut states_popped = 0usize;
    let mut cache_hits = 0usize;
    let mut cache_misses = 0usize;

    let mut best_goal_state: Option<(usize, f64)> = None;

    while let Some(HeapEntry {
        g_score,
        state,
        f_score,
    }) = scratch.heap.pop()
    {
        states_popped += 1;
        let cur_entry = scratch.states[state];
        if cur_entry.stamp == stamp && g_score > cur_entry.dist {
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

        let x1 = scratch.xs[ix];
        let y1 = scratch.ys[iy];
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
            let x2 = scratch.xs[nix];
            let y2 = scratch.ys[niy];
            let step_len = (x2 - x1).abs() + (y2 - y1).abs();
            let mut edge_cost = step_len;

            if next_dir != dir {
                edge_cost += BEND_PENALTY;
            }
            let (base_penalty, overlap) = if niy == iy {
                let ix_lo = ix.min(nix);
                scratch.horiz_edge_info(
                    stamp,
                    nx,
                    obstacles,
                    ix_lo,
                    iy,
                    x1.min(x2),
                    x1.max(x2),
                    y1,
                    &mut cache_hits,
                    &mut cache_misses,
                )
            } else {
                let iy_lo = iy.min(niy);
                scratch.vert_edge_info(
                    stamp,
                    nx,
                    obstacles,
                    ix,
                    iy_lo,
                    x1,
                    y1.min(y2),
                    y1.max(y2),
                    &mut cache_hits,
                    &mut cache_misses,
                )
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
            let slot = &mut scratch.states[next_state];
            if slot.stamp != stamp || next_g < slot.dist {
                *slot = StampedDist {
                    dist: next_g,
                    parent: u32::try_from(state).unwrap_or(u32::MAX),
                    stamp,
                };
                let h = (x2 - goal_pt.x).abs() + (y2 - goal_pt.y).abs();
                scratch.heap.push(HeapEntry {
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
        m.edge_penalty_cache_hits += cache_hits;
        m.edge_penalty_cache_misses += cache_misses;
    }

    let (mut cur, _) = best_goal_state?;
    let mut rev_points = Vec::new();
    while cur != usize::MAX {
        let (ix, iy, _) = decode(cur);
        rev_points.push(Point::new(scratch.xs[ix], scratch.ys[iy]));
        if cur == start_state {
            break;
        }
        let p = scratch.states[cur].parent;
        if p == u32::MAX {
            break;
        }
        cur = p as usize;
    }
    rev_points.reverse();
    Some(rev_points)
}
