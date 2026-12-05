//! Pure geometric hit-testing and strict-grid interaction helpers for the canvas.

use flow_core::{
    CELL_WIDTH, ComputedLayout, Flow, GridSlot, Point, Rect, Side, Step, StepKind,
    document_box_rect, end_point_rect,
};

/// Interactive action button in the column header bar above the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnHeaderHit {
    InsertBefore(u16),
    Delete(u16),
}

/// Geometry of a Visio `AutoConnect` hover arrow around a step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoConnectGeometry {
    pub side: Side,
    /// Visual arrow triangle box in world coordinates.
    pub arrow_rect: Rect,
    /// Bridge hover area reaching back to the step border so arrows do not flicker.
    pub bridge_rect: Rect,
    /// Floating 4-shape mini menu container box in world coordinates.
    pub menu_rect: Rect,
}

/// Number of columns rendered inside the diagram frame (occupied columns, or 4 on an empty sheet).
pub fn visible_col_count(layout: &ComputedLayout) -> u16 {
    layout.col_count().max(4)
}

/// World rectangle of column `col`'s header pill above the diagram title bar.
pub fn column_header_rect(flow: &Flow, layout: &ComputedLayout, col: u16) -> Rect {
    let x = layout.col_x(flow, col);
    Rect::new(x, -26.0, CELL_WIDTH, 20.0)
}

/// World rectangles of the `+` (insert column before) and `x` (delete column) mini buttons
/// inside a column header pill.
pub fn column_header_buttons(header: Rect) -> (Rect, Rect) {
    let btn_w = 18.0;
    let btn_h = 16.0;
    let y = header.y + (header.height - btn_h) / 2.0;
    let insert_rect = Rect::new(header.x + 3.0, y, btn_w, btn_h);
    let delete_rect = Rect::new(header.right() - btn_w - 3.0, y, btn_w, btn_h);
    (insert_rect, delete_rect)
}

/// Hit-test column header insert/delete controls when the grid overlay is visible.
pub fn hit_column_header(
    flow: &Flow,
    layout: &ComputedLayout,
    world_pt: Point,
    show_grid: bool,
) -> Option<ColumnHeaderHit> {
    if !show_grid {
        return None;
    }
    let visible = visible_col_count(layout);
    for col in 0..visible {
        let header = column_header_rect(flow, layout, col);
        if !header.contains(world_pt) {
            continue;
        }
        let (ins, del) = column_header_buttons(header);
        if ins.contains(world_pt) {
            return Some(ColumnHeaderHit::InsertBefore(col));
        }
        if del.contains(world_pt) && col < layout.col_count() {
            return Some(ColumnHeaderHit::Delete(col));
        }
    }
    None
}

