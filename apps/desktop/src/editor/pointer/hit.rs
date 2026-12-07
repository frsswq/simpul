//! Canvas hit classification and mouse cursor indicator for the strict grid editor.
//!
//! One classifier ([`FlowchartEditor::hit_canvas`]) decides what a press at a screen point
//! does, so the cursor shown on hover always matches the action a click starts.

use flow_core::{
    CELL_HEIGHT, ComputedLayout, DEFAULT_MAX_COLS_PER_PAGE, DocumentStyle, End, Side, StepKind,
    document_box_rect, document_stack_back_rect, page_break_columns,
};
use gpui::{CursorStyle, Pixels, Point as GpuiPoint};
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::state::{EditorMode, HorizontalGap, HoveredGap, HoveredPort, PageViewMode};
use crate::canvas_geom::{
    autoconnect_geometry, autoconnect_menu_items, has_adjacent_lane, hit_connection_port,
    hit_lane_header, hit_line, hit_line_endpoint, hit_line_label, hit_line_segment_handle,
    hit_step, hit_step_span_handle, is_side_occupied, total_layout_rows,
};
use crate::paint::minimap_bounds;

/// Slot for the cursor of the canvas target under the pointer while no drag is active.
pub(in crate::editor) static HOVER_CURSOR_SLOT: Slot<HoverCursor> = Slot::new();

/// Derived cursor for the last idle pointer position over the canvas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::editor) struct HoverCursor(pub CursorStyle);

/// Topmost interactive canvas target at a point, in mouse-down priority order.
#[derive(Debug, Clone)]
pub(in crate::editor) enum CanvasHit {
    Minimap,
    AutoConnectMenuItem {
        step_id: String,
        side: Side,
        kind: StepKind,
        same_lane: bool,
    },
    AutoConnectArrow {
        step_id: String,
        side: Side,
    },
    LineEndpoint {
        line_id: String,
        moving_from: bool,
        fixed_end: End,
    },
    LineSegmentHandle {
        line_id: String,
        seg_idx: usize,
        horizontal: bool,
    },
    ConnectionPoint {
        step_id: String,
        side: Side,
        anchor: Option<u16>,
    },
    StepSpanHandle {
        step_id: String,
        bottom: bool,
    },
    StepDocument(String),
    LineLabel(String),
    Step(String),
    Line(String),
    LaneHeader {
        lane_id: String,
        index: usize,
    },
    HeaderLogo,
    HeaderTitle,
    HeaderCode,
    PageBreak(u16),
    HorizontalGap(HorizontalGap),
    RowGap {
        lane_id: String,
        track: u16,
        is_lane_bottom: bool,
    },
    Empty,
}

impl CanvasHit {
    /// Cursor that tells the user what a press on this target does.
    pub(super) fn cursor(&self, connecting_keyboard: bool) -> CursorStyle {
        if connecting_keyboard {
            return match self {
                Self::Step(_) | Self::StepDocument(_) => CursorStyle::Crosshair,
                _ => CursorStyle::Arrow,
            };
        }
        match self {
            Self::Minimap | Self::Empty => CursorStyle::Arrow,
            Self::AutoConnectMenuItem { .. }
            | Self::AutoConnectArrow { .. }
            | Self::Line(_)
            | Self::StepDocument(_)
            | Self::HeaderLogo => CursorStyle::PointingHand,
            Self::HeaderTitle | Self::HeaderCode => CursorStyle::IBeam,
            Self::PageBreak(_) | Self::HorizontalGap(_) => CursorStyle::ResizeLeftRight,
            Self::RowGap { .. } | Self::StepSpanHandle { .. } => CursorStyle::ResizeUpDown,
            Self::LineSegmentHandle { horizontal, .. } => {
                if *horizontal {
                    CursorStyle::ResizeUpDown
                } else {
                    CursorStyle::ResizeLeftRight
                }
            }
            Self::LineEndpoint { .. } | Self::ConnectionPoint { .. } => CursorStyle::Crosshair,
            Self::Step(_) | Self::LaneHeader { .. } | Self::LineLabel(_) => CursorStyle::OpenHand,
        }
    }
}

