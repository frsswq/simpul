//! Visio-style dynamic glue: automatic port side selection for unpinned connectors.

use std::collections::{HashMap, HashSet};

use crate::model::{Flow, Side, Step};

/// Pick the cleanest orthogonal `(from_side, to_side)` attachment pair between two steps,
/// matching Microsoft Visio's dynamic glue behavior:
/// - Vertically overlapping steps connect horizontally (`Right -> Left` / `Left -> Right`).
/// - Horizontally overlapping steps connect vertically (`Bottom -> Top` / `Top -> Bottom`).
/// - Diagonal cross-lane steps use a clean single-bend L-route (`Right/Left -> Top/Bottom`
///   when horizontal distance dominates, or `Bottom/Top -> Left/Right` when vertical distance
///   dominates).
pub fn best_sides_between(from: &Step, to: &Step) -> (Side, Side) {
    let a = from.center();
    let b = to.center();
    let dx = b.x - a.x;
    let dy = b.y - a.y;

    let y_overlap = (from.y + from.height).min(to.y + to.height) - from.y.max(to.y);
    let x_overlap = (from.x + from.width).min(to.x + to.width) - from.x.max(to.x);

    if y_overlap > 4.0 {
        return if dx >= 0.0 {
            (Side::Right, Side::Left)
        } else {
            (Side::Left, Side::Right)
        };
    }

    if x_overlap > 4.0 {
        return if dy >= 0.0 {
            (Side::Bottom, Side::Top)
        } else {
            (Side::Top, Side::Bottom)
        };
    }

    let horiz = if dx >= 0.0 { Side::Right } else { Side::Left };
    let vert = if dy >= 0.0 { Side::Bottom } else { Side::Top };
    if dx.abs() >= dy.abs() {
        (horiz, vert.opposite())
    } else {
        (vert, horiz.opposite())
    }
}

/// Re-evaluate attachment sides on unpinned connectors (`!pinned && via.is_empty()`)
/// connected to any step in `moved_steps`.
pub fn reorient_unpinned_lines<S: std::hash::BuildHasher>(
    flow: &Flow,
    moved_steps: &HashSet<String, S>,
) -> Flow {
    if moved_steps.is_empty() || flow.lines.is_empty() {
        return flow.clone();
    }
    let steps: HashMap<&str, &Step> = flow.steps.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut out = flow.clone();
    for line in &mut out.lines {
        if line.pinned || !line.via.is_empty() {
            continue;
        }
        if !moved_steps.contains(&line.from.step) && !moved_steps.contains(&line.to.step) {
            continue;
        }
        if let (Some(&from_step), Some(&to_step)) = (
            steps.get(line.from.step.as_str()),
            steps.get(line.to.step.as_str()),
        ) {
            let (from_side, to_side) = best_sides_between(from_step, to_step);
            line.from.side = from_side;
            line.to.side = to_side;
        }
    }
    out
}
