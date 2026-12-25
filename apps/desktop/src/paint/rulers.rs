//! Elevated diagram page sheet, optional faint alignment hairlines, spacing corridor badges,
//! and spatial drop-target insertion guides (`Cell`, `InsertColumn`, `InsertTrack`).

use flow_core::{
    CELL_HEIGHT, CELL_WIDTH, ComputedLayout, Flow, Frame, Point, Rect, SOP_TEMPLATE, StepKind,
};
use rune::Align;

use super::shapes::paint_shape_outline;
use super::{
    CanvasOut, LocalRect, color_accent, color_accent_soft, color_paper, rect_to_screen,
    rounded_rect_path, to_screen,
};
use crate::camera::Camera;
use crate::canvas_geom::GridDropTarget;
use crate::theme::{
    CONTAINER_ACTIVE, GRID_MAJOR, LANE_INSERT, PAGE_BORDER, PRIMARY, UI_FONT_FAMILY,
    WEIGHT_SEMIBOLD, rgb, rgba,
};

const PAGE_MARGIN_WORLD: f64 = 24.0;

/// Paint the elevated white page sheet with soft drop shadow.
pub(super) fn paint_page_sheet(camera: Camera, frame: &Frame, out: &mut CanvasOut) {
    let sheet_world = Rect::new(
        -PAGE_MARGIN_WORLD,
        -PAGE_MARGIN_WORLD,
        frame.width + PAGE_MARGIN_WORLD * 2.0,
        frame.height + PAGE_MARGIN_WORLD * 2.0,
    );
    let sheet = rect_to_screen(camera, sheet_world);
    for (offset, alpha) in [
        (5.0_f32, 0x0000_0008),
        (3.0, 0x0000_000D),
        (1.0, 0x0000_0012),
    ] {
        out.fill_rect(
            LocalRect::new(sheet.x + offset, sheet.y + offset, sheet.w, sheet.h),
            rgba(alpha),
        );
    }
    out.fill_stroke_rect(sheet, color_paper(), 1.0, rgb(PAGE_BORDER));
}

/// Optional faint column/row alignment hairlines clipped inside the swimlane body.
pub(super) fn paint_alignment_guides(
    camera: Camera,
    layout: &ComputedLayout,
    show_grid: bool,
    out: &mut CanvasOut,
) {
    if !show_grid || layout.lanes.is_empty() {
        return;
    }
    let (Some(first_lane), Some(last_lane)) = (layout.lanes.first(), layout.lanes.last()) else {
        return;
    };
    let top_y = first_lane.rect.y;
    let bot_y = last_lane.rect.bottom();

    for band in &layout.columns {
        let top = to_screen(camera, Point::new(band.center_x(), top_y));
        let bot = to_screen(camera, Point::new(band.center_x(), bot_y));
        out.line(top, bot, 1.0, rgb(GRID_MAJOR));
    }

    for lane in &layout.lanes {
        for &ty in &lane.track_ys {
            let cy = ty + CELL_HEIGHT / 2.0;
            let left = to_screen(camera, Point::new(lane.header.right(), cy));
            let right = to_screen(camera, Point::new(lane.rect.right(), cy));
            out.line(left, right, 1.0, rgb(GRID_MAJOR));
        }
    }
}

