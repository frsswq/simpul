//! Elevated diagram page sheet, optional faint alignment hairlines, and spatial drop-target
//! insertion guides (`Cell`, `InsertColumn`, `InsertTrack`) shown only during active drags.

use flow_core::{
    CELL_HEIGHT, CELL_WIDTH, ComputedLayout, Flow, Frame, Point, Rect, StepKind, template_for,
};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, FontWeight, Pixels, TextAlign, Window, fill, point,
    px, quad, rgb, rgba, size,
};

use super::shapes::paint_shape_outline;
use super::{
    color_accent, color_accent_soft, color_paper, paint_wrapped_text, rect_to_screen, to_screen,
};
use crate::camera::Camera;
use crate::canvas_geom::GridDropTarget;
use crate::theme::{
    CONTAINER_ACTIVE, GRID_MAJOR, LANE_INSERT, PAGE_BORDER, PRIMARY, UI_FONT_FAMILY,
};

const PAGE_MARGIN_WORLD: f64 = 24.0;

/// Paint the elevated white page sheet with soft drop shadow.
pub(super) fn paint_page_sheet(
    viewport: Bounds<Pixels>,
    camera: Camera,
    frame: &Frame,
    window: &mut Window,
) {
    let sheet_world = Rect::new(
        -PAGE_MARGIN_WORLD,
        -PAGE_MARGIN_WORLD,
        frame.width + PAGE_MARGIN_WORLD * 2.0,
        frame.height + PAGE_MARGIN_WORLD * 2.0,
    );
    let sheet = rect_to_screen(viewport, camera, sheet_world);

    for (offset, alpha) in [
        (5.0_f32, 0x0000_0008),
        (3.0, 0x0000_000D),
        (1.0, 0x0000_0012),
    ] {
        let shadow = Bounds::new(
            point(sheet.origin.x + px(offset), sheet.origin.y + px(offset)),
            sheet.size,
        );
        window.paint_quad(fill(shadow, rgba(alpha)));
    }

    window.paint_quad(quad(
        sheet,
        Corners::all(px(0.0)),
        color_paper(),
        Edges::all(px(1.0)),
        rgb(PAGE_BORDER),
        BorderStyle::Solid,
    ));
}

/// Optional faint column/row alignment hairlines clipped strictly inside the swimlane body.
/// Off by default so the diagram sheet stays visually clean.
pub(super) fn paint_alignment_guides(
    viewport: Bounds<Pixels>,
    camera: Camera,
    layout: &ComputedLayout,
    show_grid: bool,
    window: &mut Window,
) {
    if !show_grid || layout.lanes.is_empty() {
        return;
    }
    let Some(first_lane) = layout.lanes.first() else {
        return;
    };
    let Some(last_lane) = layout.lanes.last() else {
        return;
    };
    let top_y = first_lane.rect.y;
    let bot_y = last_lane.rect.bottom();

    for band in &layout.columns {
        let top = to_screen(viewport, camera, Point::new(band.center_x(), top_y));
        let bot = to_screen(viewport, camera, Point::new(band.center_x(), bot_y));
        window.paint_quad(fill(
            Bounds::new(top, size(px(1.0), (bot.y - top.y).max(px(1.0)))),
            rgb(GRID_MAJOR),
        ));
    }

    for lane in &layout.lanes {
        for &ty in &lane.track_ys {
            let cy = ty + CELL_HEIGHT / 2.0;
            let left = to_screen(viewport, camera, Point::new(lane.header.right(), cy));
            let right = to_screen(viewport, camera, Point::new(lane.rect.right(), cy));
            window.paint_quad(fill(
                Bounds::new(left, size((right.x - left.x).max(px(1.0)), px(1.0))),
                rgb(GRID_MAJOR),
            ));
        }
    }
}

