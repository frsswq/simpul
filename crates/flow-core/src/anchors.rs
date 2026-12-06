//! Flexible connector glue points and anchor resolution for standard and multi-lane shapes.
//!
//! Single-lane steps attach at the midpoint (`0.5`) by default. Tall multi-lane steps expose
//! per-row glue ports along their `Left` and `Right` edges and automatically align automatic
//! horizontal connectors (`End::anchor == None`) to the connected step's vertical center so
//! cross-lane boxes never force unrelated rows to converge at a single midpoint.

use crate::geometry::{CELL_HEIGHT, ComputedLayout};
use crate::model::{
    DEFAULT_ANCHOR_PERMILLE, Flow, MAX_ANCHOR_PERMILLE, MIN_ANCHOR_PERMILLE, Point, Rect, Side,
    Step, StepKind,
};

/// One interactive or exported glue port along a step's perimeter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConnectionPort {
    pub side: Side,
    /// `None` denotes the canonical midpoint (`500` permille); `Some(p)` denotes an explicit
    /// fractional offset (`MIN_ANCHOR_PERMILLE..=MAX_ANCHOR_PERMILLE`) along `side`.
    pub anchor: Option<u16>,
    pub point: Point,
}

/// Convert an optional permille anchor (`50..=950`) to a normalized `0.0..=1.0` fraction.
pub fn anchor_permille_to_frac(anchor: Option<u16>) -> f64 {
    f64::from(
        anchor
            .unwrap_or(DEFAULT_ANCHOR_PERMILLE)
            .clamp(MIN_ANCHOR_PERMILLE, MAX_ANCHOR_PERMILLE),
    ) / 1000.0
}

/// Convert a normalized `0.0..=1.0` fraction to a clamped permille value (`50..=950`).
pub(crate) fn frac_to_anchor_permille(frac: f64) -> u16 {
    let clamped = if frac.is_finite() {
        frac.clamp(
            f64::from(MIN_ANCHOR_PERMILLE) / 1000.0,
            f64::from(MAX_ANCHOR_PERMILLE) / 1000.0,
        )
    } else {
        0.5
    };
    (clamped * 1000.0).round().clamp(
        f64::from(MIN_ANCHOR_PERMILLE),
        f64::from(MAX_ANCHOR_PERMILLE),
    ) as u16
}

/// Page coordinates at fractional position `frac` (`0.0..=1.0`) along `side` of rectangular `rect`.
pub(crate) fn end_point_rect_at(rect: Rect, side: Side, frac: f64) -> Point {
    let f = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.5
    };
    match side {
        Side::Left => Point::new(rect.x, rect.y + rect.height * f),
        Side::Right => Point::new(rect.right(), rect.y + rect.height * f),
        Side::Top => Point::new(rect.x + rect.width * f, rect.y),
        Side::Bottom => Point::new(rect.x + rect.width * f, rect.bottom()),
    }
}

/// Page coordinates at fractional position `frac` (`0.0..=1.0`) along `side` of a step's visual
/// boundary (exact rectangular perimeter for boxes/capsules, diamond perimeter for `Decision`).
pub fn end_point_step_at(kind: StepKind, rect: Rect, side: Side, frac: f64) -> Point {
    let f = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.5
    };
    if kind != StepKind::Decision {
        return end_point_rect_at(rect, side, f);
    }
    let off = (0.5 - f).abs();
    match side {
        Side::Left => Point::new(rect.x + rect.width * off, rect.y + rect.height * f),
        Side::Right => Point::new(rect.right() - rect.width * off, rect.y + rect.height * f),
        Side::Top => Point::new(rect.x + rect.width * f, rect.y + rect.height * off),
        Side::Bottom => Point::new(rect.x + rect.width * f, rect.bottom() - rect.height * off),
    }
}

/// Resolve the normalized `0.0..=1.0` anchor fraction along `side` of `step` when connecting to
/// `other_step`.
///
/// - Explicit `anchor` overrides are always honored.
/// - Automatic (`None`) horizontal connections on tall multi-lane steps align vertically to the
///   connected step's centerline (or overlap midpoint for two multi-lane steps), clamped neatly
///   inside the step's top/bottom edges.
/// - All other automatic connections attach at `0.5` (side midpoint).
pub fn resolve_end_anchor_frac(
    step: &Step,
    rect: Rect,
    side: Side,
    explicit_anchor: Option<u16>,
    other_step: Option<&Step>,
    other_rect: Option<Rect>,
) -> f64 {
    if step.kind == StepKind::Decision {
        return 0.5;
    }
    if let Some(p) = explicit_anchor {
        return anchor_permille_to_frac(Some(p));
    }
    if !step.is_multi_row() || !side.is_horizontal() || rect.height <= 48.0 {
        return 0.5;
    }
    let Some(other_r) = other_rect else {
        return 0.5;
    };
    let target_y = if other_step.is_some_and(Step::is_multi_row) {
        let lo = rect.y.max(other_r.y);
        let hi = rect.bottom().min(other_r.bottom());
        if hi > lo + 8.0 {
            f64::midpoint(lo, hi)
        } else {
            other_r.center().y
        }
    } else {
        other_r.center().y
    };
    let inset = (CELL_HEIGHT * 0.30).min(rect.height * 0.25);
    let clamped_y = target_y.clamp(rect.y + inset, rect.bottom() - inset);
    let frac = (clamped_y - rect.y) / rect.height;
    f64::from(frac_to_anchor_permille(frac)) / 1000.0
}

