//! Canvas hit classification and mouse cursor indicator for the strict grid editor.
//!
//! One classifier ([`FlowchartEditor::hit_canvas`]) decides what a press at a screen point
//! does, so the cursor shown on hover always matches the action a click starts.

use flow_core::{
    ComputedLayout, DEFAULT_MAX_COLS_PER_PAGE, End, Side, StepKind, layout_flow, page_break_columns,
};
use gpui::{CursorStyle, Pixels, Point as GpuiPoint};
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::state::{EditorMode, PageViewMode};
use crate::canvas_geom::{
    autoconnect_geometry, autoconnect_menu_items, has_adjacent_lane, hit_connection_point,
    hit_lane_header, hit_line, hit_line_endpoint, hit_line_segment_handle, hit_step,
    is_side_occupied,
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
    },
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
    Empty,
}

impl CanvasHit {
    /// Cursor that tells the user what a press on this target does.
    pub(super) fn cursor(&self, connecting_keyboard: bool) -> CursorStyle {
        if connecting_keyboard {
            return match self {
                Self::Step(_) => CursorStyle::Crosshair,
                _ => CursorStyle::Arrow,
            };
        }
        match self {
            Self::Minimap | Self::Empty => CursorStyle::Arrow,
            Self::AutoConnectMenuItem { .. }
            | Self::AutoConnectArrow { .. }
            | Self::Line(_)
            | Self::HeaderLogo => CursorStyle::PointingHand,
            Self::HeaderTitle | Self::HeaderCode => CursorStyle::IBeam,
            Self::PageBreak(_) => CursorStyle::ResizeLeftRight,
            Self::LineSegmentHandle { horizontal, .. } => {
                if *horizontal {
                    CursorStyle::ResizeUpDown
                } else {
                    CursorStyle::ResizeLeftRight
                }
            }
            Self::LineEndpoint { .. } | Self::ConnectionPoint { .. } => CursorStyle::Crosshair,
            Self::Step(_) | Self::LaneHeader { .. } => CursorStyle::OpenHand,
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
        | EditorMode::DraggingMinimap => Some(CursorStyle::ClosedHand),
        EditorMode::ConnectingLine { .. } | EditorMode::ReconnectingLine { .. } => {
            Some(CursorStyle::Crosshair)
        }
        EditorMode::MarqueeSelect { .. } => Some(CursorStyle::Arrow),
        EditorMode::DraggingPageBreak { .. } | EditorMode::DraggingZoomSlider { .. } => {
            Some(CursorStyle::ResizeLeftRight)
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
        let layout = layout_flow(flow);
        let zoom = self.camera.zoom;

        // In keyboard connect mode (`C`), only target steps matter.
        if matches!(self.mode, EditorMode::ConnectingFromStep { .. }) {
            if let Some(step) = hit_step(flow, &layout, world_pt) {
                return CanvasHit::Step(step.id.clone());
            }
            return CanvasHit::Empty;
        }

        // 1. AutoConnect mini menu and available-side arrows of the hovered step.
        if let Some(hovered_id) = self.hover.step_id()
            && let Some(step_rect) = layout.step_rect(hovered_id)
        {
            for side in Side::ALL {
                if is_side_occupied(flow, &layout, hovered_id, side) {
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

        // 4. Visible connection points start a new connector.
        for step in flow.steps.iter().rev() {
            let show_ports =
                self.selection.contains(&step.id) || self.hover.step_id() == Some(step.id.as_str());
            if show_ports
                && let Some(rect) = layout.step_rect(&step.id)
                && let Some(side) = hit_connection_point(rect, world_pt, zoom)
            {
                return CanvasHit::ConnectionPoint {
                    step_id: step.id.clone(),
                    side,
                };
            }
        }

        // 4-6. Shapes, connectors, and swimlane headers.
        if let Some(step) = hit_step(flow, &layout, world_pt) {
            return CanvasHit::Step(step.id.clone());
        }
        if let Some(line_id) = hit_line(flow, &layout, world_pt, zoom) {
            return CanvasHit::Line(line_id);
        }
        if let Some((lane_id, index)) = hit_lane_header(&layout, world_pt) {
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
        }
        CanvasHit::Empty
    }

    /// Recompute the hover cursor for `screen` and redraw only when it changes.
    pub(super) fn refresh_hover_cursor(
        &mut self,
        screen: GpuiPoint<Pixels>,
        cx: &mut gpui::Context<Self>,
    ) {
        let connecting_kb = matches!(self.mode, EditorMode::ConnectingFromStep { .. });
        let next = HoverCursor(self.hit_canvas(screen).cursor(connecting_kb));
        let changed = self.slots.update(&HOVER_CURSOR_SLOT, |current| {
            let changed = *current != next;
            *current = next;
            changed
        });
        if changed {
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