/// Window-wide cursor for an active pointer interaction, kept even outside the canvas.
///
/// Returns `None` when no drag is active, so the hover cursor and child widgets decide.
pub(in crate::editor) fn mode_cursor(mode: &EditorMode) -> Option<CursorStyle> {
    match mode {
        EditorMode::Idle
        | EditorMode::InlineEditing { .. }
        | EditorMode::ConnectingFromStep { .. } => None,
        EditorMode::Panning { .. }
        | EditorMode::MovingSteps { .. }
        | EditorMode::ReorderingLane { .. }
        | EditorMode::DraggingLineLabel { .. }
        | EditorMode::DraggingMinimap => Some(CursorStyle::ClosedHand),
        EditorMode::ConnectingLine { .. } | EditorMode::ReconnectingLine { .. } => {
            Some(CursorStyle::Crosshair)
        }
        EditorMode::MarqueeSelect { .. } => Some(CursorStyle::Arrow),
        EditorMode::DraggingPageBreak { .. }
        | EditorMode::DraggingZoomSlider { .. }
        | EditorMode::ResizingOutlineSidebar { .. }
        | EditorMode::ResizingColumnGap { .. } => Some(CursorStyle::ResizeLeftRight),
        EditorMode::DraggingSheetTab {
            moved,
            insert_index,
            ..
        } => match (moved, insert_index) {
            (false, _) => None,
            (true, Some(_)) => Some(CursorStyle::ClosedHand),
            (true, None) => Some(CursorStyle::OperationNotAllowed),
        },
        EditorMode::DraggingOutlineRow {
            moved, target_step, ..
        } => match (moved, target_step) {
            (false, _) => None,
            (true, Some(_)) => Some(CursorStyle::ClosedHand),
            (true, None) => Some(CursorStyle::OperationNotAllowed),
        },
        EditorMode::ResizingRowGap { .. } | EditorMode::ResizingStepSpan { .. } => {
            Some(CursorStyle::ResizeUpDown)
        }
        EditorMode::DraggingLineSegment { horizontal, .. } => Some(if *horizontal {
            CursorStyle::ResizeUpDown
        } else {
            CursorStyle::ResizeLeftRight
        }),
        EditorMode::DraggingPaletteShape {
            cursor_world,
            dragged,
            ..
        }
        | EditorMode::DraggingPaletteLane {
            cursor_world,
            dragged,
            ..
        } => match (dragged, cursor_world) {
            (false, _) => None,
            (true, Some(_)) => Some(CursorStyle::DragCopy),
            (true, None) => Some(CursorStyle::OperationNotAllowed),
        },
        EditorMode::DraggingPaletteDocument {
            target_step,
            dragged,
            ..
        } => match (dragged, target_step) {
            (false, _) => None,
            (true, Some(_)) => Some(CursorStyle::DragCopy),
            (true, None) => Some(CursorStyle::OperationNotAllowed),
        },
    }
}

