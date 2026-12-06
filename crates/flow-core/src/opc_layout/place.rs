//! Badge stacking, run blocking, and label placement helpers for Off-Page Connector layout.

use crate::model::{Point, Rect, Side, StepKind};
use crate::route::OccupiedSegment;

use super::{OPC_BADGE_HEIGHT, OPC_CAPTION_HEIGHT, OPC_LANE_MARGIN, OPC_STACK_PITCH};

/// One badge being placed.
#[derive(Debug, Clone, Copy)]
pub(super) struct Slot {
    pub(super) index: usize,
    pub(super) on_right: bool,
    pub(super) port: Point,
    pub(super) port_side: Side,
    /// Distance from the step to the margin (larger = farther away).
    pub(super) reach: f64,
    /// Order of this port among the ports of the same step side (top to bottom).
    pub(super) port_order: usize,
    pub(super) lane_idx: usize,
    pub(super) lane_lo: f64,
    pub(super) lane_hi: f64,
    pub(super) lean: Lean,
    /// Preferred badge center y (a bound: at most this when `Above`, at least when `Below`).
    pub(super) want: f64,
    pub(super) step_rect: Rect,
    pub(super) step_kind: StepKind,
    /// Row of the step inside its swimlane (for lane growth requests).
    pub(super) track: u16,
}

/// Where a badge sits relative to its port row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lean {
    /// Above the shapes that block the straight run.
    Above,
    /// Level with the port (clear straight run).
    Level,
    /// Below the shapes that block the straight run.
    Below,
}

/// Pack ordered `desired` centers with at least `pitch` between neighbors inside `[lo, hi]`,
/// moving each value as little as possible (clusters center on the mean of their wishes).
pub(super) fn pack_centers(desired: &[f64], pitch: f64, lo: f64, hi: f64) -> Vec<f64> {
    // Each cluster: (first item index, item count, first center).
    let mut clusters: Vec<(usize, usize, f64)> = Vec::new();
    for (i, &want) in desired.iter().enumerate() {
        clusters.push((i, 1, want));
        while clusters.len() >= 2 {
            let (_, prev_n, prev_start) = clusters[clusters.len() - 2];
            let (_, cur_n, cur_start) = clusters[clusters.len() - 1];
            if prev_start + prev_n as f64 * pitch <= cur_start + 1e-6 {
                break;
            }
            clusters.pop();
            let Some(last) = clusters.last_mut() else {
                break;
            };
            let first = last.0;
            let merged_n = last.1 + cur_n;
            let start = (first..first + merged_n)
                .map(|k| desired[k] - (k - first) as f64 * pitch)
                .sum::<f64>()
                / merged_n as f64;
            *last = (first, merged_n, start);
        }
    }
    let mut out = vec![0.0; desired.len()];
    let mut floor = lo;
    for (first, n, start) in clusters {
        let span = n.saturating_sub(1) as f64 * pitch;
        let start = start.min(hi - span).max(floor);
        for k in 0..n {
            out[first + k] = start + k as f64 * pitch;
        }
        floor = start + n as f64 * pitch;
    }
    // A late cluster clamped to `hi` may have pushed into an earlier one; settle backwards.
    for k in (0..out.len().saturating_sub(1)).rev() {
        if out[k] > out[k + 1] - pitch {
            out[k] = (out[k + 1] - pitch).max(lo);
        }
    }
    out
}

/// Vertical center range for a badge port inside the band `[top, bottom]`.
pub(super) fn center_range(top: f64, bottom: f64) -> (f64, f64) {
    (
        top + OPC_LANE_MARGIN + OPC_BADGE_HEIGHT * 0.5,
        bottom - OPC_LANE_MARGIN - OPC_BADGE_HEIGHT * 0.5 - OPC_CAPTION_HEIGHT,
    )
}

/// Badge centers for the ordered slots of one swimlane: `Above` slots stay at or above their
/// wish, `Below` slots at or below it, and every pair keeps the stack pitch. Also returns how
/// far the stack runs past the bottom of the swimlane before it is shifted back inside.
pub(super) fn place_lane(slots: &[Slot], lo: f64, hi: f64) -> (Vec<f64>, f64) {
    let n = slots.len();
    let mut out = vec![0.0; n];
    let first_low = slots
        .iter()
        .position(|s| s.lean != Lean::Above)
        .unwrap_or(n);
    for k in first_low..n {
        out[k] = if k == first_low {
            slots[k].want
        } else {
            slots[k].want.max(out[k - 1] + OPC_STACK_PITCH)
        };
    }
    for k in (0..first_low).rev() {
        out[k] = if k + 1 < n {
            slots[k].want.min(out[k + 1] - OPC_STACK_PITCH)
        } else {
            slots[k].want
        };
    }
    if n == 0 {
        return (out, 0.0);
    }
    let overflow = (out[n - 1] - hi).max(0.0);
    let span = out[n - 1] - out[0];
    if span <= hi - lo + 1e-6 {
        let shift = if out[0] < lo {
            lo - out[0]
        } else if out[n - 1] > hi {
            hi - out[n - 1]
        } else {
            0.0
        };
        for y in &mut out {
            *y += shift;
        }
        (out, overflow)
    } else {
        let wants: Vec<f64> = slots.iter().map(|s| s.want).collect();
        (pack_centers(&wants, OPC_STACK_PITCH, lo, hi), overflow)
    }
}