pub fn autoconnect_geometry(step_rect: Rect, side: Side, zoom: f64) -> AutoConnectGeometry {
    let inv = (1.0 / zoom).clamp(0.4, 2.5);
    let gap = 12.0 * inv;
    let size = 18.0 * inv;
    let half = size / 2.0;
    let cx = step_rect.x + step_rect.width / 2.0;
    let cy = step_rect.y + step_rect.height / 2.0;

    let (arrow_rect, bridge_rect) = match side {
        Side::Right => (
            Rect::new(step_rect.right() + gap, cy - half, size, size),
            Rect::new(
                step_rect.right(),
                cy - half - 4.0 * inv,
                gap + size + 4.0 * inv,
                size + 8.0 * inv,
            ),
        ),
        Side::Left => (
            Rect::new(step_rect.x - gap - size, cy - half, size, size),
            Rect::new(
                step_rect.x - gap - size - 4.0 * inv,
                cy - half - 4.0 * inv,
                gap + size + 4.0 * inv,
                size + 8.0 * inv,
            ),
        ),
        Side::Bottom => (
            Rect::new(cx - half, step_rect.bottom() + gap, size, size),
            Rect::new(
                cx - half - 4.0 * inv,
                step_rect.bottom(),
                size + 8.0 * inv,
                gap + size + 4.0 * inv,
            ),
        ),
        Side::Top => (
            Rect::new(cx - half, step_rect.y - gap - size, size, size),
            Rect::new(
                cx - half - 4.0 * inv,
                step_rect.y - gap - size - 4.0 * inv,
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

/// Return the 4 mini-menu shape buttons and their world rectangles.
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
pub fn hit_step<'a>(flow: &'a Flow, layout: &ComputedLayout, world_pt: Point) -> Option<&'a Step> {
    flow.steps.iter().rev().find(|step| {
        let Some(rect) = layout.step_rect(&step.id) else {
            return false;
        };
        rect.contains(world_pt)
            || (step.kind.allows_document()
                && step.document.is_some()
                && document_box_rect(rect).contains(world_pt))
    })
}

/// Hit-test the 4 midpoint connection points on a step's sides.
pub fn hit_connection_point(step_rect: Rect, world_pt: Point, zoom: f64) -> Option<Side> {
    let radius = 8.0 / zoom;
    for side in Side::ALL {
        let pt = end_point_rect(step_rect, side);
        if pt.distance(world_pt) <= radius {
            return Some(side);
        }
    }
    None
}

/// Hit-test a connector line within `tolerance_px` screen pixels.
pub fn hit_line(
    flow: &Flow,
    layout: &ComputedLayout,
    world_pt: Point,
    zoom: f64,
) -> Option<String> {
    let tolerance = (8.0 / zoom).max(4.0);
    for (line, path) in flow.lines.iter().zip(layout.line_paths.iter()).rev() {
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

/// Hit-test swimlane left header strips (lane selection, inline rename, and reorder handle).
pub fn hit_lane_header(layout: &ComputedLayout, world_pt: Point) -> Option<(String, usize)> {
    for (idx, lane) in layout.frame.lanes.iter().enumerate() {
        if lane.header.contains(world_pt) {
            return Some((lane.id.clone(), idx));
        }
    }
    None
}

/// Hit-test an empty or occupied grid cell inside the swimlane body.
///
/// Allows dropping one column past the rightmost occupied column to append a new column.
pub fn hit_grid_slot(flow: &Flow, layout: &ComputedLayout, world_pt: Point) -> Option<GridSlot> {
    layout.slot_at_point(flow, world_pt, visible_col_count(layout).saturating_add(1))
}

/// Compute the swimlane insertion boundary index (`0..=lanes.len()`) closest to `world_y`.
pub fn lane_insert_index_at(layout: &ComputedLayout, world_y: f64) -> usize {
    for (idx, lane) in layout.frame.lanes.iter().enumerate() {
        let mid_y = lane.rect.y + lane.rect.height / 2.0;
        if world_y < mid_y {
            return idx;
        }
    }
    layout.frame.lanes.len()
}

/// Compute the target reorder index (`0..lanes.len()`) when dragging an existing swimlane header.
pub fn lane_reorder_target_index(layout: &ComputedLayout, lane_id: &str, world_y: f64) -> usize {
    let count = layout.frame.lanes.len();
    if count <= 1 {
        return 0;
    }
    let from_idx = layout
        .frame
        .lanes
        .iter()
        .position(|l| l.id == lane_id)
        .unwrap_or(0);
    let insert_slot = lane_insert_index_at(layout, world_y);
    if insert_slot > from_idx {
        (insert_slot - 1).min(count - 1)
    } else {
        insert_slot.min(count - 1)
    }
}

/// Return `true` when `step_id` already has a resolved connector attached on `side`.
pub fn is_side_occupied(flow: &Flow, layout: &ComputedLayout, step_id: &str, side: Side) -> bool {
    flow.lines
        .iter()
        .zip(layout.resolved_ends.iter())
        .any(|(line, &(from_side, to_side))| {
            (line.from.step == step_id && from_side == side)
                || (line.to.step == step_id && to_side == side)
        })
}
