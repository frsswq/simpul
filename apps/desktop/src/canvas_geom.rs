//! Pure geometric hit-testing and spatial strict-grid drop target resolution for the canvas.

use flow_core::{
    CELL_HEIGHT, ComputedLayout, Flow, GridSlot, Point, Rect, SOP_TEMPLATE, Side, Step, StepKind,
    document_box_rect, nearest_multi_lane_edge_anchor, step_connection_ports,
};

/// Spatial target on the strict swimlane-column grid when dragging or dropping a shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GridDropTarget {
    /// Existing grid cell `(lane, track, col)`: places/moves into empty cell, or swaps if occupied.
    Cell(GridSlot),
    /// Vertical insertion corridor before `col` (or appending at `col == col_count`).
    InsertColumn { lane: String, track: u16, col: u16 },
    /// Horizontal insertion strip inside `lane` (top of lane, bottom of lane, or between tracks).
    InsertTrack {
        lane: String,
        insert_track: u16,
        col: u16,
    },
}

impl GridDropTarget {
    pub(crate) fn lane_id(&self) -> &str {
        match self {
            Self::Cell(slot) => &slot.lane,
            Self::InsertColumn { lane, .. } | Self::InsertTrack { lane, .. } => lane,
        }
    }
}

/// Geometry of a Visio `AutoConnect` hover arrow and floating mini shape menu around a step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AutoConnectGeometry {
    pub side: Side,
    pub has_same_lane_row: bool,
    /// Visual arrow triangle box in world coordinates.
    pub arrow_rect: Rect,
    /// Bridge hover area reaching back to the step border so arrows do not flicker.
    pub bridge_rect: Rect,
    /// Floating mini menu container box in world coordinates.
    pub menu_rect: Rect,
}

/// One clickable shape item inside the `AutoConnect` hover mini menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AutoConnectMenuItem {
    pub kind: StepKind,
    pub same_lane: bool,
    pub rect: Rect,
}

/// True when `step_id` has an adjacent swimlane in the `Top` or `Bottom` direction, so the
/// `AutoConnect` mini menu offers both adjacent-lane and same-lane row choices.
pub(crate) fn has_adjacent_lane(flow: &Flow, step_id: &str, side: Side) -> bool {
    let Some(step) = flow.steps.iter().find(|s| s.id == step_id) else {
        return false;
    };
    let Some((start_idx, end_idx)) = step.spanned_lane_range(&flow.lanes) else {
        return false;
    };
    match side {
        Side::Bottom => end_idx + 1 < flow.lanes.len(),
        Side::Top => start_idx > 0,
        Side::Left | Side::Right => false,
    }
}

/// World rectangles of the two square row-span handles on the top (`bottom == false`) or bottom
/// (`bottom == true`) corners of a selected spannable step.
///
/// The handles sit on the corners, Visio-style, so they never cover the side-midpoint connection
/// points. Their screen size stays at 7 px at every zoom level.
pub(crate) fn step_span_handle_rects(rect: Rect, bottom: bool, zoom: f64) -> [Rect; 2] {
    let side = 7.0 / zoom;
    let cy = if bottom { rect.bottom() } else { rect.y };
    [rect.x, rect.right()].map(|cx| Rect::new(cx - side * 0.5, cy - side * 0.5, side, side))
}

/// Hit-test the top (`Some(false)`) or bottom (`Some(true)`) vertical lane-span handle of `rect`.
pub(crate) fn hit_step_span_handle(rect: Rect, world_pt: Point, zoom: f64) -> Option<bool> {
    let pad = (4.0 / zoom).clamp(2.0, 10.0);
    [true, false].into_iter().find(|&bottom| {
        step_span_handle_rects(rect, bottom, zoom).iter().any(|r| {
            Rect::new(
                r.x - pad,
                r.y - pad,
                r.width + pad * 2.0,
                r.height + pad * 2.0,
            )
            .contains(world_pt)
        })
    })
}