/// Paint the live spatial drop target while dragging an existing step or a stencil shape.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_drop_target_preview(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    target: &GridDropTarget,
    shape_kind: StepKind,
    is_swap: bool,
    window: &mut Window,
    cx: &mut App,
) {
    match target {
        GridDropTarget::Cell(slot) => {
            let Some(cell) = layout.cell_rect(flow, &slot.lane, slot.track, slot.col) else {
                return;
            };
            let bounds = rect_to_screen(viewport, camera, cell);
            let border_rgb = if is_swap {
                LANE_INSERT
            } else {
                CONTAINER_ACTIVE
            };
            let fill_rgba = if is_swap {
                rgba((LANE_INSERT << 8) | 0x22)
            } else {
                rgba((CONTAINER_ACTIVE << 8) | 0x1A)
            };
            window.paint_quad(quad(
                bounds,
                Corners::all(px(3.0)),
                fill_rgba,
                Edges::all(px(2.0)),
                rgb(border_rgb),
                BorderStyle::Solid,
            ));

            if is_swap {
                paint_pill_badge(
                    viewport,
                    camera,
                    Point::new(cell.x + cell.width / 2.0, cell.y - 12.0),
                    "Swap",
                    LANE_INSERT,
                    window,
                    cx,
                );
            } else {
                paint_centered_ghost(viewport, camera, cell, shape_kind, window);
            }
        }
        GridDropTarget::InsertColumn { lane, track, col } => {
            let Some(lane_layout) = layout.lanes.iter().find(|l| l.id == *lane) else {
                return;
            };
            let Some(first_lane) = layout.lanes.first() else {
                return;
            };
            let Some(last_lane) = layout.lanes.last() else {
                return;
            };
            let spec = template_for(&flow.template).frame;

            let is_append = *col >= layout.col_count();
            let seam_x = if is_append {
                layout
                    .columns
                    .last()
                    .map_or(spec.lane_header_width + 24.0, |last| {
                        last.right() + last.gap_after * 0.45
                    })
            } else if *col == 0 {
                layout
                    .columns
                    .first()
                    .map_or(spec.lane_header_width + 24.0, |c0| {
                        f64::midpoint(spec.lane_header_width, c0.x)
                    })
            } else if let (Some(prev), Some(next)) = (
                layout.columns.get(usize::from(*col - 1)),
                layout.columns.get(usize::from(*col)),
            ) {
                f64::midpoint(prev.right(), next.x)
            } else {
                spec.lane_header_width + 24.0
            };

            // Full-height vertical insertion bar across all swimlanes.
            let top_sp = to_screen(viewport, camera, Point::new(seam_x, first_lane.rect.y));
            let bot_sp = to_screen(
                viewport,
                camera,
                Point::new(seam_x, last_lane.rect.bottom()),
            );
            let bar_w = px(3.0);
            window.paint_quad(fill(
                Bounds::new(
                    point(top_sp.x - bar_w * 0.5, top_sp.y),
                    size(bar_w, (bot_sp.y - top_sp.y).max(px(4.0))),
                ),
                rgb(PRIMARY),
            ));
            paint_end_caps(top_sp, bot_sp, PRIMARY, window);

            // Ghost shape at the target lane & track aligned to the new column seam.
            let ty = lane_layout
                .track_ys
                .get(usize::from(*track))
                .copied()
                .or_else(|| lane_layout.track_ys.first().copied())
                .unwrap_or(lane_layout.rect.y + 36.0);
            let ghost_x = if is_append {
                seam_x + flow.spacing.col_gap(false) * 0.25
            } else {
                seam_x - CELL_WIDTH / 2.0
            };
            let ghost_cell = Rect::new(ghost_x, ty, CELL_WIDTH, CELL_HEIGHT);
            paint_centered_ghost(viewport, camera, ghost_cell, shape_kind, window);

            let badge_label = if is_append {
                "+ New Column"
            } else {
                "+ Insert Column"
            };
            paint_pill_badge(
                viewport,
                camera,
                Point::new(seam_x, first_lane.rect.y - 12.0),
                badge_label,
                PRIMARY,
                window,
                cx,
            );
        }
        GridDropTarget::InsertTrack {
            lane,
            insert_track,
            col,
        } => {
            let Some(lane_layout) = layout.lanes.iter().find(|l| l.id == *lane) else {
                return;
            };
            let t_idx = usize::from(*insert_track);
            let seam_y = if t_idx == 0 {
                lane_layout.rect.y + 14.0
            } else if t_idx >= lane_layout.track_ys.len() {
                lane_layout.rect.bottom() - 14.0
            } else if let (Some(&prev_ty), Some(&next_top)) = (
                lane_layout.track_ys.get(t_idx - 1),
                lane_layout.track_ys.get(t_idx),
            ) {
                f64::midpoint(prev_ty + CELL_HEIGHT, next_top)
            } else {
                lane_layout.rect.bottom() - 14.0
            };

            // Horizontal insertion bar spanning this swimlane's body.
            let left_sp = to_screen(
                viewport,
                camera,
                Point::new(lane_layout.header.right() + 6.0, seam_y),
            );
            let right_sp = to_screen(
                viewport,
                camera,
                Point::new(lane_layout.rect.right() - 6.0, seam_y),
            );
            let bar_h = px(3.0);
            window.paint_quad(fill(
                Bounds::new(
                    point(left_sp.x, left_sp.y - bar_h * 0.5),
                    size((right_sp.x - left_sp.x).max(px(4.0)), bar_h),
                ),
                rgb(PRIMARY),
            ));
            paint_end_caps(left_sp, right_sp, PRIMARY, window);

            let cx_world = layout.col_x(flow, *col) + CELL_WIDTH / 2.0;
            let ghost_cell = Rect::new(
                cx_world - CELL_WIDTH / 2.0,
                seam_y - CELL_HEIGHT / 2.0,
                CELL_WIDTH,
                CELL_HEIGHT,
            );
            paint_centered_ghost(viewport, camera, ghost_cell, shape_kind, window);

            let badge_label = if t_idx == 0 {
                "+ Row Above"
            } else if t_idx >= lane_layout.track_ys.len() {
                "+ Row Below"
            } else {
                "+ Insert Row"
            };
            paint_pill_badge(
                viewport,
                camera,
                Point::new(cx_world, seam_y - 14.0),
                badge_label,
                PRIMARY,
                window,
                cx,
            );
        }
    }
}

