//! Pure geometric hit-testing and direct-manipulation helpers for the canvas.

use flow_core::{
    Flow, Point, Rect, Side, Step, StepKind, document_box, end_point, frame_of, route_all_lines,
    style::{MIN_STEP_HEIGHT, MIN_STEP_WIDTH, SNAP_GRID},
};

/// The 8 resize handles shown around a selected step (Rule B6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeHandle {
    NorthWest,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
}

impl ResizeHandle {
    pub const ALL: [Self; 8] = [
        Self::NorthWest,
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
    ];

    pub fn position(self, rect: Rect) -> Point {
        match self {
            Self::NorthWest => Point::new(rect.x, rect.y),
            Self::North => Point::new(rect.x + rect.width / 2.0, rect.y),
            Self::NorthEast => Point::new(rect.right(), rect.y),
            Self::East => Point::new(rect.right(), rect.y + rect.height / 2.0),
            Self::SouthEast => Point::new(rect.right(), rect.bottom()),
            Self::South => Point::new(rect.x + rect.width / 2.0, rect.bottom()),
            Self::SouthWest => Point::new(rect.x, rect.bottom()),
            Self::West => Point::new(rect.x, rect.y + rect.height / 2.0),
        }
    }

    /// Compute the resized rectangle from an initial rect and current dragged pointer world position.
    pub fn apply(self, start: Rect, world_pt: Point) -> Rect {
        let mut left = start.x;
        let mut right = start.right();
        let mut top = start.y;
        let mut bottom = start.bottom();

        let snapped_x = (world_pt.x / SNAP_GRID).round() * SNAP_GRID;
        let snapped_y = (world_pt.y / SNAP_GRID).round() * SNAP_GRID;

        match self {
            Self::NorthWest | Self::West | Self::SouthWest => {
                left = snapped_x.min(right - MIN_STEP_WIDTH);
            }
            Self::NorthEast | Self::East | Self::SouthEast => {
                right = snapped_x.max(left + MIN_STEP_WIDTH);
            }
            Self::North | Self::South => {}
        }

        match self {
            Self::NorthWest | Self::North | Self::NorthEast => {
                top = snapped_y.min(bottom - MIN_STEP_HEIGHT);
            }
            Self::SouthWest | Self::South | Self::SouthEast => {
                bottom = snapped_y.max(top + MIN_STEP_HEIGHT);
            }
            Self::East | Self::West => {}
        }

        Rect::new(left, top, right - left, bottom - top)
    }
}

/// A draggable middle segment grip on a selected connector (Rule C6).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentGrip {
    pub segment: usize,
    pub vertical: bool,
    pub center: Point,
}

/// Geometry of a Visio `AutoConnect` hover arrow around a step (Rules D1, D2, D6).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoConnectGeometry {
    pub side: Side,
    /// Visual arrow triangle box in world coordinates.
    pub arrow_rect: Rect,
    /// Bridge hover area reaching back to the step border so arrows do not flicker (Rule D2).
    pub bridge_rect: Rect,
    /// Floating 4-shape mini menu container box in world coordinates.
    pub menu_rect: Rect,
}

pub fn autoconnect_geometry(step: &Step, side: Side, zoom: f64) -> AutoConnectGeometry {
    let inv = (1.0 / zoom).clamp(0.4, 2.5);
    let gap = 12.0 * inv;
    let size = 18.0 * inv;
    let half = size / 2.0;
    let cx = step.x + step.width / 2.0;
    let cy = step.y + step.height / 2.0;

    let (arrow_rect, bridge_rect) = match side {
        Side::Right => (
            Rect::new(step.x + step.width + gap, cy - half, size, size),
            Rect::new(
                step.x + step.width,
                cy - half - 4.0 * inv,
                gap + size + 4.0 * inv,
                size + 8.0 * inv,
            ),
        ),
        Side::Left => (
            Rect::new(step.x - gap - size, cy - half, size, size),
            Rect::new(
                step.x - gap - size - 4.0 * inv,
                cy - half - 4.0 * inv,
                gap + size + 4.0 * inv,
                size + 8.0 * inv,
            ),
        ),
        Side::Bottom => (
            Rect::new(cx - half, step.y + step.height + gap, size, size),
            Rect::new(
                cx - half - 4.0 * inv,
                step.y + step.height,
                size + 8.0 * inv,
                gap + size + 4.0 * inv,
            ),
        ),
        Side::Top => (
            Rect::new(cx - half, step.y - gap - size, size, size),
            Rect::new(
                cx - half - 4.0 * inv,
                step.y - gap - size - 4.0 * inv,
                size + 8.0 * inv,
                gap + size + 4.0 * inv,
            ),
        ),
    };

    let item_size = 26.0 * inv;
    let pad = 4.0 * inv;
    let menu_gap = 4.0 * inv;
    let menu_w = item_size * 4.0 + pad * 2.0 + 6.0 * inv;
    let menu_h = item_size + pad * 2.0;
    let arrow_center_x = arrow_rect.x + arrow_rect.width / 2.0;
    let menu_y = if side == Side::Top {
        arrow_rect.y - menu_gap - menu_h
    } else {
        arrow_rect.bottom() + menu_gap
    };
    let menu_rect = Rect::new(arrow_center_x - menu_w / 2.0, menu_y, menu_w, menu_h);

    AutoConnectGeometry {
        side,
        arrow_rect,
        bridge_rect,
        menu_rect,
    }
}