pub(crate) fn autoconnect_geometry(
    step_rect: Rect,
    side: Side,
    has_same_lane_row: bool,
    zoom: f64,
) -> AutoConnectGeometry {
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
    let label_h = 13.0 * inv;
    let row_gap = 4.0 * inv;
    let menu_gap = 4.0 * inv;
    let menu_w = item_size * 4.0 + pad * 2.0 + 6.0 * inv;
    let menu_h = if has_same_lane_row {
        pad * 2.0 + (label_h + item_size) * 2.0 + row_gap
    } else {
        item_size + pad * 2.0
    };
    let arrow_center_x = arrow_rect.x + arrow_rect.width / 2.0;
    let menu_y = if side == Side::Top {
        arrow_rect.y - menu_gap - menu_h
    } else {
        arrow_rect.bottom() + menu_gap
    };
    let menu_rect = Rect::new(arrow_center_x - menu_w / 2.0, menu_y, menu_w, menu_h);

    AutoConnectGeometry {
        side,
        has_same_lane_row,
        arrow_rect,
        bridge_rect,
        menu_rect,
    }
}

/// Return clickable shape items inside the `AutoConnect` mini menu.
///
/// For `Top` / `Bottom` arrows with an adjacent swimlane, returns two rows:
/// row 0 for the adjacent swimlane and row 1 for a new row in the same swimlane.
pub(crate) fn autoconnect_menu_items(
    geom: AutoConnectGeometry,
    zoom: f64,
) -> Vec<AutoConnectMenuItem> {
    let inv = (1.0 / zoom).clamp(0.4, 2.5);
    let pad = 4.0 * inv;
    let item_size = 26.0 * inv;
    let gap = 2.0 * inv;
    let label_h = 13.0 * inv;
    let row_gap = 4.0 * inv;

    if !geom.has_same_lane_row {
        return StepKind::QUICK_MENU
            .iter()
            .enumerate()
            .map(|(idx, &(kind, _))| {
                let x = geom.menu_rect.x + pad + (idx as f64) * (item_size + gap);
                let y = geom.menu_rect.y + pad;
                AutoConnectMenuItem {
                    kind,
                    same_lane: false,
                    rect: Rect::new(x, y, item_size, item_size),
                }
            })
            .collect();
    }

    let mut out = Vec::with_capacity(8);
    let rows = [
        (false, geom.menu_rect.y + pad + label_h),
        (
            true,
            geom.menu_rect.y + pad + label_h + item_size + row_gap + label_h,
        ),
    ];
    for (same_lane, row_y) in rows {
        for (idx, &(kind, _)) in StepKind::QUICK_MENU.iter().enumerate() {
            let x = geom.menu_rect.x + pad + (idx as f64) * (item_size + gap);
            out.push(AutoConnectMenuItem {
                kind,
                same_lane,
                rect: Rect::new(x, row_y, item_size, item_size),
            });
        }
    }
    out
}

