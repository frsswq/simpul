//! Canvas hit classification and mouse cursor indicator for the strict grid editor.
//!
//! One classifier ([`FlowchartEditor::hit_canvas`]) decides what a press at a screen point
//! does, so the cursor shown on hover always matches the action a click starts.

use flow_core::{End, Side, StepKind, layout_flow};
use gpui::{CursorStyle, Pixels, Point as GpuiPoint};
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::state::EditorMode;
use crate::canvas_geom::{
    autoconnect_geometry, autoconnect_menu_items, has_adjacent_lane, hit_connection_point,
    hit_lane_header, hit_line, hit_line_endpoint, hit_step, is_side_occupied,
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

        // 3. Endpoint handles of the single selected line for reconnecting either end.
        if let Some(line_id) = self.single_selected_line_id()
            && let Some((line_idx, line)) =
                flow.lines.iter().enumerate().find(|(_, l)| l.id == line_id)
            && let Some(path) = layout.line_paths.get(line_idx)
            && let Some(moving_from) = hit_line_endpoint(path, world_pt, zoom)
        {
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
