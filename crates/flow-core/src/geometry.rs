//! Deterministic grid layout projection: frames, columns, tracks, step rects, documents,
//! and obstacle-avoiding orthogonal connector paths.

use std::collections::HashMap;

use crate::anchors::{end_point_step_at, resolve_end_anchor_frac};
use crate::edits::resolve_all_line_sides_with_geometry;
use crate::header_layout::{
    compute_header_metrics, estimate_header_text_width, wrap_text_to_width,
};
use crate::metrics::{HopsMetrics, LayoutMetrics, RouteMetrics};
use crate::model::{DocumentStyle, Flow, GridSlot, Point, Rect, Side, Step, Waypoint};
use crate::route::{
    AstarScratch, BODY_MIN_X, BODY_MIN_Y, OccupiedSegment, path_through,
    route_orthogonal_avoiding_with_scratch, segment_hits_any_obstacle,
};
use crate::style::{DOCUMENT_FONT_SIZE, TEXT_SPACING};
use crate::template::SOP_TEMPLATE;

/// Canonical grid cell width matching Process/Decision/Subprocess shapes.
pub const CELL_WIDTH: f64 = 120.0;
/// Canonical grid cell height matching Process/Decision/Subprocess shapes.
pub const CELL_HEIGHT: f64 = 80.0;
/// Attached document callout box baseline width and height.
pub(crate) const DOC_WIDTH: f64 = 88.0;
pub(crate) const DOC_HEIGHT: f64 = 50.0;
/// Maximum auto-sized dimensions for multi-line / bulleted document callouts.
const MAX_DOC_WIDTH: f64 = 152.0;
const MAX_DOC_HEIGHT: f64 = 120.0;
/// Offset of the back sheet for stacked multi-document callouts.
pub(crate) const DOC_STACK_DX: f64 = 4.0;
pub(crate) const DOC_STACK_DY: f64 = -4.0;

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

/// Geometry of one global column in the grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnBand {
    pub col: u16,
    pub x: f64,
    pub width: f64,
    pub gap_after: f64,
}

impl ColumnBand {
    pub fn right(self) -> f64 {
        self.x + self.width
    }

    pub fn center_x(self) -> f64 {
        self.x + self.width / 2.0
    }
}

/// Computed vertical layout of one swimlane, including its internal tracks.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneLayout {
    pub id: String,
    pub name: String,
    pub rect: Rect,
    pub header: Rect,
    /// Top Y coordinate of each 80 px track band inside this lane.
    pub track_ys: Vec<f64>,
}

/// Full deterministic pixel projection of a grid `Flow`.
///
/// The desktop canvas, `.drawio` exporter, `.vsdx` exporter, and SVG/PDF/PNG renderer all
/// consume this layout so every surface stays pixel-identical.
#[derive(Debug, Clone, PartialEq)]
pub struct ComputedLayout {
    pub frame: Frame,
    pub columns: Vec<ColumnBand>,
    pub lanes: Vec<LaneLayout>,
    pub step_rects: HashMap<String, Rect>,
    pub resolved_ends: Vec<(Side, Side)>,
    pub resolved_anchors: Vec<(f64, f64)>,
    pub line_paths: Vec<Vec<Point>>,
}

impl ComputedLayout {
    /// Look up the computed bounding box of `step_id`.
    pub fn step_rect(&self, step_id: &str) -> Option<Rect> {
        self.step_rects.get(step_id).copied()
    }

    /// Number of occupied columns (0 if the flow has no steps, saturated at `u16::MAX`).
    pub fn col_count(&self) -> u16 {
        u16::try_from(self.columns.len()).unwrap_or(u16::MAX)
    }

    /// X coordinate of column `col`, including virtual trailing columns beyond `self.columns`.
    pub fn col_x(&self, flow: &Flow, col: u16) -> f64 {
        if let Some(band) = self.columns.get(usize::from(col)) {
            return band.x;
        }
        let spec = SOP_TEMPLATE.frame;
        let col_gap = flow.spacing.col_gap(false);
        let pad_left = flow.spacing.pad_left();
        if let Some(last) = self.columns.last() {
            let extra = u32::from(col).saturating_sub(u32::from(last.col));
            if extra == 0 {
                last.x
            } else {
                last.x + last.width + last.gap_after + f64::from(extra - 1) * (CELL_WIDTH + col_gap)
            }
        } else {
            spec.lane_header_width + pad_left + f64::from(col) * (CELL_WIDTH + col_gap)
        }
    }