/// Resolve a world pointer position over the swimlanes into a strict spatial drop target:
/// - Existing cell (snap / swap)
/// - Between columns, before col 0, or past the right edge (`InsertColumn`)
/// - Top strip, bottom strip, or between rows of the same swimlane (`InsertTrack`)
pub(crate) fn hit_drop_target(
    flow: &Flow,
    layout: &ComputedLayout,
    world_pt: Point,
) -> Option<GridDropTarget> {
    let spec = SOP_TEMPLATE.frame;
    let first_lane = layout.lanes.first()?;
    let last_lane = layout.lanes.last()?;
    if world_pt.x < spec.lane_header_width
        || world_pt.y < first_lane.rect.y
        || world_pt.y > last_lane.rect.bottom()
    {
        return None;
    }

    let lane = layout
        .lanes
        .iter()
        .find(|l| world_pt.y >= l.rect.y && world_pt.y <= l.rect.bottom())
        .or_else(|| layout.lanes.last())?;

    if layout.columns.is_empty() {
        return Some(GridDropTarget::Cell(GridSlot::new(lane.id.clone(), 0, 0)));
    }

    let mut near_track = 0u16;
    let mut best_dy = f64::INFINITY;
    for (idx, &ty) in lane.track_ys.iter().enumerate() {
        let cy = ty + CELL_HEIGHT / 2.0;
        let dy = (world_pt.y - cy).abs();
        if dy < best_dy {
            best_dy = dy;
            near_track = idx as u16;
        }
    }

    let mut near_col = 0u16;
    let mut best_dx = f64::INFINITY;
    for band in &layout.columns {
        let dx = (world_pt.x - band.center_x()).abs();
        if dx < best_dx {
            best_dx = dx;
            near_col = band.col;
        }
    }

    // 1. Right of the last column -> append a new column cleanly.
    if let Some(last_col) = layout.columns.last()
        && world_pt.x > last_col.right() + 10.0
    {
        return Some(GridDropTarget::InsertColumn {
            lane: lane.id.clone(),
            track: near_track,
            col: layout.col_count(),
        });
    }

    // 2. Top strip, bottom strip, or between-row gap inside this same swimlane -> new row in lane.
    let lane_has_steps = flow.steps.iter().any(|s| s.lane == lane.id);
    if lane_has_steps
        && let (Some(&first_ty), Some(&last_ty)) = (lane.track_ys.first(), lane.track_ys.last())
    {
        if world_pt.y < first_ty {
            return Some(GridDropTarget::InsertTrack {
                lane: lane.id.clone(),
                insert_track: 0,
                col: near_col,
            });
        }
        if world_pt.y > last_ty + CELL_HEIGHT {
            return Some(GridDropTarget::InsertTrack {
                lane: lane.id.clone(),
                insert_track: lane.track_ys.len() as u16,
                col: near_col,
            });
        }
        for t in 0..lane.track_ys.len().saturating_sub(1) {
            let gap_top = lane.track_ys[t] + CELL_HEIGHT + 4.0;
            let gap_bottom = lane.track_ys[t + 1] - 4.0;
            if world_pt.y > gap_top && world_pt.y < gap_bottom {
                return Some(GridDropTarget::InsertTrack {
                    lane: lane.id.clone(),
                    insert_track: (t + 1) as u16,
                    col: near_col,
                });
            }
        }
    }

    // 3. Corridor before column 0 or between two adjacent columns -> insert column cleanly.
    if let Some(first_col) = layout.columns.first()
        && world_pt.x < first_col.x - 6.0
    {
        return Some(GridDropTarget::InsertColumn {
            lane: lane.id.clone(),
            track: near_track,
            col: 0,
        });
    }
    for pair in layout.columns.windows(2) {
        let gap_left = pair[0].right() + 6.0;
        let gap_right = pair[1].x - 6.0;
        if world_pt.x > gap_left && world_pt.x < gap_right {
            return Some(GridDropTarget::InsertColumn {
                lane: lane.id.clone(),
                track: near_track,
                col: pair[1].col,
            });
        }
    }

    // 4. Directly over an existing grid cell.
    Some(GridDropTarget::Cell(GridSlot::new(
        lane.id.clone(),
        near_track,
        near_col,
    )))
}

/// Find the topmost step containing `world_pt` (including its attached document callout).
pub(crate) fn hit_step<'a>(
    flow: &'a Flow,
    layout: &ComputedLayout,
    world_pt: Point,
) -> Option<&'a Step> {
    flow.steps.iter().rev().find(|step| {
        let Some(rect) = layout.step_rect(&step.id) else {
            return false;
        };
        rect.contains(world_pt)
            || (step.kind.allows_document()
                && step.document.is_some()
                && document_box_rect(rect, step.document.as_deref()).contains(world_pt))
    })
}

/// Hit-test all visible connection ports on `step` (4 canonical side midpoints, plus per-row
/// ports and free edge snapping along tall multi-row steps' `Left`/`Right` edges).
pub(crate) fn hit_connection_port(
    flow: &Flow,
    layout: &ComputedLayout,
    step: &Step,
    world_pt: Point,
    zoom: f64,
) -> Option<(Side, Option<u16>)> {
    let radius = 8.0 / zoom;
    let ports = step_connection_ports(flow, layout, step);
    let mut best: Option<(f64, Side, Option<u16>)> = None;
    for port in ports {
        let d = port.point.distance(world_pt);
        if d <= radius && best.is_none_or(|(bd, _, _)| d < bd) {
            best = Some((d, port.side, port.anchor));
        }
    }
    if let Some((_, side, anchor)) = best {
        return Some((side, anchor));
    }
    let rect = layout.step_rect(&step.id)?;
    nearest_multi_lane_edge_anchor(step, rect, world_pt, radius)
}

/// Resolve the nearest `(lane_id, track)` grid row to `world_y` across all swimlanes.
pub(crate) fn row_at_world_y(layout: &ComputedLayout, world_y: f64) -> Option<(String, u16)> {
    let mut best: Option<(f64, &str, u16)> = None;
    for lane in &layout.lanes {
        for (idx, &ty) in lane.track_ys.iter().enumerate() {
            let cy = ty + CELL_HEIGHT * 0.5;
            let dist = (world_y - cy).abs();
            if best.is_none_or(|(bd, _, _)| dist < bd) {
                best = Some((dist, lane.id.as_str(), idx as u16));
            }
        }
    }
    best.map(|(_, lid, t)| (lid.to_owned(), t))
}

