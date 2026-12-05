//! Frame, lane, step, document, and connector geometry calculations.

use std::collections::HashMap;

use crate::logo::Logo;
use crate::model::{End, Flow, Line, Point, Rect, Side, Step};
use crate::route::{OccupiedSegment, orthogonal_path, path_through, route_orthogonal_avoiding};
use crate::template::template_for;

#[derive(Debug, Clone, PartialEq)]
pub struct LaneBox {
    pub id: String,
    pub name: String,
    pub rect: Rect,
    pub header: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: f64,
    pub height: f64,
    pub title: Rect,
    pub logo: Rect,
    pub code: Rect,
    pub lanes: Vec<LaneBox>,
}

pub fn step_by_id(flow: &Flow) -> HashMap<&str, &Step> {
    flow.steps
        .iter()
        .map(|step| (step.id.as_str(), step))
        .collect()
}

/// Page coordinates of a line end on a step.
pub fn end_point(step: &Step, end: &End) -> Point {
    match end.side {
        Side::Left => Point::new(step.x, step.y + step.height * end.at),
        Side::Right => Point::new(step.x + step.width, step.y + step.height * end.at),
        Side::Top => Point::new(step.x + step.width * end.at, step.y),
        Side::Bottom => Point::new(step.x + step.width * end.at, step.y + step.height),
    }
}

/// Full orthogonal polyline of a single line (without obstacle context).
pub fn line_path<S: std::hash::BuildHasher>(
    line: &Line,
    steps: &HashMap<&str, &Step, S>,
) -> Vec<Point> {
    let Some(from) = steps.get(line.from.step.as_str()) else {
        return Vec::new();
    };
    let Some(to) = steps.get(line.to.step.as_str()) else {
        return Vec::new();
    };
    let a = end_point(from, &line.from);
    let b = end_point(to, &line.to);
    if line.via.is_empty() {
        orthogonal_path(a, line.from.side, b, line.to.side, None)
    } else {
        path_through(a, line.from.side, &line.via, b, line.to.side)
    }
}

/// Route all lines in `flow` sequentially with obstacle avoidance around steps and
/// shared-track separation against earlier lines.
///
/// The editor, `.drawio` exporter, and `.vsdx` exporter all call this so all three show
/// identical obstacle-free paths.
pub fn route_all_lines(flow: &Flow) -> Vec<Vec<Point>> {
    let steps = step_by_id(flow);
    let obstacles: Vec<Rect> = flow.steps.iter().map(Step::rect).collect();
    let mut occupied: Vec<OccupiedSegment> = Vec::new();
    let mut paths: Vec<Vec<Point>> = Vec::with_capacity(flow.lines.len());

    for line in &flow.lines {
        let path = if let (Some(from), Some(to)) = (
            steps.get(line.from.step.as_str()),
            steps.get(line.to.step.as_str()),
        ) {
            let a = end_point(from, &line.from);
            let b = end_point(to, &line.to);
            if line.via.is_empty() {
                route_orthogonal_avoiding(a, line.from.side, b, line.to.side, &obstacles, &occupied)
            } else {
                path_through(a, line.from.side, &line.via, b, line.to.side)
            }
        } else {
            Vec::new()
        };

        for pair in path.windows(2) {
            if let Some(seg) = OccupiedSegment::from_points(pair[0], pair[1]) {
                occupied.push(seg);
            }
        }
        paths.push(path);
    }
    paths
}

/// Position of a line label a little way along the first segment (max 24 px or half segment).
pub fn line_label_point(points: &[Point]) -> Option<Point> {
    let [a, b, ..] = points else {
        return None;
    };
    let length = (b.x - a.x).hypot(b.y - a.y);
    let denom = if length > 1e-6 { length } else { 1.0 };
    let along = 24.0_f64.min(denom / 2.0);
    Some(Point::new(
        a.x + ((b.x - a.x) / denom) * along,
        a.y + ((b.y - a.y) / denom) * along,
    ))
}

/// Document box (88 x 50 px) overlapping the bottom-right corner of a step.
pub fn document_box(step: &Step) -> Rect {
    let width = 88.0;
    let height = 50.0;
    Rect::new(
        step.x + step.width - width / 3.0,
        step.y + step.height - height / 3.0,
        width,
        height,
    )
}

/// True when a step displays its top-left number badge (toggleable on Process, Decision, Subprocess).
pub fn shows_number(step: &Step) -> bool {
    step.kind.allows_document() && !step.number.trim().is_empty()
}

/// Visual bottom coordinate of `step`, including its attached document callout when present.
pub fn step_visual_bottom(step: &Step) -> f64 {
    let base = step.y + step.height;
    if step.kind.allows_document() && step.document.is_some() {
        base.max(document_box(step).bottom())
    } else {
        base
    }
}

/// Top-left number box (16 x 14 px) of a process step.
pub const fn number_box(step: &Step) -> Rect {
    Rect::new(step.x, step.y, 16.0, 14.0)
}

/// Logo bounding box centered inside `box_rect` with a 12 px margin.
pub fn logo_place(box_rect: Rect, logo: &Logo) -> Rect {
    let margin = 12.0;
    let scale = ((box_rect.width - 2.0 * margin) / logo.width)
        .min((box_rect.height - 2.0 * margin) / logo.height);
    let width = logo.width * scale;
    let height = logo.height * scale;
    Rect::new(
        box_rect.x + (box_rect.width - width) / 2.0,
        box_rect.y + (box_rect.height - height) / 2.0,
        width,
        height,
    )
}

/// Compute the full template frame (title bar, logo box, code box, and stacked lanes).
pub fn frame_of(flow: &Flow) -> Frame {
    let spec = template_for(&flow.template).frame;
    let routed = route_all_lines(flow);

    let mut right = spec.lane_header_width + 400.0;
    for step in &flow.steps {
        right = right.max(step.x + step.width);
        if step.kind.allows_document() && step.document.is_some() {
            let doc = document_box(step);
            right = right.max(doc.right());
        }
    }
    for path in &routed {
        for point in path {
            right = right.max(point.x);
        }
    }

    let width = right + spec.margin;
    let mut y = spec.title_height + spec.gap;
    let mut lanes = Vec::with_capacity(flow.lanes.len());
    for lane in &flow.lanes {
        lanes.push(LaneBox {
            id: lane.id.clone(),
            name: lane.name.clone(),
            rect: Rect::new(0.0, y, width, lane.height),
            header: Rect::new(0.0, y, spec.lane_header_width, lane.height),
        });
        y += lane.height;
    }

    Frame {
        width,
        height: y,
        title: Rect::new(0.0, 0.0, width, spec.title_height),
        logo: Rect::new(0.0, 0.0, spec.logo_width, spec.title_height),
        code: Rect::new(
            width - spec.code_width,
            0.0,
            spec.code_width,
            spec.title_height,
        ),
        lanes,
    }
}

/// Return the side of `step` closest to `point`.
pub fn nearest_side(step: &Step, point: Point) -> Side {
    let distances = [
        (Side::Left, (point.x - step.x).abs()),
        (Side::Right, (step.x + step.width - point.x).abs()),
        (Side::Top, (point.y - step.y).abs()),
        (Side::Bottom, (step.y + step.height - point.y).abs()),
    ];
    let mut best = distances[0];
    for candidate in &distances[1..] {
        if candidate.1 < best.1 {
            best = *candidate;
        }
    }
    best.0
}