impl FlowchartEditor {
    /// Classify the topmost interactive canvas target under `screen`.
    pub(in crate::editor) fn hit_canvas(&self, screen: GpuiPoint<Pixels>) -> CanvasHit {
        if self.show_minimap() && minimap_bounds(self.canvas_bounds).contains(&screen) {
            return CanvasHit::Minimap;
        }

        let world_pt = self.screen_to_world(screen);
        let flow = self.flow();
        let cached = self.cached_full_layout();
        let layout = &*cached.layout;
        let zoom = self.camera.zoom;

        // In keyboard connect mode (`C`), only target steps matter.
        if matches!(self.mode, EditorMode::ConnectingFromStep { .. }) {
            if let Some(line_id) = hit_line_label(flow, layout, world_pt, zoom) {
                return CanvasHit::LineLabel(line_id);
            }
            if let Some(step) = hit_step(flow, layout, world_pt) {
                return CanvasHit::Step(step.id.clone());
            }
            return CanvasHit::Empty;
        }

        // 1. AutoConnect mini menu and available-side arrows of the hovered step.
        if let Some(hovered_id) = self.hover.step_id()
            && let Some(step_rect) = layout.step_rect(hovered_id)
        {
            for side in Side::ALL {
                if is_side_occupied(flow, layout, hovered_id, side) {
                    continue;
                }
                let has_same_lane = has_adjacent_lane(flow, hovered_id, side);
                let geom = autoconnect_geometry(step_rect, side, has_same_lane, zoom);
                if self.hover.arrow() == Some((hovered_id, side)) {
                    for item in autoconnect_menu_items(geom, zoom) {
                        if item.rect.contains(world_pt) {
                            return CanvasHit::AutoConnectMenuItem {
                                step_id: hovered_id.to_owned(),
                                side,
                                kind: item.kind,
                                same_lane: item.same_lane,
                            };
                        }
                    }
                }
                if geom.arrow_rect.contains(world_pt) {
                    return CanvasHit::AutoConnectArrow {
                        step_id: hovered_id.to_owned(),
                        side,
                    };
                }
            }
        }

        // 3. Endpoint & segment handles of the single selected line (reconnect or drag bends).
        if let Some(line_id) = self.single_selected_line_id()
            && let Some((line_idx, line)) =
                flow.lines.iter().enumerate().find(|(_, l)| l.id == line_id)
            && let Some(path) = layout.line_paths.get(line_idx)
        {
            if let Some(moving_from) = hit_line_endpoint(path, world_pt, zoom) {
                let fixed_end = if moving_from {
                    line.to.clone()
                } else {
                    line.from.clone()
                };
                return CanvasHit::LineEndpoint {
                    line_id,
                    moving_from,
                    fixed_end,
                };
            }
            if let Some((seg_idx, horizontal)) = hit_line_segment_handle(path, world_pt, zoom) {
                return CanvasHit::LineSegmentHandle {
                    line_id,
                    seg_idx,
                    horizontal,
                };
            }
        }

        // 3b. Top/bottom vertical row-span resize handles on a single selected non-terminal step.
        if total_layout_rows(layout) >= 2
            && self.selection.len() == 1
            && let Some(sel_id) = self.selection.iter().next()
            && let Some(step) = flow.steps.iter().find(|s| s.id == *sel_id)
            && step.kind.allows_span()
            && let Some(rect) = layout.step_rect(&step.id)
            && let Some(bottom) = hit_step_span_handle(rect, world_pt, zoom)
        {
            return CanvasHit::StepSpanHandle {
                step_id: step.id.clone(),
                bottom,
            };
        }

        // 4. Visible connection points (and multi-row edges) start a new connector.
        for step in flow.steps.iter().rev() {
            let show_ports =
                self.selection.contains(&step.id) || self.hover.step_id() == Some(step.id.as_str());
            if show_ports
                && let Some((side, anchor)) =
                    hit_connection_port(flow, layout, step, world_pt, zoom)
            {
                return CanvasHit::ConnectionPoint {
                    step_id: step.id.clone(),
                    side,
                    anchor,
                };
            }
        }

        // 4-6. Attached document callouts, shapes, connectors, and swimlane headers.
        for step in flow.steps.iter().rev() {
            if step.kind.allows_document()
                && step.document.is_some()
                && let Some(rect) = layout.step_rect(&step.id)
            {
                let in_front = document_box_rect(rect, step.document.as_deref()).contains(world_pt);
                let in_back = step.document_style == DocumentStyle::Multiple
                    && document_stack_back_rect(rect, step.document.as_deref()).contains(world_pt);
                if in_front || in_back {
                    return CanvasHit::StepDocument(step.id.clone());
                }
            }
        }
        if let Some(line_id) = hit_line_label(flow, layout, world_pt, zoom) {
            return CanvasHit::LineLabel(line_id);
        }
        if let Some(step) = hit_step(flow, layout, world_pt) {
            return CanvasHit::Step(step.id.clone());
        }
        if let Some(line_id) = hit_line(flow, layout, world_pt, zoom) {
            return CanvasHit::Line(line_id);
        }
        if let Some((lane_id, index)) = hit_lane_header(layout, world_pt) {
            return CanvasHit::LaneHeader { lane_id, index };
        }
        if layout.frame.logo.contains(world_pt) {
            return CanvasHit::HeaderLogo;
        }
        if layout.frame.code.contains(world_pt) {
            return CanvasHit::HeaderCode;
        }
        if layout.frame.title.contains(world_pt) {
            return CanvasHit::HeaderTitle;
        }
        if self.page_view_mode() == PageViewMode::All
            && let Some(first_lane) = layout.lanes.first()
            && let Some(last_lane) = layout.lanes.last()
        {
            let top_y = first_lane.rect.y;
            let bot_y = last_lane.rect.bottom();
            let line_tol = (8.0 / zoom).max(6.0);
            let pill_half_w = (30.0 / zoom).max(20.0);
            let pill_top = top_y - (24.0 / zoom).max(16.0);
            for split_col in page_break_columns(flow, DEFAULT_MAX_COLS_PER_PAGE) {
                let col_idx = usize::from(split_col);
                if col_idx > 0
                    && let (Some(prev), Some(next)) =
                        (layout.columns.get(col_idx - 1), layout.columns.get(col_idx))
                {
                    let seam_x = f64::midpoint(prev.right(), next.x);
                    let on_line = (world_pt.x - seam_x).abs() <= line_tol
                        && world_pt.y >= pill_top
                        && world_pt.y <= bot_y;
                    let on_pill = (world_pt.x - seam_x).abs() <= pill_half_w
                        && world_pt.y >= pill_top
                        && world_pt.y <= top_y;
                    if on_line || on_pill {
                        return CanvasHit::PageBreak(split_col);
                    }
                }
            }

            // Direct drag-to-resize gap handles in empty swimlane body corridors & outer margins.
            let body_left = first_lane.header.right();
            let body_right = first_lane.rect.right();
            let border_tol = (6.0 / zoom).clamp(4.0, 10.0);
            if world_pt.x >= body_left && world_pt.x <= body_right + border_tol {
                // Right frame border handle (drag anywhere along the right edge of the lanes).
                if world_pt.y >= top_y
                    && world_pt.y <= bot_y
                    && (world_pt.x - body_right).abs() <= border_tol
                {
                    return CanvasHit::HorizontalGap(HorizontalGap::RightMargin);
                }
                if world_pt.x <= body_right {
                    for lane in &layout.lanes {
                        if (world_pt.y - lane.rect.bottom()).abs() <= border_tol {
                            let last_track = lane.track_ys.len().saturating_sub(1) as u16;
                            return CanvasHit::RowGap {
                                lane_id: lane.id.clone(),
                                track: last_track,
                                is_lane_bottom: true,
                            };
                        }
                        if world_pt.y >= lane.rect.y && world_pt.y <= lane.rect.bottom() {
                            for t in 0..lane.track_ys.len().saturating_sub(1) {
                                let gap_top = lane.track_ys[t] + CELL_HEIGHT + 6.0;
                                let gap_bot = lane.track_ys[t + 1] - 6.0;
                                if gap_bot > gap_top
                                    && world_pt.y >= gap_top
                                    && world_pt.y <= gap_bot
                                {
                                    return CanvasHit::RowGap {
                                        lane_id: lane.id.clone(),
                                        track: t as u16,
                                        is_lane_bottom: false,
                                    };
                                }
                            }
                        }
                    }
                }
                if world_pt.y >= top_y && world_pt.y <= bot_y {
                    // Leftmost margin corridor (between swimlane header and column 0; works with 1+ cols).
                    if let Some(first_col) = layout.columns.first() {
                        let left_w = first_col.x - body_left;
                        let inset_r = (left_w - 8.0).clamp(2.0, 6.0);
                        let gap_right = first_col.x - inset_r;
                        if gap_right > body_left
                            && world_pt.x >= body_left
                            && world_pt.x <= gap_right
                        {
                            return CanvasHit::HorizontalGap(HorizontalGap::LeftMargin);
                        }
                    }
                    // Interior column gap corridors (between column c and column c + 1).
                    for c in 0..layout.columns.len().saturating_sub(1) {
                        let gap_left = layout.columns[c].right() + 6.0;
                        let gap_right = layout.columns[c + 1].x - 6.0;
                        if gap_right > gap_left && world_pt.x >= gap_left && world_pt.x <= gap_right
                        {
                            return CanvasHit::HorizontalGap(HorizontalGap::Column(c as u16));
                        }
                    }
                    // Rightmost margin corridor (between content right edge and right frame border).
                    let margin_r = flow.spacing.margin_right();
                    let band_left = body_right - margin_r;
                    let inset_l = (margin_r - 8.0).clamp(0.0, 6.0);
                    let gap_left = band_left + inset_l;
                    if world_pt.x >= gap_left && world_pt.x <= body_right + border_tol {
                        return CanvasHit::HorizontalGap(HorizontalGap::RightMargin);
                    }
                }
            }
        }
        CanvasHit::Empty
    }