/// Badge centers for the ordered slots of one margin, plus the bottom overflow per lane index.
///
/// Lanes are placed top to bottom. A lane whose badges fit stays inside its own bounds. A lane
/// with more badges than it can ever hold spills downward (never above its own top), and the
/// lanes below it start under the spill, down to `area_hi` (bottom of the last swimlane).
pub(super) fn place_margin(slots: &[Slot], area_hi: f64) -> (Vec<f64>, Vec<(usize, f64)>) {
    let mut by_lane: Vec<(usize, Vec<usize>)> = Vec::new();
    for (k, s) in slots.iter().enumerate() {
        match by_lane.iter_mut().find(|(lane, _)| *lane == s.lane_idx) {
            Some((_, members)) => members.push(k),
            None => by_lane.push((s.lane_idx, vec![k])),
        }
    }
    let (_, area_center_hi) = center_range(f64::NEG_INFINITY, area_hi);
    let mut out = vec![0.0; slots.len()];
    let mut overflows = Vec::new();
    let mut floor = f64::NEG_INFINITY;
    for (lane_idx, members) in &by_lane {
        let s = slots[members[0]];
        let (lane_lo, hi) = center_range(s.lane_lo, s.lane_hi);
        let lo = lane_lo.max(floor);
        let lane_slots: Vec<Slot> = members.iter().map(|&k| slots[k]).collect();
        let needed = (members.len() as f64 - 1.0) * OPC_STACK_PITCH;
        let centers = if needed <= hi - lo + 1e-6 {
            let (centers, overflow) = place_lane(&lane_slots, lo, hi);
            if overflow > 0.5 {
                overflows.push((*lane_idx, overflow));
            }
            centers
        } else {
            overflows.push((*lane_idx, needed - (hi - lo)));
            let wants: Vec<f64> = lane_slots.iter().map(|s| s.want).collect();
            pack_centers(&wants, OPC_STACK_PITCH, lo, area_center_hi.max(lo + needed))
        };
        for (&k, &y) in members.iter().zip(&centers) {
            out[k] = y;
        }
        if let Some(&last) = centers.last() {
            floor = last + OPC_STACK_PITCH;
        }
    }
    // A spill that runs past the last swimlane re-packs the whole margin inside the swimlanes.
    if out.iter().any(|&y| y > area_center_hi + 1e-6) {
        let top = slots
            .iter()
            .map(|s| s.lane_lo)
            .fold(f64::INFINITY, f64::min);
        let (lo, _) = center_range(top, area_hi);
        let wants: Vec<f64> = slots.iter().map(|s| s.want).collect();
        out = pack_centers(&wants, OPC_STACK_PITCH, lo, area_center_hi);
    }
    (out, overflows)
}

/// Vertical extent `(top, bottom)` of the shapes that block a straight run at height `y`
/// between `x_from` and `x_to`, or `None` when the run is clear.
pub(super) fn blocking_band(
    obstacles: &[Rect],
    x_from: f64,
    x_to: f64,
    y: f64,
) -> Option<(f64, f64)> {
    let (lo_x, hi_x) = (x_from.min(x_to), x_from.max(x_to));
    let half = OPC_BADGE_HEIGHT * 0.5;
    let mut band: Option<(f64, f64)> = None;
    for r in obstacles {
        let in_run = r.right() > lo_x && r.x < hi_x;
        let at_height = r.y - half < y && r.bottom() + half > y;
        if in_run && at_height {
            band = Some(band.map_or((r.y, r.bottom()), |(t, b)| (t.min(r.y), b.max(r.bottom()))));
        }
    }
    band
}

/// `true` when two axis-aligned segments run along the same line and share some length.
pub(super) fn overlaps(a: &OccupiedSegment, b: &OccupiedSegment) -> bool {
    if a.horizontal != b.horizontal {
        return false;
    }
    let (a_fixed, b_fixed, a_lo, a_hi, b_lo, b_hi) = if a.horizontal {
        (
            a.a.y,
            b.a.y,
            a.a.x.min(a.b.x),
            a.a.x.max(a.b.x),
            b.a.x.min(b.b.x),
            b.a.x.max(b.b.x),
        )
    } else {
        (
            a.a.x,
            b.a.x,
            a.a.y.min(a.b.y),
            a.a.y.max(a.b.y),
            b.a.y.min(b.b.y),
            b.a.y.max(b.b.y),
        )
    };
    (a_fixed - b_fixed).abs() < 2.0 && a_hi.min(b_hi) - a_lo.max(b_lo) > 1.0
}

/// Label x on the straight horizontal run that touches the badge, so a label never sits on a
/// bend: centered on a short run, or 44 px from the badge on a long run.
pub(super) fn badge_run_label_x(path: &[Point], badge_x: f64, badge_y: f64, on_right: bool) -> f64 {
    let run_end = path
        .windows(2)
        .find_map(|w| {
            let (a, b) = (w[0], w[1]);
            if (a.y - b.y).abs() >= 0.5 || (a.y - badge_y).abs() >= 0.5 {
                return None;
            }
            if (a.x - badge_x).abs() < 0.5 {
                Some(b.x)
            } else if (b.x - badge_x).abs() < 0.5 {
                Some(a.x)
            } else {
                None
            }
        })
        .unwrap_or(if on_right {
            badge_x - 88.0
        } else {
            badge_x + 88.0
        });
    if (badge_x - run_end).abs() <= 110.0 {
        f64::midpoint(badge_x, run_end)
    } else if on_right {
        badge_x - 44.0
    } else {
        badge_x + 44.0
    }
}