/// Return all glue connection ports on `step`.
///
/// Single-lane steps expose the 4 canonical side midpoints (`Top`, `Right`, `Bottom`, `Left`).
/// Multi-lane steps additionally expose per-row glue ports aligned with every spanned lane track
/// along their `Left` and `Right` edges so connectors can attach at any row cleanly.
pub fn step_connection_ports(
    flow: &Flow,
    layout: &ComputedLayout,
    step: &Step,
) -> Vec<ConnectionPort> {
    let Some(rect) = layout.step_rect(&step.id) else {
        return Vec::new();
    };
    if !step.is_multi_row() || step.kind == StepKind::Decision {
        return [Side::Top, Side::Right, Side::Bottom, Side::Left]
            .into_iter()
            .map(|side| ConnectionPort {
                side,
                anchor: None,
                point: end_point_step_at(step.kind, rect, side, 0.5),
            })
            .collect();
    }

    let mut row_permilles: Vec<u16> = Vec::new();
    if let Some(((start_idx, start_t), (end_idx, end_t))) = step.spanned_row_range(&flow.lanes) {
        for lane_idx in start_idx..=end_idx {
            if let Some(lane_layout) = layout.lanes.get(lane_idx) {
                let t_lo = if lane_idx == start_idx {
                    usize::from(start_t)
                } else {
                    0
                };
                let t_hi = if lane_idx == end_idx {
                    usize::from(end_t).min(lane_layout.track_ys.len().saturating_sub(1))
                } else {
                    lane_layout.track_ys.len().saturating_sub(1)
                };
                for &track_y in lane_layout.track_ys.get(t_lo..=t_hi).unwrap_or_default() {
                    let cy = track_y + CELL_HEIGHT * 0.5;
                    if cy >= rect.y + 10.0 && cy <= rect.bottom() - 10.0 && rect.height > 1.0 {
                        let p = frac_to_anchor_permille((cy - rect.y) / rect.height);
                        if !row_permilles
                            .iter()
                            .any(|&existing| existing.abs_diff(p) < 35)
                        {
                            row_permilles.push(p);
                        }
                    }
                }
            }
        }
    }

    let mid_covered = row_permilles
        .iter()
        .any(|&p| p.abs_diff(DEFAULT_ANCHOR_PERMILLE) < 55);

    let mut ports = Vec::with_capacity(2 + (row_permilles.len() + 1) * 2);
    ports.push(ConnectionPort {
        side: Side::Top,
        anchor: None,
        point: end_point_step_at(step.kind, rect, Side::Top, 0.5),
    });
    ports.push(ConnectionPort {
        side: Side::Bottom,
        anchor: None,
        point: end_point_step_at(step.kind, rect, Side::Bottom, 0.5),
    });

    for side in [Side::Left, Side::Right] {
        if !mid_covered {
            ports.push(ConnectionPort {
                side,
                anchor: None,
                point: end_point_step_at(step.kind, rect, side, 0.5),
            });
        }
        for &p in &row_permilles {
            let anchor = (p.abs_diff(DEFAULT_ANCHOR_PERMILLE) >= 20).then_some(p);
            let frac = anchor_permille_to_frac(anchor);
            ports.push(ConnectionPort {
                side,
                anchor,
                point: end_point_step_at(step.kind, rect, side, frac),
            });
        }
    }
    ports
}

/// If `world_pt` lies within `edge_tol` of a multi-lane step's `Left` or `Right` perimeter,
/// return `(side, snapped_anchor_permille)` (snapped in 5% increments, `None` near midpoint)
/// so users can glue connectors anywhere along a tall multi-row edge.
pub fn nearest_multi_lane_edge_anchor(
    step: &Step,
    rect: Rect,
    world_pt: Point,
    edge_tol: f64,
) -> Option<(Side, Option<u16>)> {
    if !step.is_multi_row() || step.kind == StepKind::Decision || rect.height <= 48.0 {
        return None;
    }
    if world_pt.y < rect.y + 8.0 || world_pt.y > rect.bottom() - 8.0 {
        return None;
    }
    let raw_frac = ((world_pt.y - rect.y) / rect.height).clamp(0.05, 0.95);
    let left_pt = end_point_step_at(step.kind, rect, Side::Left, raw_frac);
    let right_pt = end_point_step_at(step.kind, rect, Side::Right, raw_frac);
    let d_left = (world_pt.x - left_pt.x).abs();
    let d_right = (world_pt.x - right_pt.x).abs();
    let side = if d_left <= edge_tol && d_left <= d_right {
        Side::Left
    } else if d_right <= edge_tol {
        Side::Right
    } else {
        return None;
    };
    let snapped =
        (((raw_frac * 20.0).round() * 50.0) as u16).clamp(MIN_ANCHOR_PERMILLE, MAX_ANCHOR_PERMILLE);
    let anchor = (snapped != DEFAULT_ANCHOR_PERMILLE).then_some(snapped);
    Some((side, anchor))
}