    /// Recompute the hover cursor (and hovered spacing corridor) for `screen` and redraw on change.
    pub(super) fn refresh_hover_cursor(
        &mut self,
        screen: GpuiPoint<Pixels>,
        cx: &mut gpui::Context<Self>,
    ) {
        let connecting_kb = matches!(self.mode, EditorMode::ConnectingFromStep { .. });
        let pointer_world = self.screen_to_world(screen);
        let hit = self.hit_canvas(screen);
        let next = HoverCursor(hit.cursor(connecting_kb));
        let next_logo_hover = matches!(hit, CanvasHit::HeaderLogo);
        let next_port = match &hit {
            CanvasHit::ConnectionPoint {
                step_id,
                side,
                anchor,
            } => Some(HoveredPort {
                step_id: step_id.clone(),
                side: *side,
                anchor: *anchor,
            }),
            _ => None,
        };
        let next_gap = match hit {
            CanvasHit::HorizontalGap(target) => Some(HoveredGap::Horizontal(target)),
            CanvasHit::RowGap {
                lane_id,
                track,
                is_lane_bottom,
            } => Some(HoveredGap::Row {
                lane_id,
                track,
                is_lane_bottom,
            }),
            _ => None,
        };
        let cursor_changed = self.slots.update(&HOVER_CURSOR_SLOT, |current| {
            let changed = *current != next;
            *current = next;
            changed
        });
        let chrome_changed = self.update_chrome(|chrome| {
            let changed = chrome.hovered_gap != next_gap
                || chrome.hovered_logo != next_logo_hover
                || chrome.hovered_port != next_port;
            chrome.hovered_gap = next_gap;
            chrome.hovered_logo = next_logo_hover;
            chrome.hovered_port = next_port;
            chrome.pointer_world = Some(pointer_world);
            changed
        });
        if cursor_changed || chrome_changed {
            cx.notify();
        }
    }

    /// Cursor for the canvas viewport element while no drag is active.
    pub(in crate::editor) fn hover_cursor(&self) -> CursorStyle {
        if self.space_pan_held {
            return CursorStyle::OpenHand;
        }
        self.slots
            .get(&HOVER_CURSOR_SLOT)
            .map_or(CursorStyle::Arrow, |cursor| cursor.0)
    }
}

/// Find the nearest valid column boundary `1..layout.columns.len()` to `world_x` for page cuts.
pub(in crate::editor) fn nearest_page_break_column(
    layout: &ComputedLayout,
    world_x: f64,
) -> Option<u16> {
    if layout.columns.len() < 2 {
        return None;
    }
    let mut best: Option<(u16, f64)> = None;
    for col_idx in 1..layout.columns.len() {
        let seam_x = f64::midpoint(
            layout.columns[col_idx - 1].right(),
            layout.columns[col_idx].x,
        );
        let dist = (world_x - seam_x).abs();
        if best.is_none_or(|(_, best_dist)| dist < best_dist)
            && let Ok(col_u16) = u16::try_from(col_idx)
        {
            best = Some((col_u16, dist));
        }
    }
    best.map(|(col, _)| col)
}
