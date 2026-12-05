//! Canvas hit classification and the mouse cursor indicator.
//!
//! One classifier ([`FlowchartEditor::hit_canvas`]) decides what a press at a screen point
//! does, so the cursor shown on hover always matches the action a click starts.
//!
//! Cursor mapping follows Visio and draw.io with the shapes GPUI exposes:
//! - Resize arrows on shape handles, connector segment grips, and swimlane dividers.
//! - Crosshair on connection points, connector ends, and while drawing or gluing a connector.
//! - Pointing hand on `AutoConnect` arrows, mini-menu shapes, and connectors (click to select).
//! - Open hand on movable shapes and swimlane headers, closed hand while moving or panning.
//!   GPUI has no four-headed `move` cursor (its own `cursor_move()` maps to `ClosedHand`).
//! - Copy or not-allowed while dragging a stencil shape over or outside the page.

use flow_core::{End, Point, Rect, Side, StepKind, route_all_lines};
use gpui::{CursorStyle, Pixels, Point as GpuiPoint};
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::state::EditorMode;
use crate::canvas_geom::{
    ResizeHandle, SegmentGrip, autoconnect_geometry, autoconnect_menu_items, hit_connection_point,
    hit_lane_divider, hit_lane_header, hit_line, hit_line_endpoint, hit_resize_handle,
    hit_segment_grip, hit_step, is_side_occupied,
};
use crate::paint::minimap_bounds;

/// Slot for the cursor of the canvas target under the pointer while no drag is active.
pub(in crate::editor) static HOVER_CURSOR_SLOT: Slot<HoverCursor> = Slot::new();

/// Derived cursor for the last idle pointer position over the canvas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::editor) struct HoverCursor(pub CursorStyle);

/// Topmost interactive canvas target at a point, in mouse-down priority order.
#[derive(Debug, Clone)]
pub(super) enum CanvasHit {
    Minimap,
    AutoConnectMenuItem {
        step_id: String,
        side: Side,
        kind: StepKind,
    },
    AutoConnectArrow {
        step_id: String,
        side: Side,
    },
    ResizeHandle {
        step_id: String,
        handle: ResizeHandle,
        rect: Rect,
    },
    SegmentGrip {
        line_id: String,
        grip: SegmentGrip,
        path: Vec<Point>,
    },
    LineEndpoint {
        line_id: String,
        moving_from: bool,
        fixed_end: End,
    },
    ConnectionPoint {
        step_id: String,
        side: Side,
    },
    Step(String),
    Line(String),
    LaneDivider {
        lane_id: String,
        height: f64,
    },
    LaneHeader {
        lane_id: String,
        index: usize,
    },
    Empty,
}

impl CanvasHit {
    /// Cursor that tells the user what a press on this target does.
    pub(super) fn cursor(&self) -> CursorStyle {
        match self {
            Self::Minimap | Self::Empty => CursorStyle::Arrow,
            Self::AutoConnectMenuItem { .. } | Self::AutoConnectArrow { .. } | Self::Line(_) => {
                CursorStyle::PointingHand
            }
            Self::ResizeHandle { handle, .. } => resize_handle_cursor(*handle),
            Self::SegmentGrip { grip, .. } => segment_cursor(grip.vertical),
            Self::LineEndpoint { .. } | Self::ConnectionPoint { .. } => CursorStyle::Crosshair,
            Self::Step(_) | Self::LaneHeader { .. } => CursorStyle::OpenHand,
            Self::LaneDivider { .. } => CursorStyle::ResizeRow,
        }
    }
}

/// Directional resize arrow for a shape selection handle.
pub(super) fn resize_handle_cursor(handle: ResizeHandle) -> CursorStyle {
    match handle {
        ResizeHandle::NorthWest | ResizeHandle::SouthEast => CursorStyle::ResizeUpLeftDownRight,
        ResizeHandle::NorthEast | ResizeHandle::SouthWest => CursorStyle::ResizeUpRightDownLeft,
        ResizeHandle::North | ResizeHandle::South => CursorStyle::ResizeUpDown,
        ResizeHandle::East | ResizeHandle::West => CursorStyle::ResizeLeftRight,
    }
}

/// A vertical connector segment moves sideways; a horizontal one moves up or down.
fn segment_cursor(vertical: bool) -> CursorStyle {
    if vertical {
        CursorStyle::ResizeLeftRight
    } else {
        CursorStyle::ResizeUpDown
    }
}