    /// Bounding rectangle of the 120 x 80 cell at `(lane_id, track, col)`.
    ///
    /// Supports virtual trailing columns (`col >= columns.len()`) for interactive grid editing.
    pub fn cell_rect(&self, flow: &Flow, lane_id: &str, track: u16, col: u16) -> Option<Rect> {
        let lane = self.lanes.iter().find(|l| l.id == lane_id)?;
        let y = lane.track_ys.get(usize::from(track)).copied()?;
        let x = self.col_x(flow, col);
        Some(Rect::new(x, y, CELL_WIDTH, CELL_HEIGHT))
    }

    /// Compute the grid slot under `world_pt`, or `None` if outside the swimlane body.
    pub fn slot_at_point(
        &self,
        flow: &Flow,
        world_pt: Point,
        max_visible_cols: u16,
    ) -> Option<GridSlot> {
        let spec = SOP_TEMPLATE.frame;
        let first_lane = self.lanes.first()?;
        let last_lane = self.lanes.last()?;
        if world_pt.x < spec.lane_header_width
            || world_pt.y < first_lane.rect.y
            || world_pt.y > last_lane.rect.bottom()
        {
            return None;
        }

        let lane = self
            .lanes
            .iter()
            .find(|l| world_pt.y >= l.rect.y && world_pt.y <= l.rect.bottom())
            .or_else(|| self.lanes.last())?;

        // Choose nearest existing track inside this lane.
        let mut best_track = 0u16;
        let mut best_dy = f64::INFINITY;
        for (idx, &ty) in lane.track_ys.iter().enumerate() {
            let cy = ty + CELL_HEIGHT / 2.0;
            let dy = (world_pt.y - cy).abs();
            if dy < best_dy {
                best_dy = dy;
                best_track = idx as u16;
            }
        }

        // Choose nearest column up to `max_visible_cols`.
        let visible = max_visible_cols.max(self.col_count()).max(1);
        let mut best_col = 0u16;
        let mut best_dx = f64::INFINITY;
        for c in 0..visible {
            let cx = self.col_x(flow, c) + CELL_WIDTH / 2.0;
            let dx = (world_pt.x - cx).abs();
            if dx < best_dx {
                best_dx = dx;
                best_col = c;
            }
        }

        Some(GridSlot {
            lane: lane.id.clone(),
            track: best_track,
            col: best_col,
        })
    }
}

pub fn step_by_id(flow: &Flow) -> HashMap<&str, &Step> {
    flow.steps
        .iter()
        .map(|step| (step.id.as_str(), step))
        .collect()
}

/// Page coordinates of the midpoint connection port on `side` of `rect`.
pub fn end_point_rect(rect: Rect, side: Side) -> Point {
    match side {
        Side::Left => Point::new(rect.x, rect.y + rect.height / 2.0),
        Side::Right => Point::new(rect.right(), rect.y + rect.height / 2.0),
        Side::Top => Point::new(rect.x + rect.width / 2.0, rect.y),
        Side::Bottom => Point::new(rect.x + rect.width / 2.0, rect.bottom()),
    }
}

/// Compute `(width, height)` for a document callout box, keeping the `88 x 50` baseline
/// for short single-line labels and growing smoothly for multi-line / bulleted document lists.
pub(crate) fn document_box_size(text: Option<&str>) -> (f64, f64) {
    let Some(raw) = text.map(str::trim).filter(|s| !s.is_empty()) else {
        return (DOC_WIDTH, DOC_HEIGHT);
    };
    let pad_x = TEXT_SPACING * 2.0;
    let base_inner_w = (DOC_WIDTH - pad_x).max(16.0);
    let base_lines = wrap_text_to_width(raw, base_inner_w, DOCUMENT_FONT_SIZE, false);
    if !raw.contains('\n') && base_lines.len() <= 2 {
        return (DOC_WIDTH, DOC_HEIGHT);
    }

    let max_explicit_w = raw
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| estimate_header_text_width(l, DOCUMENT_FONT_SIZE, false))
        .fold(0.0_f64, f64::max);
    let width = (max_explicit_w + pad_x + 4.0)
        .clamp(DOC_WIDTH, MAX_DOC_WIDTH)
        .ceil();
    let wrapped = wrap_text_to_width(raw, (width - pad_x).max(16.0), DOCUMENT_FONT_SIZE, false);
    let line_count = wrapped.len().max(1);
    // Reserve ~16% for the wavy document bottom edge plus top/bottom text margins.
    let text_h = line_count as f64 * (DOCUMENT_FONT_SIZE * 1.32) + 8.0;
    let height = (text_h / 0.84).clamp(DOC_HEIGHT, MAX_DOC_HEIGHT).ceil();
    (width, height)
}