/// Return the 4 mini-menu shape buttons and their world rectangles (Rule D6).
pub fn autoconnect_menu_items(geom: AutoConnectGeometry, zoom: f64) -> [(StepKind, Rect); 4] {
    let inv = (1.0 / zoom).clamp(0.4, 2.5);
    let pad = 4.0 * inv;
    let item_size = 26.0 * inv;
    let gap = 2.0 * inv;
    let mut out = [(StepKind::Process, Rect::new(0.0, 0.0, 0.0, 0.0)); 4];
    for (idx, &(kind, _)) in StepKind::QUICK_MENU.iter().enumerate() {
        let x = geom.menu_rect.x + pad + (idx as f64) * (item_size + gap);
        let y = geom.menu_rect.y + pad;
        out[idx] = (kind, Rect::new(x, y, item_size, item_size));
    }
    out
}

/// Find the topmost step containing `world_pt` (including its attached document callout).
pub fn hit_step(flow: &Flow, world_pt: Point) -> Option<&Step> {
    flow.steps.iter().rev().find(|step| {
        step.rect().contains(world_pt)
            || (step.kind.allows_document()
                && step.document.is_some()
                && document_box(step).contains(world_pt))
    })
}

/// Hit-test the 8 resize handles of a step.
pub fn hit_resize_handle(step: &Step, world_pt: Point, zoom: f64) -> Option<ResizeHandle> {
    let radius = 7.0 / zoom;
    let rect = step.rect();
    for handle in ResizeHandle::ALL {
        let pos = handle.position(rect);
        if (world_pt.x - pos.x).abs() <= radius && (world_pt.y - pos.y).abs() <= radius {
            return Some(handle);
        }
    }
    None
}

/// Hit-test the 4 midpoint connection points on a step's sides.
pub fn hit_connection_point(step: &Step, world_pt: Point, zoom: f64) -> Option<Side> {
    let radius = 8.0 / zoom;
    for side in Side::ALL {
        let pt = end_point(
            step,
            &flow_core::End {
                step: step.id.clone(),
                side,
                at: 0.5,
            },
        );
        if pt.distance(world_pt) <= radius {
            return Some(side);
        }
    }
    None
}

/// Compute middle-segment drag grips for a connector polyline.
pub fn segment_grips(path: &[Point]) -> Vec<SegmentGrip> {
    let mut grips = Vec::new();
    if path.len() < 4 {
        return grips;
    }
    for index in 1..path.len() - 2 {
        let a = path[index];
        let b = path[index + 1];
        let vertical = (a.x - b.x).abs() < 0.5;
        grips.push(SegmentGrip {
            segment: index,
            vertical,
            center: Point::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y)),
        });
    }
    grips
}

/// Hit-test segment grips of a selected line.
pub fn hit_segment_grip(path: &[Point], world_pt: Point, zoom: f64) -> Option<SegmentGrip> {
    let inv = 1.0 / zoom;
    for grip in segment_grips(path) {
        let half_w = if grip.vertical { 7.0 * inv } else { 12.0 * inv };
        let half_h = if grip.vertical { 12.0 * inv } else { 7.0 * inv };
        if (world_pt.x - grip.center.x).abs() <= half_w
            && (world_pt.y - grip.center.y).abs() <= half_h
        {
            return Some(grip);
        }
    }
    None
}