/// Window-wide cursor for an active pointer interaction, kept even outside the canvas.
///
/// Returns `None` when no drag is active, so the hover cursor and child widgets decide.
pub(in crate::editor) fn mode_cursor(mode: &EditorMode) -> Option<CursorStyle> {
    match mode {
        EditorMode::Idle | EditorMode::InlineEditing { .. } => None,
        EditorMode::Panning { .. }
        | EditorMode::DraggingSteps { .. }
        | EditorMode::ReorderingLane { .. }
        | EditorMode::DraggingMinimap => Some(CursorStyle::ClosedHand),
        EditorMode::ResizingStep { handle, .. } => Some(resize_handle_cursor(*handle)),
        EditorMode::ResizingLane { .. } => Some(CursorStyle::ResizeRow),
        EditorMode::ConnectingLine { .. } | EditorMode::ReconnectingLine { .. } => {
            Some(CursorStyle::Crosshair)
        }
        EditorMode::DraggingBend { vertical, .. } => Some(segment_cursor(*vertical)),
        EditorMode::MarqueeSelect { .. } => Some(CursorStyle::Arrow),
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
            // Before the drag threshold the stencil tile keeps its own grab cursor.
            (false, _) => None,
            (true, Some(_)) => Some(CursorStyle::DragCopy),
            (true, None) => Some(CursorStyle::OperationNotAllowed),
        },
    }
}

impl FlowchartEditor {
    /// Classify the topmost interactive canvas target under `screen`.
    ///
    /// The order matches the mouse-down dispatch: minimap, `AutoConnect` controls, resize
    /// handles, selected connector grips and ends, connection points, shapes, connectors,
    /// swimlane dividers, swimlane headers, then empty page.
    pub(super) fn hit_canvas(&self, screen: GpuiPoint<Pixels>) -> CanvasHit {
        if self.show_minimap() && minimap_bounds(self.canvas_bounds).contains(&screen) {
            return CanvasHit::Minimap;
        }

        let world_pt = self.screen_to_world(screen);
        let flow = self.flow();
        let zoom = self.camera.zoom;

        // 1. AutoConnect mini menu and available-side arrows of the hovered step.
        if let Some(hovered_id) = self.hover.step_id()
            && let Some(step) = flow.steps.iter().find(|s| s.id == hovered_id)
        {
            for side in Side::ALL {
                if is_side_occupied(flow, hovered_id, side) {
                    continue;
                }
                let geom = autoconnect_geometry(step, side, zoom);
                if self.hover.arrow() == Some((hovered_id, side)) {
                    for (kind, item_rect) in autoconnect_menu_items(geom, zoom) {
                        if item_rect.contains(world_pt) {
                            return CanvasHit::AutoConnectMenuItem {
                                step_id: hovered_id.to_owned(),
                                side,
                                kind,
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

        // 2. Resize handles of the single selected step (Rule B6).
        if let Some(step_id) = self.single_selected_step_id()
            && let Some(step) = flow.steps.iter().find(|s| s.id == step_id)
            && let Some(handle) = hit_resize_handle(step, world_pt, zoom)
        {
            return CanvasHit::ResizeHandle {
                step_id,
                handle,
                rect: step.rect(),
            };
        }

        // 3. Segment grips and endpoint handles of the single selected line (Rules C1, C6).
        if let Some(line_id) = self.single_selected_line_id()
            && let Some((line_idx, line)) =
                flow.lines.iter().enumerate().find(|(_, l)| l.id == line_id)
            && let Some(path) = route_all_lines(flow).into_iter().nth(line_idx)
        {
            if let Some(grip) = hit_segment_grip(&path, world_pt, zoom) {
                return CanvasHit::SegmentGrip {
                    line_id,
                    grip,
                    path,
                };
            }
            if let Some(moving_from) = hit_line_endpoint(&path, world_pt, zoom) {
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
        }

        // 4. Visible connection points start a new connector (Rule C1).
        for step in flow.steps.iter().rev() {
            let show_ports =
                self.selection.contains(&step.id) || self.hover.step_id() == Some(step.id.as_str());
            if show_ports && let Some(side) = hit_connection_point(step, world_pt, zoom) {
                return CanvasHit::ConnectionPoint {
                    step_id: step.id.clone(),
                    side,
                };
            }
        }

        // 5-8. Shapes, connectors, swimlane dividers, and swimlane headers.
        if let Some(step) = hit_step(flow, world_pt) {
            return CanvasHit::Step(step.id.clone());
        }
        if let Some(line_id) = hit_line(flow, world_pt, zoom) {
            return CanvasHit::Line(line_id);
        }
        if let Some((lane_id, height)) = hit_lane_divider(flow, world_pt, zoom) {
            return CanvasHit::LaneDivider { lane_id, height };
        }
        if let Some((lane_id, index)) = hit_lane_header(flow, world_pt) {
            return CanvasHit::LaneHeader { lane_id, index };
        }
        CanvasHit::Empty
    }

    /// Recompute the hover cursor for `screen` and redraw only when it changes.
    pub(super) fn refresh_hover_cursor(
        &mut self,
        screen: GpuiPoint<Pixels>,
        cx: &mut gpui::Context<Self>,
    ) {
        let next = HoverCursor(self.hit_canvas(screen).cursor());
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