fn paint_centered_ghost(
    viewport: Bounds<Pixels>,
    camera: Camera,
    cell: Rect,
    kind: StepKind,
    window: &mut Window,
) {
    let (w, h) = kind.default_size();
    let rect = Rect::new(
        cell.x + (cell.width - w) / 2.0,
        cell.y + (cell.height - h) / 2.0,
        w,
        h,
    );
    paint_shape_outline(
        viewport,
        camera,
        rect,
        kind,
        color_accent_soft(),
        color_accent(),
        1.5,
        window,
    );
}

fn paint_end_caps(a: gpui::Point<Pixels>, b: gpui::Point<Pixels>, color: u32, window: &mut Window) {
    let cap_r = px(4.0);
    for cap_pt in [a, b] {
        window.paint_quad(quad(
            Bounds::new(
                point(cap_pt.x - cap_r, cap_pt.y - cap_r),
                size(cap_r * 2.0, cap_r * 2.0),
            ),
            Corners::all(cap_r),
            rgb(color),
            Edges::all(px(1.0)),
            color_paper(),
            BorderStyle::Solid,
        ));
    }
}

fn paint_pill_badge(
    viewport: Bounds<Pixels>,
    camera: Camera,
    center_world: Point,
    label: &str,
    bg_hex: u32,
    window: &mut Window,
    cx: &mut App,
) {
    let sp = to_screen(viewport, camera, center_world);
    let badge_w = px((label.len() as f32 * 6.4 + 16.0).max(52.0));
    let badge_h = px(18.0);
    let badge = Bounds::new(
        point(sp.x - badge_w * 0.5, sp.y - badge_h * 0.5),
        size(badge_w, badge_h),
    );
    window.paint_quad(quad(
        badge,
        Corners::all(px(4.0)),
        rgb(bg_hex),
        Edges::all(px(0.0)),
        gpui::transparent_black(),
        BorderStyle::Solid,
    ));
    paint_wrapped_text(
        badge,
        label,
        UI_FONT_FAMILY,
        10.0,
        FontWeight::SEMIBOLD,
        color_paper(),
        TextAlign::Center,
        window,
        cx,
    );
}

/// Paint a dashed accent ring on the source step while in keyboard connect mode (`C`).
pub(super) fn paint_connect_source_ring(
    viewport: Bounds<Pixels>,
    camera: Camera,
    step_rect: Rect,
    window: &mut Window,
) {
    let pad = 6.0;
    let ring = Rect::new(
        step_rect.x - pad,
        step_rect.y - pad,
        step_rect.width + pad * 2.0,
        step_rect.height + pad * 2.0,
    );
    let bounds = rect_to_screen(viewport, camera, ring);
    window.paint_quad(quad(
        bounds,
        Corners::all(px(4.0)),
        gpui::transparent_black(),
        Edges::all(px(2.5)),
        rgb(PRIMARY),
        BorderStyle::Dashed,
    ));
}

/// Active or hovered spacing corridor indicator drawn during margin/column/row gap hover or drag.
#[derive(Debug, Clone)]
pub enum GapIndicator {
    LeftMargin {
        gap_px: u16,
        active: bool,
    },
    Column {
        col: u16,
        gap_px: u16,
        active: bool,
    },
    RightMargin {
        gap_px: u16,
        active: bool,
    },
    Row {
        lane_id: String,
        track: u16,
        is_lane_bottom: bool,
        gap_px: u16,
        active: bool,
    },
}