/// Document box (baseline 88 x 50 px, auto-sized for multi-line / bulleted text) overlapping
/// the bottom-right corner of a step rectangle.
pub fn document_box_rect(step_rect: Rect, text: Option<&str>) -> Rect {
    let (w, h) = document_box_size(text);
    Rect::new(
        step_rect.x + step_rect.width - w / 3.0,
        step_rect.y + step_rect.height - h / 3.0,
        w,
        h,
    )
}

/// Back sheet box for a stacked multi-document callout (`DocumentStyle::Multiple`).
pub fn document_stack_back_rect(step_rect: Rect, text: Option<&str>) -> Rect {
    let front = document_box_rect(step_rect, text);
    Rect::new(
        front.x + DOC_STACK_DX,
        front.y + DOC_STACK_DY,
        front.width,
        front.height,
    )
}

/// True when a step displays its top-left number badge (toggleable on Process, Decision, Subprocess).
pub fn shows_number(step: &Step) -> bool {
    step.kind.allows_document() && !step.number.trim().is_empty()
}

/// Visual bottom coordinate of a step rectangle, including any attached document callout.
pub fn step_visual_bottom_rect(step: &Step, step_rect: Rect) -> f64 {
    let base = step_rect.bottom();
    if step.kind.allows_document() && step.document.is_some() {
        base.max(document_box_rect(step_rect, step.document.as_deref()).bottom())
    } else {
        base
    }
}

/// Visual right coordinate of a step rectangle, including any attached document callout.
pub fn step_visual_right_rect(step: &Step, step_rect: Rect) -> f64 {
    let base = step_rect.right();
    if step.kind.allows_document() && step.document.is_some() {
        let mut right = base.max(document_box_rect(step_rect, step.document.as_deref()).right());
        if step.document_style == DocumentStyle::Multiple {
            right =
                right.max(document_stack_back_rect(step_rect, step.document.as_deref()).right());
        }
        right
    } else {
        base
    }
}