/// Paint the live spatial drop target while dragging an existing step or a stencil shape.
pub(super) fn paint_drop_target_preview(
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    target: &GridDropTarget,
    shape_kind: StepKind,
    is_swap: bool,
    out: &mut CanvasOut,
) {
    match target {
        GridDropTarget::Cell(slot) => {
            let Some(cell) = layout.cell_rect(flow, &slot.lane, slot.track, slot.col) else {
                return;
            };
            let bounds = rect_to_screen(camera, cell);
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
            out.fill_stroke_rounded_rect(bounds, 3.0, fill_rgba, 2.0, rgb(border_rgb));

            if is_swap {
                paint_pill_badge(
                    camera,
                    Point::new(cell.x + cell.width / 2.0, cell.y - 12.0),
                    "Swap",
                    LANE_INSERT,
                    out,
                );
            } else {
                paint_centered_ghost(camera, cell, shape_kind, out);
            }
        }
        GridDropTarget::InsertColumn { lane, track, col } => {
            let Some(lane_layout) = layout.lanes.iter().find(|l| l.id == *lane) else {
                return;
            };
            let (Some(first_lane), Some(last_lane)) = (layout.lanes.first(), layout.lanes.last())
            else {
                return;
            };
            let spec = SOP_TEMPLATE.frame;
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

            let top_sp = to_screen(camera, Point::new(seam_x, first_lane.rect.y));
            let bot_sp = to_screen(camera, Point::new(seam_x, last_lane.rect.bottom()));
            out.line(top_sp, bot_sp, 3.0, rgb(PRIMARY));
            paint_end_caps(top_sp, bot_sp, PRIMARY, out);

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
            paint_centered_ghost(
                camera,
                Rect::new(ghost_x, ty, CELL_WIDTH, CELL_HEIGHT),
                shape_kind,
                out,
            );
            let badge_label = if is_append {
                "+ New Column"
            } else {
                "+ Insert Column"
            };
            paint_pill_badge(
                camera,
                Point::new(seam_x, first_lane.rect.y - 12.0),
                badge_label,
                PRIMARY,
                out,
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

            let left_sp = to_screen(camera, Point::new(lane_layout.header.right() + 6.0, seam_y));
            let right_sp = to_screen(camera, Point::new(lane_layout.rect.right() - 6.0, seam_y));
            out.line(left_sp, right_sp, 3.0, rgb(PRIMARY));
            paint_end_caps(left_sp, right_sp, PRIMARY, out);

            let cx_world = layout.col_x(flow, *col) + CELL_WIDTH / 2.0;
            paint_centered_ghost(
                camera,
                Rect::new(
                    cx_world - CELL_WIDTH / 2.0,
                    seam_y - CELL_HEIGHT / 2.0,
                    CELL_WIDTH,
                    CELL_HEIGHT,
                ),
                shape_kind,
                out,
            );

            let badge_label = if t_idx == 0 {
                "+ Row Above"
            } else if t_idx >= lane_layout.track_ys.len() {
                "+ Row Below"
            } else {
                "+ Insert Row"
            };
            paint_pill_badge(
                camera,
                Point::new(cx_world, seam_y - 14.0),
                badge_label,
                PRIMARY,
                out,
            );
        }
    }
}

fn paint_centered_ghost(camera: Camera, cell: Rect, kind: StepKind, out: &mut CanvasOut) {
    let (w, h) = kind.default_size();
    let rect = Rect::new(
        cell.x + (cell.width - w) / 2.0,
        cell.y + (cell.height - h) / 2.0,
        w,
        h,
    );
    paint_shape_outline(
        camera,
        rect,
        kind,
        color_accent_soft(),
        color_accent(),
        1.5,
        out,
    );
}

fn paint_end_caps(a: [f32; 2], b: [f32; 2], color: u32, out: &mut CanvasOut) {
    for pt in [a, b] {
        out.fill_stroke_circle(pt[0], pt[1], 4.0, rgb(color), 1.0, color_paper());
    }
}

fn paint_pill_badge(
    camera: Camera,
    center_world: Point,
    label: &str,
    bg_hex: u32,
    out: &mut CanvasOut,
) {
    let sp = to_screen(camera, center_world);
    let badge_w = (label.len() as f32 * 6.4 + 16.0).max(52.0);
    let badge_h = 18.0_f32;
    let badge = LocalRect::new(
        sp[0] - badge_w * 0.5,
        sp[1] - badge_h * 0.5,
        badge_w,
        badge_h,
    );
    out.fill_rounded_rect(badge, 4.0, rgb(bg_hex));
    out.push_text(
        badge,
        label,
        UI_FONT_FAMILY,
        10.0,
        WEIGHT_SEMIBOLD,
        color_paper(),
        Align::Center,
    );
}

/// Paint a dashed accent ring on the source step while in keyboard connect mode (`C`).
pub(super) fn paint_connect_source_ring(camera: Camera, step_rect: Rect, out: &mut CanvasOut) {
    let pad = 6.0;
    let ring = Rect::new(
        step_rect.x - pad,
        step_rect.y - pad,
        step_rect.width + pad * 2.0,
        step_rect.height + pad * 2.0,
    );
    let r = rect_to_screen(camera, ring);
    out.stroke_path_dashed(&rounded_rect_path(r, 4.0), 2.5, &[6.0, 4.0], rgb(PRIMARY));
}

/// Active or hovered spacing corridor indicator drawn during margin/column/row gap hover or drag.
#[derive(Debug, Clone)]
pub(crate) enum GapIndicator {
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
    camera: Camera,
    left_x: f64,
    right_x: f64,
    top_y: f64,
    bot_y: f64,
    gap_px: u16,
    active: bool,
    out: &mut CanvasOut,
) {
    let band_rect = Rect::new(left_x, top_y, (right_x - left_x).max(2.0), bot_y - top_y);
    let alpha = if active { 0x1E } else { 0x0F };
    out.fill_rect(
        rect_to_screen(camera, band_rect),
        rgba((PRIMARY << 8) | alpha),
    );
    let mid_x = f64::midpoint(left_x, right_x);
    let top_sp = to_screen(camera, Point::new(mid_x, top_y));
    let bot_sp = to_screen(camera, Point::new(mid_x, bot_y));
    out.line(top_sp, bot_sp, 1.5, rgb(PRIMARY));
    let label = format!("{gap_px} px");
    paint_pill_badge(
        camera,
        Point::new(mid_x, top_y + 18.0),
        &label,
        PRIMARY,
        out,
    );
}

pub(super) fn paint_gap_indicator(
    camera: Camera,
    layout: &ComputedLayout,
    indicator: &GapIndicator,
    out: &mut CanvasOut,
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
                camera,
                left_x,
                right_x,
                first_lane.rect.y,
                last_lane.rect.bottom(),
                *gap_px,
                *active,
                out,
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
                camera,
                left_col.right(),
                right_col.x,
                first_lane.rect.y,
                last_lane.rect.bottom(),
                *gap_px,
                *active,
                out,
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
                camera,
                left_x,
                right_x,
                first_lane.rect.y,
                last_lane.rect.bottom(),
                *gap_px,
                *active,
                out,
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
            out.fill_rect(
                rect_to_screen(camera, Rect::new(left_x, band_y, right_x - left_x, band_h)),
                rgba((PRIMARY << 8) | alpha),
            );
            let left_sp = to_screen(camera, Point::new(left_x, line_y));
            let right_sp = to_screen(camera, Point::new(right_x, line_y));
            out.line(left_sp, right_sp, 1.5, rgb(PRIMARY));
            let label = format!("{gap_px} px");
            paint_pill_badge(camera, Point::new(mid_x, line_y), &label, PRIMARY, out);
        }
    }
}