/// Total number of vertical grid rows across all swimlanes in `layout`.
pub(crate) fn total_layout_rows(layout: &ComputedLayout) -> usize {
    layout.lanes.iter().map(|l| l.track_ys.len()).sum()
}

/// Hit-test a connector line within `tolerance_px` screen pixels.
pub(crate) fn hit_line(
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

/// Draggable orthogonal midpoint grip on a selected connector segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SegmentHandle {
    pub seg_idx: usize,
    pub midpoint: Point,
    pub horizontal: bool,
}

/// Return the draggable segment handles for a selected connector polyline.
///
/// Multi-segment connectors (`len >= 4`) expose interior segments (`1..len - 2`), matching
/// Visio. Single-segment (`len == 2`) and L-bend (`len == 3`) connectors expose their segments
/// when long enough so users can drag a dogleg out of straight/L paths too.
pub(crate) fn line_segment_handles(path: &[Point]) -> Vec<SegmentHandle> {
    if path.len() < 2 {
        return Vec::new();
    }
    let seg_count = path.len() - 1;
    let (range, min_len) = if path.len() >= 4 {
        (1..(seg_count - 1), 8.0)
    } else {
        (0..seg_count, 20.0)
    };
    let mut out = Vec::new();
    for seg_idx in range {
        let a = path[seg_idx];
        let b = path[seg_idx + 1];
        if a.distance(b) < min_len {
            continue;
        }
        let horizontal = (a.y - b.y).abs() <= (a.x - b.x).abs();
        out.push(SegmentHandle {
            seg_idx,
            midpoint: Point::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y)),
            horizontal,
        });
    }
    out
}

/// Hit-test the draggable segment handles of a selected connector polyline.
pub(crate) fn hit_line_segment_handle(
    path: &[Point],
    world_pt: Point,
    zoom: f64,
) -> Option<(usize, bool)> {
    let radius = 9.0 / zoom;
    for handle in line_segment_handles(path) {
        if handle.midpoint.distance(world_pt) <= radius {
            return Some((handle.seg_idx, handle.horizontal));
        }
    }
    None
}

/// Hit-test the endpoints of a selected line to allow reconnecting either end.
pub(crate) fn hit_line_endpoint(path: &[Point], world_pt: Point, zoom: f64) -> Option<bool> {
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
pub(crate) fn hit_lane_header(layout: &ComputedLayout, world_pt: Point) -> Option<(String, usize)> {
    for (idx, lane) in layout.frame.lanes.iter().enumerate() {
        if lane.header.contains(world_pt) {
            return Some((lane.id.clone(), idx));
        }
    }
    None
}

/// Compute the swimlane insertion boundary index (`0..=lanes.len()`) closest to `world_y`.
pub(crate) fn lane_insert_index_at(layout: &ComputedLayout, world_y: f64) -> usize {
    for (idx, lane) in layout.frame.lanes.iter().enumerate() {
        let mid_y = lane.rect.y + lane.rect.height / 2.0;
        if world_y < mid_y {
            return idx;
        }
    }
    layout.frame.lanes.len()
}

/// Compute the target reorder index (`0..lanes.len()`) when dragging an existing swimlane header.
pub(crate) fn lane_reorder_target_index(
    layout: &ComputedLayout,
    lane_id: &str,
    world_y: f64,
) -> usize {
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
pub(crate) fn is_side_occupied(
    flow: &Flow,
    layout: &ComputedLayout,
    step_id: &str,
    side: Side,
) -> bool {
    flow.lines
        .iter()
        .zip(layout.resolved_ends.iter())
        .any(|(line, &(from_side, to_side))| {
            (line.from.step == step_id && from_side == side)
                || (line.to.step == step_id && to_side == side)
        })
}

/// World rectangles `(title, code)` of the header text. Canvas painting and the inline editor
/// both use these, so the editor text sits exactly on the painted text.
pub(crate) fn header_text_rects(frame: &flow_core::Frame) -> (Rect, Rect) {
    let title = Rect::new(
        frame.title.x + frame.logo.width + 28.0,
        frame.title.y,
        (frame.title.width - frame.logo.width - frame.code.width - 56.0).max(10.0),
        frame.title.height,
    );
    let code = Rect::new(
        frame.code.x,
        frame.code.y,
        (frame.code.width - 16.0).max(10.0),
        frame.code.height,
    );
    (title, code)
}