/// Top-left number box (16 x 14 px) of a numbered step rectangle.
pub const fn number_box_rect(step_rect: Rect) -> Rect {
    Rect::new(step_rect.x, step_rect.y, 16.0, 14.0)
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

/// Return the side of `rect` closest to `point`.
pub fn nearest_side_rect(rect: Rect, point: Point) -> Side {
    let distances = [
        (Side::Left, (point.x - rect.x).abs()),
        (Side::Right, (rect.right() - point.x).abs()),
        (Side::Top, (point.y - rect.y).abs()),
        (Side::Bottom, (rect.bottom() - point.y).abs()),
    ];
    let mut best = distances[0];
    for candidate in &distances[1..] {
        if candidate.1 < best.1 {
            best = *candidate;
        }
    }
    best.0
}

/// Intermediate step and obstacle geometry computed from the grid before connector routing.
pub(crate) struct GridGeometry {
    pub(crate) columns: Vec<ColumnBand>,
    pub(crate) lanes: Vec<LaneLayout>,
    pub(crate) step_rects: HashMap<String, Rect>,
    pub(crate) obstacles: Vec<Rect>,
    pub(crate) header_height: f64,
    pub(crate) logo_width: f64,
    pub(crate) code_width: f64,
    pub(crate) total_height: f64,
}

/// Compute column bands, lane heights, step bounding boxes, and obstacle rectangles (steps +
/// document callouts) without routing connectors.
pub(crate) fn compute_grid_geometry(flow: &Flow) -> GridGeometry {
    let spec = SOP_TEMPLATE.frame;

    // 1. Determine occupied columns, whether each column holds a document callout, and any extra
    // width overhang required by auto-sized multi-line document callouts beyond the 88 px baseline.
    let col_count = flow
        .steps
        .iter()
        .map(|s| usize::from(s.col) + 1)
        .max()
        .unwrap_or(0);
    let mut col_has_doc = vec![false; col_count];
    let mut col_extra_doc_right = vec![0.0_f64; col_count];
    let mut col_max_doc_right = vec![0.0_f64; col_count];
    let base_doc_overhang_x = DOC_WIDTH * 2.0 / 3.0;
    for step in &flow.steps {
        if step.kind.allows_document()
            && step.document.is_some()
            && let Some(flag) = col_has_doc.get_mut(usize::from(step.col))
        {
            *flag = true;
            let (doc_w, _) = document_box_size(step.document.as_deref());
            let stack_dx = if step.document_style == DocumentStyle::Multiple {
                DOC_STACK_DX
            } else {
                0.0
            };
            let overhang = doc_w * 2.0 / 3.0 + stack_dx;
            let c = usize::from(step.col);
            col_max_doc_right[c] = col_max_doc_right[c].max(overhang);
            col_extra_doc_right[c] =
                col_extra_doc_right[c].max((doc_w * 2.0 / 3.0 - base_doc_overhang_x).max(0.0));
        }
    }

    let spacing = &flow.spacing;
    let mut columns = Vec::with_capacity(col_count);
    let mut cur_x = spec.lane_header_width + spacing.pad_left();
    for (idx, &has_doc) in col_has_doc.iter().enumerate() {
        let gap_after = spacing.col_gap_for(idx as u16, has_doc) + col_extra_doc_right[idx];
        columns.push(ColumnBand {
            col: idx as u16,
            x: cur_x,
            width: CELL_WIDTH,
            gap_after,
        });
        cur_x += CELL_WIDTH + gap_after;
    }

    // Estimate header width from columns so wrapped long titles/codes size header height before lanes.
    let mut est_right = spec.lane_header_width + 440.0;
    if let Some(last_col) = columns.last() {
        let last_has_doc = col_has_doc.last().copied().unwrap_or(false);
        let extra = if last_has_doc {
            col_max_doc_right
                .last()
                .copied()
                .unwrap_or(DOC_WIDTH * 2.0 / 3.0 + DOC_STACK_DX)
                .max(DOC_WIDTH * 2.0 / 3.0 + DOC_STACK_DX)
        } else {
            0.0
        };
        est_right = est_right.max(last_col.x + last_col.width + extra);
    }
    let header_metrics = compute_header_metrics(flow, est_right + spacing.margin_right(), None);

    // 2. Determine track counts, document presence, and extra vertical overhang per (lane, track).
    let mut lane_track_counts: HashMap<&str, usize> =
        flow.lanes.iter().map(|l| (l.id.as_str(), 1usize)).collect();
    for step in &flow.steps {
        let top_max = if step.end_lane.is_none() {
            step.effective_end_track()
        } else {
            step.track
        };
        let count = lane_track_counts.entry(step.lane.as_str()).or_insert(1);
        *count = (*count).max(usize::from(top_max) + 1);
        if let Some(ref end_lane) = step.end_lane {
            let end_count = lane_track_counts.entry(end_lane.as_str()).or_insert(1);
            *end_count = (*end_count).max(usize::from(step.effective_end_track()) + 1);
        }
    }
    let mut track_has_doc: HashMap<(&str, usize), bool> = HashMap::new();
    let mut track_extra_doc_bottom: HashMap<(&str, usize), f64> = HashMap::new();
    let base_doc_overhang_y = DOC_HEIGHT * 2.0 / 3.0;
    for step in &flow.steps {
        if step.kind.allows_document() && step.document.is_some() {
            let (_, doc_h) = document_box_size(step.document.as_deref());
            let extra_y = (doc_h * 2.0 / 3.0 - base_doc_overhang_y).max(0.0);
            let key = (
                step.effective_end_lane(),
                usize::from(step.effective_end_track()),
            );
            track_has_doc.insert(key, true);
            let entry = track_extra_doc_bottom.entry(key).or_insert(0.0);
            *entry = (*entry).max(extra_y);
        }
    }

    let mut cur_y = header_metrics.title_height + spec.gap;
    let mut lanes_layout = Vec::with_capacity(flow.lanes.len());
    let mut lane_index_map: HashMap<&str, usize> = HashMap::with_capacity(flow.lanes.len());
    for (idx, lane) in flow.lanes.iter().enumerate() {
        lane_index_map.insert(lane.id.as_str(), idx);
        let t_count = lane_track_counts
            .get(lane.id.as_str())
            .copied()
            .unwrap_or(1)
            .max(1);
        let mut track_ys = Vec::with_capacity(t_count);
        let mut y_inner = cur_y + spacing.lane_pad_top();
        for t in 0..t_count {
            track_ys.push(y_inner);
            let has_doc = track_has_doc
                .get(&(lane.id.as_str(), t))
                .copied()
                .unwrap_or(false);
            let extra_bottom = track_extra_doc_bottom
                .get(&(lane.id.as_str(), t))
                .copied()
                .unwrap_or(0.0);
            if t + 1 < t_count {
                let gap = spacing.track_gap_for(&lane.id, t as u16, has_doc) + extra_bottom;
                y_inner += CELL_HEIGHT + gap;
            } else {
                let pad_bottom =
                    spacing.lane_pad_bottom_for(&lane.id, t as u16, has_doc) + extra_bottom;
                y_inner += CELL_HEIGHT + pad_bottom;
            }
        }
        let lane_has_override = spacing.row_gaps.contains_key(&lane.id);
        let min_lane_h = if spacing.is_default() && !lane_has_override {
            spec.lane_height
        } else {
            CELL_HEIGHT + 16.0
        };
        let lane_height = (y_inner - cur_y).max(min_lane_h);
        lanes_layout.push(LaneLayout {
            id: lane.id.clone(),
            name: lane.name.clone(),
            rect: Rect::new(0.0, cur_y, 0.0, lane_height),
            header: Rect::new(0.0, cur_y, spec.lane_header_width, lane_height),
            track_ys,
        });
        cur_y += lane_height;
    }

    // 3. Place each step centered inside its `(lane, track, col)` cell, or stretched vertically
    // across its contiguous `[lane ..= end_lane]` span for multi-lane steps.
    let mut step_rects = HashMap::with_capacity(flow.steps.len());
    for step in &flow.steps {
        let Some(&l_idx) = lane_index_map.get(step.lane.as_str()) else {
            continue;
        };
        let Some(col_band) = columns.get(usize::from(step.col)) else {
            continue;
        };
        let Some(&track_y) = lanes_layout[l_idx].track_ys.get(usize::from(step.track)) else {
            continue;
        };
        let rect = if step.is_multi_row()
            && let Some(&end_idx) = lane_index_map.get(step.effective_end_lane())
            && let Some(&end_track_y) = lanes_layout[end_idx]
                .track_ys
                .get(usize::from(step.effective_end_track()))
        {
            let bottom = end_track_y + CELL_HEIGHT;
            Rect::new(
                col_band.x,
                track_y,
                CELL_WIDTH,
                (bottom - track_y).max(CELL_HEIGHT),
            )
        } else {
            let (w, h) = step.kind.default_size();
            let x = col_band.x + (CELL_WIDTH - w) / 2.0;
            let y = track_y + (CELL_HEIGHT - h) / 2.0;
            Rect::new(x, y, w, h)
        };
        step_rects.insert(step.id.clone(), rect);
    }

    // Include attached document callouts as obstacles so connectors route cleanly around them.
    let mut obstacles: Vec<Rect> = Vec::with_capacity(flow.steps.len() * 2);
    for step in &flow.steps {
        let Some(&rect) = step_rects.get(&step.id) else {
            continue;
        };
        obstacles.push(rect);
        if step.kind.allows_document() && step.document.is_some() {
            obstacles.push(document_box_rect(rect, step.document.as_deref()));
            if step.document_style == DocumentStyle::Multiple {
                obstacles.push(document_stack_back_rect(rect, step.document.as_deref()));
            }
        }
    }

    GridGeometry {
        columns,
        lanes: lanes_layout,
        step_rects,
        obstacles,
        header_height: header_metrics.title_height,
        logo_width: header_metrics.logo_width,
        code_width: header_metrics.code_width,
        total_height: cur_y,
    }
}

/// Deterministic connector processing order returning indices into `flow.lines`.
///
/// When `manual_first` is true, connectors with user-placed `via` bends sort before automatic
/// connectors so their segments claim `occupied` tracks first. Within each group, short forward
/// same-lane connectors sort ahead of longer cross-lane or backward rework loops, breaking ties
/// deterministically by original `flow.lines` index.
pub(crate) fn connector_priority_order(flow: &Flow, manual_first: bool) -> Vec<usize> {
    let lane_index: HashMap<&str, usize> = flow
        .lanes
        .iter()
        .enumerate()
        .map(|(idx, lane)| (lane.id.as_str(), idx))
        .collect();
    let steps = step_by_id(flow);

    let mut order: Vec<usize> = (0..flow.lines.len()).collect();
    order.sort_by_key(|&idx| {
        let line = &flow.lines[idx];
        let manual_rank = if manual_first {
            u8::from(line.via.is_empty())
        } else {
            0
        };
        match (
            steps.get(line.from.step.as_str()),
            steps.get(line.to.step.as_str()),
        ) {
            (Some(&from), Some(&to)) => {
                let from_lane = lane_index.get(from.lane.as_str()).copied().unwrap_or(0);
                let to_lane = lane_index.get(to.lane.as_str()).copied().unwrap_or(0);
                let backward_rank = u8::from(to.col < from.col);
                let lane_span = from_lane.abs_diff(to_lane);
                let col_span = usize::from(from.col.abs_diff(to.col));
                let track_span = usize::from(from.track.abs_diff(to.track));
                (
                    manual_rank,
                    backward_rank,
                    lane_span,
                    col_span,
                    track_span,
                    idx,
                )
            }
            _ => (manual_rank, 2, usize::MAX, usize::MAX, usize::MAX, idx),
        }
    });
    order
}

/// True when any segment of orthogonal `path` intersects an obstacle interior (allowing endpoint
/// segments to touch their own shape edge).
pub(crate) fn path_hits_any_obstacle(path: &[Point], obstacles: &[Rect]) -> bool {
    if path.len() < 2 {
        return false;
    }
    let last_seg = path.len() - 2;
    for (seg_idx, pair) in path.windows(2).enumerate() {
        let trim_start = seg_idx == 0;
        let trim_end = seg_idx == last_seg;
        if segment_hits_any_obstacle(pair[0], pair[1], obstacles, trim_start, trim_end) {
            return true;
        }
    }
    false
}

/// True when any interior segment of `path` strays into the swimlane header or title header band.
pub(crate) fn path_violates_body_bounds(path: &[Point]) -> bool {
    if path.len() < 4 {
        return false;
    }
    let last_seg = path.len() - 2;
    for (seg_idx, pair) in path.windows(2).enumerate() {
        if seg_idx > 0
            && seg_idx < last_seg
            && (pair[0].x.min(pair[1].x) < BODY_MIN_X || pair[0].y.min(pair[1].y) < BODY_MIN_Y)
        {
            return true;
        }
    }
    false
}

/// Compute the complete deterministic layout and routed connectors for `flow`.
pub fn layout_flow(flow: &Flow) -> ComputedLayout {
    layout_flow_with_metrics(flow).0
}

/// Compute the complete deterministic layout and routed connectors for `flow`, returning
/// deterministic routing work counters alongside the layout.
///
/// `metrics.hops` is left default until the caller computes crossing hops via
/// [`crate::line_hops_with_metrics`].
pub fn layout_flow_with_metrics(flow: &Flow) -> (ComputedLayout, LayoutMetrics) {
    let spec = SOP_TEMPLATE.frame;
    let spacing = &flow.spacing;
    let GridGeometry {
        columns,
        lanes: mut lanes_layout,
        step_rects,
        obstacles,
        header_height,
        logo_width,
        code_width,
        total_height: cur_y,
    } = compute_grid_geometry(flow);

    // 4. Resolve obstacle-aware connector ports and route all connectors in priority order:
    // manual `via` bends claim `occupied` tracks first, then short forward edges before long
    // cross-lane or backward rework loops, while preserving exact `line_paths[i]` correspondence.
    let steps_by_id = step_by_id(flow);
    let resolved_ends = resolve_all_line_sides_with_geometry(flow, &step_rects, &obstacles);
    let routing_order = connector_priority_order(flow, true);
    let mut occupied: Vec<OccupiedSegment> = Vec::new();
    let mut line_paths: Vec<Vec<Point>> = vec![Vec::new(); flow.lines.len()];
    let mut resolved_anchors: Vec<(f64, f64)> = vec![(0.5, 0.5); flow.lines.len()];
    let mut route_metrics = RouteMetrics::default();
    let mut astar_scratch = AstarScratch::default();

    for idx in routing_order {
        let line = &flow.lines[idx];
        let (from_side, to_side) = resolved_ends
            .get(idx)
            .copied()
            .unwrap_or((Side::Right, Side::Left));
        let path = if let (Some(&from_rect), Some(&to_rect), Some(&from_step), Some(&to_step)) = (
            step_rects.get(&line.from.step),
            step_rects.get(&line.to.step),
            steps_by_id.get(line.from.step.as_str()),
            steps_by_id.get(line.to.step.as_str()),
        ) {
            route_metrics.lines_routed += 1;
            let from_frac = resolve_end_anchor_frac(
                from_step,
                from_rect,
                from_side,
                line.from.anchor,
                Some(to_step),
                Some(to_rect),
            );
            let to_frac = resolve_end_anchor_frac(
                to_step,
                to_rect,
                to_side,
                line.to.anchor,
                Some(from_step),
                Some(from_rect),
            );
            resolved_anchors[idx] = (from_frac, to_frac);
            let a = end_point_step_at(from_step.kind, from_rect, from_side, from_frac);
            let b = end_point_step_at(to_step.kind, to_rect, to_side, to_frac);
            if line.via.is_empty() {
                route_orthogonal_avoiding_with_scratch(
                    a,
                    from_side,
                    b,
                    to_side,
                    &obstacles,
                    &occupied,
                    Some(&mut route_metrics),
                    &mut astar_scratch,
                )
            } else {
                route_metrics.manual_via_lines += 1;
                let via_pts: Vec<Point> =
                    line.via.iter().copied().map(Waypoint::to_point).collect();
                path_through(a, from_side, &via_pts, b, to_side)
            }
        } else {
            Vec::new()
        };

        for pair in path.windows(2) {
            if let Some(seg) = OccupiedSegment::from_points(pair[0], pair[1]) {
                occupied.push(seg);
            }
        }
        line_paths[idx] = path;
    }

    // 5. Compute tight frame width covering all steps, document callouts, and routed paths.
    let mut right = spec.lane_header_width + 440.0;
    for step in &flow.steps {
        if let Some(&rect) = step_rects.get(&step.id) {
            right = right.max(step_visual_right_rect(step, rect));
        }
    }
    for path in &line_paths {
        for point in path {
            right = right.max(point.x);
        }
    }
    let width = right + spacing.margin_right();

    let mut frame_lanes = Vec::with_capacity(lanes_layout.len());
    for lane in &mut lanes_layout {
        lane.rect.width = width;
        frame_lanes.push(LaneBox {
            id: lane.id.clone(),
            name: lane.name.clone(),
            rect: lane.rect,
            header: lane.header,
        });
    }

    let frame = Frame {
        width,
        height: cur_y,
        title: Rect::new(0.0, 0.0, width, header_height),
        logo: Rect::new(0.0, 0.0, logo_width, header_height),
        code: Rect::new(width - code_width, 0.0, code_width, header_height),
        lanes: frame_lanes,
    };

    let layout = ComputedLayout {
        frame,
        columns,
        lanes: lanes_layout,
        step_rects,
        resolved_ends,
        resolved_anchors,
        line_paths,
    };
    let metrics = LayoutMetrics {
        lanes: flow.lanes.len(),
        steps: flow.steps.len(),
        lines: flow.lines.len(),
        route: route_metrics,
        hops: HopsMetrics::default(),
    };
    (layout, metrics)
}

/// Convenience wrapper returning only the computed frame for `flow`.
pub fn frame_of(flow: &Flow) -> Frame {
    layout_flow(flow).frame
}
