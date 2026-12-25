//! Canvas hit classification and Rune mouse cursor indicator for the strict grid editor.

use flow_core::{
    CELL_HEIGHT, ComputedLayout, DEFAULT_MAX_COLS_PER_PAGE, DocumentStyle, End, Point, Side,
    StepKind, document_box_rect, document_stack_back_rect, page_break_columns,
};
use rune::Cursor;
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::editor) struct HoverCursor(pub Cursor);

/// Topmost interactive canvas target at a canvas-local point, in mouse-down priority order.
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
    pub(super) fn cursor(&self, connecting_keyboard: bool) -> Cursor {
        if connecting_keyboard {
            return match self {
                Self::Step(_) | Self::StepDocument(_) => Cursor::Crosshair,
                _ => Cursor::Default,
            };
        }
        match self {
            Self::Minimap | Self::Empty => Cursor::Default,
            Self::AutoConnectMenuItem { .. }
            | Self::AutoConnectArrow { .. }
            | Self::Line(_)
            | Self::StepDocument(_)
            | Self::HeaderLogo => Cursor::Pointer,
            Self::HeaderTitle | Self::HeaderCode => Cursor::Text,
            Self::PageBreak(_) | Self::HorizontalGap(_) => Cursor::ResizeEw,
            Self::RowGap { .. } | Self::StepSpanHandle { .. } => Cursor::ResizeNs,
            Self::LineSegmentHandle { horizontal, .. } => {
                if *horizontal {
                    Cursor::ResizeNs
                } else {
                    Cursor::ResizeEw
                }
            }
            Self::LineEndpoint { .. } | Self::ConnectionPoint { .. } => Cursor::Crosshair,
            Self::Step(_) | Self::LaneHeader { .. } | Self::LineLabel(_) => Cursor::Grab,
        }
    }
}

/// Window-wide cursor for an active pointer interaction.
pub(in crate::editor) fn mode_cursor(mode: &EditorMode) -> Option<Cursor> {
    match mode {
        EditorMode::Idle
        | EditorMode::InlineEditing { .. }
        | EditorMode::ConnectingFromStep { .. } => None,
        EditorMode::Panning { .. }
        | EditorMode::MovingSteps { .. }
        | EditorMode::ReorderingLane { .. }
        | EditorMode::DraggingLineLabel { .. }
        | EditorMode::DraggingMinimap => Some(Cursor::Grabbing),
        EditorMode::ConnectingLine { .. } | EditorMode::ReconnectingLine { .. } => {
            Some(Cursor::Crosshair)
        }
        EditorMode::MarqueeSelect { .. } => Some(Cursor::Default),
        EditorMode::DraggingPageBreak { .. }
        | EditorMode::DraggingZoomSlider { .. }
        | EditorMode::ResizingOutlineSidebar { .. }
        | EditorMode::ResizingColumnGap { .. } => Some(Cursor::ResizeEw),
        EditorMode::DraggingSheetTab {
            moved,
            insert_index,
            ..
        } => match (moved, insert_index) {
            (false, _) => None,
            (true, Some(_)) => Some(Cursor::Grabbing),
            (true, None) => Some(Cursor::NotAllowed),
        },
        EditorMode::DraggingOutlineRow {
            moved, target_step, ..
        } => match (moved, target_step) {
            (false, _) => None,
            (true, Some(_)) => Some(Cursor::Grabbing),
            (true, None) => Some(Cursor::NotAllowed),
        },
        EditorMode::ResizingRowGap { .. } | EditorMode::ResizingStepSpan { .. } => {
            Some(Cursor::ResizeNs)
        }
        EditorMode::DraggingLineSegment { horizontal, .. } => Some(if *horizontal {
            Cursor::ResizeNs
        } else {
            Cursor::ResizeEw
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
            (true, Some(_)) => Some(Cursor::Copy),
            (true, None) => Some(Cursor::NotAllowed),
        },
        EditorMode::DraggingPaletteDocument {
            target_step,
            dragged,
            ..
        } => match (dragged, target_step) {
            (false, _) => None,
            (true, Some(_)) => Some(Cursor::Copy),
            (true, None) => Some(Cursor::NotAllowed),
        },
    }
}

impl FlowchartEditor {
    /// True if canvas-local `(lx, ly)` lies inside the overview minimap box.
    pub(super) fn point_in_minimap(&self, local: Point) -> bool {
        if !self.show_minimap() {
            return false;
        }
        let m = minimap_bounds(self.canvas_rect[2], self.canvas_rect[3]);
        local.x >= f64::from(m.x)
            && local.x <= f64::from(m.x + m.w)
            && local.y >= f64::from(m.y)
            && local.y <= f64::from(m.y + m.h)
    }

    /// Classify the topmost interactive canvas target under canvas-local `local`.
    pub(in crate::editor) fn hit_canvas(&self, local: Point) -> CanvasHit {
        if self.point_in_minimap(local) {
            return CanvasHit::Minimap;
        }

        let world_pt = self.camera.local_to_world(local);
        let flow = self.flow();
        let cached = self.cached_full_layout();
        let layout = &*cached.layout;
        let zoom = self.camera.zoom;

        if matches!(self.mode, EditorMode::ConnectingFromStep { .. }) {
            if let Some(line_id) = hit_line_label(flow, layout, world_pt, zoom) {
                return CanvasHit::LineLabel(line_id);
            }
            if let Some(step) = hit_step(flow, layout, world_pt) {
                return CanvasHit::Step(step.id.clone());
            }
            return CanvasHit::Empty;
        }

        // 1. AutoConnect mini menu and available-side arrows.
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

        // 2. Selected line endpoint & segment handles.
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

        // 3. Step span resize corner handles.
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

        // 4. Connection points.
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

        // 5. Document callouts, line labels, shapes, lines, lane headers, header fields.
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

        // 6. Page breaks and spacing corridors.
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

            let body_left = first_lane.header.right();
            let body_right = first_lane.rect.right();
            let border_tol = (6.0 / zoom).clamp(4.0, 10.0);
            if world_pt.x >= body_left && world_pt.x <= body_right + border_tol {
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
                    for c in 0..layout.columns.len().saturating_sub(1) {
                        let gap_left = layout.columns[c].right() + 6.0;
                        let gap_right = layout.columns[c + 1].x - 6.0;
                        if gap_right > gap_left && world_pt.x >= gap_left && world_pt.x <= gap_right
                        {
                            return CanvasHit::HorizontalGap(HorizontalGap::Column(c as u16));
                        }
                    }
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

    /// Recompute hover cursor, hovered port, and hovered spacing corridor for canvas-local `local`.
    pub(super) fn refresh_hover_cursor(&mut self, local: Point) {
        let connecting_kb = matches!(self.mode, EditorMode::ConnectingFromStep { .. });
        let pointer_world = self.camera.local_to_world(local);
        let hit = self.hit_canvas(local);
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
        self.slots.insert(&HOVER_CURSOR_SLOT, next);
        self.update_chrome(|chrome| {
            chrome.hovered_gap = next_gap;
            chrome.hovered_logo = next_logo_hover;
            chrome.hovered_port = next_port;
            chrome.pointer_world = Some(pointer_world);
        });
    }

    pub(in crate::editor) fn hover_cursor(&self) -> Cursor {
        if self.space_pan_held {
            return Cursor::Grab;
        }
        self.slots
            .get(&HOVER_CURSOR_SLOT)
            .map_or(Cursor::Default, |cursor| cursor.0)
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