/// Apply a drag offset to a middle segment, snapping to the 10 px grid.
pub fn apply_segment_drag(
    base_path: &[Point],
    segment: usize,
    vertical: bool,
    world_pt: Point,
) -> Vec<Point> {
    let snapped =
        ((if vertical { world_pt.x } else { world_pt.y }) / SNAP_GRID).round() * SNAP_GRID;
    base_path
        .iter()
        .enumerate()
        .map(|(index, &pt)| {
            if index == segment || index == segment + 1 {
                if vertical {
                    Point::new(snapped, pt.y)
                } else {
                    Point::new(pt.x, snapped)
                }
            } else {
                pt
            }
        })
        .collect()
}

/// Hit-test a connector line within `tolerance_px` screen pixels.
pub fn hit_line(flow: &Flow, world_pt: Point, zoom: f64) -> Option<String> {
    let paths = route_all_lines(flow);
    let tolerance = (8.0 / zoom).max(4.0);
    for (line, path) in flow.lines.iter().zip(paths.iter()).rev() {
        for pair in path.windows(2) {
            if point_to_segment_distance(world_pt, pair[0], pair[1]) <= tolerance {
                return Some(line.id.clone());
            }
        }
    }
    None
}

/// Hit-test the endpoints of a selected line to allow reconnecting either end.
pub fn hit_line_endpoint(path: &[Point], world_pt: Point, zoom: f64) -> Option<bool> {
    let radius = 9.0 / zoom;
    let first = *path.first()?;
    let last = *path.last()?;
    if first.distance(world_pt) <= radius {
        return Some(true); // from-end
    }
    if last.distance(world_pt) <= radius {
        return Some(false); // to-end
    }
    None
}

fn point_to_segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-9 {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    let proj = Point::new(a.x + t * dx, a.y + t * dy);
    p.distance(proj)
}

/// Hit-test the bottom divider border of any swimlane for vertical height resizing.
///
/// Returns `(lane_id, current_lane_height)` when `world_pt` is within `6 px` (screen)
/// of a swimlane's bottom horizontal border.
pub fn hit_lane_divider(flow: &Flow, world_pt: Point, zoom: f64) -> Option<(String, f64)> {
    let frame = frame_of(flow);
    if world_pt.x < 0.0 || world_pt.x > frame.width {
        return None;
    }
    let tolerance = (6.0 / zoom).max(3.0);
    for lane in &frame.lanes {
        if (world_pt.y - lane.rect.bottom()).abs() <= tolerance {
            return Some((lane.id.clone(), lane.rect.height));
        }
    }
    None
}

/// Hit-test swimlane left header strips (Visio lane selection, inline rename, and reorder handle).
///
/// Returns `(lane_id, lane_index)` when `world_pt` falls inside a swimlane header.
pub fn hit_lane_header(flow: &Flow, world_pt: Point) -> Option<(String, usize)> {
    let frame = frame_of(flow);
    for (idx, lane) in frame.lanes.iter().enumerate() {
        if lane.header.contains(world_pt) {
            return Some((lane.id.clone(), idx));
        }
    }
    None
}

/// Compute the swimlane insertion boundary index (`0..=lanes.len()`) closest to `world_y`
/// when dragging a new `Swimlane` from the stencil onto the diagram.
pub fn lane_insert_index_at(flow: &Flow, world_y: f64) -> usize {
    let frame = frame_of(flow);
    for (idx, lane) in frame.lanes.iter().enumerate() {
        let mid_y = lane.rect.y + lane.rect.height / 2.0;
        if world_y < mid_y {
            return idx;
        }
    }
    frame.lanes.len()
}

/// Compute the target reorder index (`0..lanes.len()`) when dragging an existing swimlane header
/// to vertical coordinate `world_y`.
pub fn lane_reorder_target_index(flow: &Flow, lane_id: &str, world_y: f64) -> usize {
    let frame = frame_of(flow);
    let count = frame.lanes.len();
    if count <= 1 {
        return 0;
    }
    let from_idx = frame
        .lanes
        .iter()
        .position(|l| l.id == lane_id)
        .unwrap_or(0);
    let insert_slot = lane_insert_index_at(flow, world_y);
    if insert_slot > from_idx {
        (insert_slot - 1).min(count - 1)
    } else {
        insert_slot.min(count - 1)
    }
}

/// Return `true` when `step_id` already has a connector attached on `side`.
///
/// Matches Visio's `AutoConnect` rule of showing blue quick-connect triangles only on
/// available sides.
pub fn is_side_occupied(flow: &Flow, step_id: &str, side: Side) -> bool {
    flow.lines.iter().any(|line| {
        (line.from.step == step_id && line.from.side == side)
            || (line.to.step == step_id && line.to.side == side)
    })
}