#[allow(clippy::too_many_arguments)]
fn paint_vertical_gap_band(
    viewport: Bounds<Pixels>,
    camera: Camera,
    left_x: f64,
    right_x: f64,
    top_y: f64,
    bot_y: f64,
    gap_px: u16,
    active: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let band_rect = Rect::new(left_x, top_y, (right_x - left_x).max(2.0), bot_y - top_y);
    let alpha = if active { 0x1E } else { 0x0F };
    window.paint_quad(fill(
        rect_to_screen(viewport, camera, band_rect),
        rgba((PRIMARY << 8) | alpha),
    ));
    let mid_x = f64::midpoint(left_x, right_x);
    let top_sp = to_screen(viewport, camera, Point::new(mid_x, top_y));
    let bot_sp = to_screen(viewport, camera, Point::new(mid_x, bot_y));
    window.paint_quad(fill(
        Bounds::new(
            point(top_sp.x - px(0.75), top_sp.y),
            size(px(1.5), (bot_sp.y - top_sp.y).max(px(2.0))),
        ),
        rgb(PRIMARY),
    ));
    let label = format!("{gap_px} px");
    paint_pill_badge(
        viewport,
        camera,
        Point::new(mid_x, top_y + 18.0),
        &label,
        PRIMARY,
        window,
        cx,
    );
}

/// Paint a subtle Figma-style spacing corridor highlight and numeric badge when hovering or
/// dragging an outer margin, column gap, or row gap directly on the canvas.
pub(super) fn paint_gap_indicator(
    viewport: Bounds<Pixels>,
    camera: Camera,
    layout: &ComputedLayout,
    indicator: &GapIndicator,
    window: &mut Window,
    cx: &mut App,
) {
    match indicator {
        GapIndicator::LeftMargin { gap_px, active } => {
            let (Some(first_lane), Some(last_lane)) = (layout.lanes.first(), layout.lanes.last())
            else {
                return;
            };
            let left_x = first_lane.header.right();
            let right_x = layout
                .columns
                .first()
                .map_or(left_x + f64::from(*gap_px), |c| c.x);
            paint_vertical_gap_band(
                viewport,
                camera,
                left_x,
                right_x,
                first_lane.rect.y,
                last_lane.rect.bottom(),
                *gap_px,
                *active,
                window,
                cx,
            );
        }
        GapIndicator::Column {
            col,
            gap_px,
            active,
        } => {
            let col_idx = usize::from(*col);
            let (Some(left_col), Some(right_col)) =
                (layout.columns.get(col_idx), layout.columns.get(col_idx + 1))
            else {
                return;
            };
            let (Some(first_lane), Some(last_lane)) = (layout.lanes.first(), layout.lanes.last())
            else {
                return;
            };
            paint_vertical_gap_band(
                viewport,
                camera,
                left_col.right(),
                right_col.x,
                first_lane.rect.y,
                last_lane.rect.bottom(),
                *gap_px,
                *active,
                window,
                cx,
            );
        }
        GapIndicator::RightMargin { gap_px, active } => {
            let (Some(first_lane), Some(last_lane)) = (layout.lanes.first(), layout.lanes.last())
            else {
                return;
            };
            let right_x = first_lane.rect.right();
            let left_x = (right_x - f64::from(*gap_px)).max(first_lane.header.right());
            paint_vertical_gap_band(
                viewport,
                camera,
                left_x,
                right_x,
                first_lane.rect.y,
                last_lane.rect.bottom(),
                *gap_px,
                *active,
                window,
                cx,
            );
        }
        GapIndicator::Row {
            lane_id,
            track,
            is_lane_bottom,
            gap_px,
            active,
        } => {
            let Some(lane) = layout.lanes.iter().find(|l| l.id == *lane_id) else {
                return;
            };
            let left_x = lane.header.right();
            let right_x = lane.rect.right();
            let mid_x = f64::midpoint(left_x, right_x);
            let alpha = if *active { 0x1E } else { 0x0F };
            let (band_y, band_h, line_y) = if *is_lane_bottom {
                let y = lane.rect.bottom();
                (y - 4.0, 8.0, y)
            } else {
                let t = usize::from(*track);
                let (Some(&ty0), Some(&ty1)) = (lane.track_ys.get(t), lane.track_ys.get(t + 1))
                else {
                    return;
                };
                let top = ty0 + CELL_HEIGHT;
                (top, (ty1 - top).max(2.0), f64::midpoint(top, ty1))
            };
            window.paint_quad(fill(
                rect_to_screen(
                    viewport,
                    camera,
                    Rect::new(left_x, band_y, right_x - left_x, band_h),
                ),
                rgba((PRIMARY << 8) | alpha),
            ));
            let left_sp = to_screen(viewport, camera, Point::new(left_x, line_y));
            let right_sp = to_screen(viewport, camera, Point::new(right_x, line_y));
            window.paint_quad(fill(
                Bounds::new(
                    point(left_sp.x, left_sp.y - px(0.75)),
                    size((right_sp.x - left_sp.x).max(px(2.0)), px(1.5)),
                ),
                rgb(PRIMARY),
            ));
            let label = format!("{gap_px} px");
            paint_pill_badge(
                viewport,
                camera,
                Point::new(mid_x, line_y),
                &label,
                PRIMARY,
                window,
                cx,
            );
        }
    }
}
