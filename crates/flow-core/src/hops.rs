//! Connector crossing jump arcs (hops) where a later line jumps over an earlier line.

use crate::metrics::HopsMetrics;
use crate::model::Point;
use crate::style::JUMP_SIZE;

pub const HOP_RADIUS: f64 = JUMP_SIZE / 2.0;

/// A crossing hop along segment `segment` (from `path[segment]` to `path[segment + 1]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hop {
    pub segment: usize,
    pub at: Point,
}

#[derive(Debug, Clone, Copy)]
struct Piece {
    a: Point,
    b: Point,
    horizontal: bool,
}

fn pieces(path: &[Point]) -> Vec<Option<Piece>> {
    path.windows(2)
        .map(|pair| {
            let a = pair[0];
            let b = pair[1];
            if (a.y - b.y).abs() < 0.5 {
                Some(Piece {
                    a,
                    b,
                    horizontal: true,
                })
            } else if (a.x - b.x).abs() < 0.5 {
                Some(Piece {
                    a,
                    b,
                    horizontal: false,
                })
            } else {
                None
            }
        })
        .collect()
}

fn inside(value: f64, u: f64, v: f64, margin: f64) -> bool {
    value > u.min(v) + margin && value < u.max(v) - margin
}

/// Compute jump hops for every line path. Each line jumps over earlier lines in list order.
pub fn line_hops(paths: &[Vec<Point>]) -> Vec<Vec<Hop>> {
    line_hops_with_metrics(paths).0
}

/// Compute jump hops for every line path and return deterministic [`HopsMetrics`].
pub fn line_hops_with_metrics(paths: &[Vec<Point>]) -> (Vec<Vec<Hop>>, HopsMetrics) {
    let all: Vec<Vec<Option<Piece>>> = paths.iter().map(|p| pieces(p)).collect();
    let mut metrics = HopsMetrics::default();

    let result = all
        .iter()
        .enumerate()
        .map(|(index, own)| {
            let mut hops = Vec::new();
            for (segment, maybe_piece) in own.iter().enumerate() {
                let Some(piece) = *maybe_piece else {
                    continue;
                };
                let mut found: Vec<Point> = Vec::new();
                for earlier in &all[..index] {
                    for maybe_other in earlier {
                        let Some(other) = *maybe_other else {
                            continue;
                        };
                        if other.horizontal == piece.horizontal {
                            continue;
                        }
                        metrics.segments_checked += 1;
                        let at = if piece.horizontal {
                            Point::new(other.a.x, piece.a.y)
                        } else {
                            Point::new(piece.a.x, other.a.y)
                        };
                        let (along, across, u, v, p, q) = if piece.horizontal {
                            (at.x, at.y, piece.a.x, piece.b.x, other.a.y, other.b.y)
                        } else {
                            (at.y, at.x, piece.a.y, piece.b.y, other.a.x, other.b.x)
                        };
                        if inside(along, u, v, HOP_RADIUS + 1.0) && inside(across, p, q, 0.5) {
                            found.push(at);
                        }
                    }
                }
                let start = if piece.horizontal {
                    piece.a.x
                } else {
                    piece.a.y
                };
                found.sort_by(|m, n| {
                    let dm = if piece.horizontal {
                        (m.x - start).abs()
                    } else {
                        (m.y - start).abs()
                    };
                    let dn = if piece.horizontal {
                        (n.x - start).abs()
                    } else {
                        (n.y - start).abs()
                    };
                    dm.total_cmp(&dn)
                });
                let mut last_kept: Option<Point> = None;
                for at in found {
                    if let Some(prev) = last_kept
                        && at.distance(prev) <= 2.0 * HOP_RADIUS + 1.0
                    {
                        continue;
                    }
                    last_kept = Some(at);
                    hops.push(Hop { segment, at });
                }
            }
            metrics.hops_found += hops.len();
            hops
        })
        .collect();

    (result, metrics)
}

/// Build an SVG path string with semicircular hop arcs bending up on horizontal segments
/// and right on vertical segments.
pub fn svg_path_with_hops(points: &[Point], hops: &[Hop]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (index, &point) in points.iter().enumerate() {
        if index == 0 {
            parts.push(format!("M{} {}", point.x, point.y));
            continue;
        }
        let a = points[index - 1];
        let dx = signum_zero(point.x - a.x);
        let dy = signum_zero(point.y - a.y);
        for hop in hops.iter().filter(|item| item.segment == index - 1) {
            let before = Point::new(hop.at.x - dx * HOP_RADIUS, hop.at.y - dy * HOP_RADIUS);
            let after = Point::new(hop.at.x + dx * HOP_RADIUS, hop.at.y + dy * HOP_RADIUS);
            let sweep = i32::from(dx > 0.0 || dy > 0.0);
            parts.push(format!("L{} {}", before.x, before.y));
            parts.push(format!(
                "A{HOP_RADIUS} {HOP_RADIUS} 0 0 {sweep} {} {}",
                after.x, after.y
            ));
        }
        parts.push(format!("L{} {}", point.x, point.y));
    }
    parts.join(" ")
}

pub(crate) fn signum_zero(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}
