//! Multi-page print split guides (dashed column break lines in `All` view) and Visio
//! Off-Page Connector pentagon badges in single-page print preview mode.

use flow_core::{
    ComputedLayout, OffPageConnector, OffPageDirection, Point, Rect, Side, end_point_rect,
};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, FontWeight, PathBuilder, Pixels, TextAlign, Window,
    fill, point, px, quad, rgb, size,
};

use super::{color_ink, color_paper, paint_wrapped_text, to_screen};
use crate::camera::Camera;
use crate::theme::{MUTED_FOREGROUND, PRIMARY, UI_FONT_FAMILY};

/// Paint vertical dashed print page-break lines and page number pills in `All` view.
pub(super) fn paint_page_breaks(
    viewport: Bounds<Pixels>,
    camera: Camera,
    layout: &ComputedLayout,
    break_cols: &[u16],
    window: &mut Window,
    cx: &mut App,
) {
    if break_cols.is_empty() || layout.lanes.is_empty() {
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

    for (idx, &split_col) in break_cols.iter().enumerate() {
        let col_idx = usize::from(split_col);
        let seam_x = if col_idx > 0
            && let (Some(prev), Some(next)) =
                (layout.columns.get(col_idx - 1), layout.columns.get(col_idx))
        {
            f64::midpoint(prev.right(), next.x)
        } else {
            continue;
        };

        let top_sp = to_screen(viewport, camera, Point::new(seam_x, top_y));
        let bot_sp = to_screen(viewport, camera, Point::new(seam_x, bot_y));
        let mut y = f32::from(top_sp.y);
        let end_y = f32::from(bot_sp.y);
        while y < end_y {
            let dash_end = (y + 6.0).min(end_y);
            window.paint_quad(fill(
                Bounds::new(point(top_sp.x, px(y)), size(px(1.5), px(dash_end - y))),
                rgb(PRIMARY),
            ));
            y += 11.0;
        }

        let label = format!("Page {}", idx + 2);
        let badge_w = px(54.0);
        let badge_h = px(16.0);
        let badge = Bounds::new(
            point(top_sp.x - badge_w * 0.5, top_sp.y - badge_h - px(4.0)),
            size(badge_w, badge_h),
        );
        window.paint_quad(quad(
            badge,
            Corners::all(px(3.0)),
            rgb(PRIMARY),
            Edges::all(px(0.0)),
            gpui::transparent_black(),
            BorderStyle::Solid,
        ));
        paint_wrapped_text(
            badge,
            &label,
            UI_FONT_FAMILY,
            9.5,
            FontWeight::SEMIBOLD,
            color_paper(),
            TextAlign::Center,
            window,
            cx,
        );
    }
}

/// Paint Visio Off-Page Connector pentagons (`A` + `p. N`) and connecting arrows on a single page.
pub(super) fn paint_off_page_connectors(
    viewport: Bounds<Pixels>,
    camera: Camera,
    layout: &ComputedLayout,
    connectors: &[OffPageConnector],
    window: &mut Window,
    cx: &mut App,
) {
    if connectors.is_empty() {
        return;
    }
    let badge_w = 24.0_f64;
    let badge_h = 26.0_f64;
    let body_h = 18.0_f64;
    let stub = 24.0_f64;
    let mut slot_counts: std::collections::HashMap<(String, u8), usize> =
        std::collections::HashMap::new();

    for opc in connectors {
        let Some(rect) = layout.step_rect(&opc.local_step_id) else {
            continue;
        };
        let is_right = match opc.direction {
            OffPageDirection::Outgoing => opc.is_forward,
            OffPageDirection::Incoming => !opc.is_forward,
        };
        let side = if is_right { Side::Right } else { Side::Left };
        let occ = slot_counts
            .entry((opc.local_step_id.clone(), u8::from(is_right)))
            .or_insert(0);
        let stack_dy = (*occ as f64) * (badge_h + 12.0);
        *occ += 1;

        let anchor = end_point_rect(rect, side);
        let cy = anchor.y + stack_dy;
        let bx = if is_right {
            rect.right() + stub
        } else {
            (rect.x - stub - badge_w).max(
                layout
                    .frame
                    .lanes
                    .first()
                    .map_or(4.0, |l| l.header.right() + 4.0),
            )
        };
        let by = cy - badge_h / 2.0;

        let badge_port = if is_right {
            Point::new(bx, cy)
        } else {
            Point::new(bx + badge_w, cy)
        };
        let (start, end) = match opc.direction {
            OffPageDirection::Outgoing => (anchor, badge_port),
            OffPageDirection::Incoming => (badge_port, anchor),
        };

        // Connecting stub line
        let mid_x = f64::midpoint(start.x, end.x);
        let pts = if (start.y - end.y).abs() < 0.5 {
            vec![start, end]
        } else {
            vec![
                start,
                Point::new(mid_x, start.y),
                Point::new(mid_x, end.y),
                end,
            ]
        };
        let stroke_w = (1.5 * camera.zoom as f32).max(1.0);
        let mut pb = PathBuilder::stroke(px(stroke_w));
        for (i, &pt) in pts.iter().enumerate() {
            let sp = to_screen(viewport, camera, pt);
            if i == 0 {
                pb.move_to(sp);
            } else {
                pb.line_to(sp);
            }
        }
        if let Ok(built) = pb.build() {
            window.paint_path(built, color_ink());
        }

        // Home-plate pentagon outline + fill
        let pent = [
            Point::new(bx, by),
            Point::new(bx + badge_w, by),
            Point::new(bx + badge_w, by + body_h),
            Point::new(bx + badge_w / 2.0, by + badge_h),
            Point::new(bx, by + body_h),
        ];
        let mut fill_pb = PathBuilder::fill();
        let mut stroke_pb = PathBuilder::stroke(px(stroke_w));
        for (i, &pt) in pent.iter().enumerate() {
            let sp = to_screen(viewport, camera, pt);
            if i == 0 {
                fill_pb.move_to(sp);
                stroke_pb.move_to(sp);
            } else {
                fill_pb.line_to(sp);
                stroke_pb.line_to(sp);
            }
        }
        fill_pb.close();
        stroke_pb.close();
        if let Ok(built) = fill_pb.build() {
            window.paint_path(built, color_paper());
        }
        if let Ok(built) = stroke_pb.build() {
            window.paint_path(built, color_ink());
        }

        // Tag letter inside pentagon
        let tag_rect = super::rect_to_screen(viewport, camera, Rect::new(bx, by, badge_w, body_h));
        paint_wrapped_text(
            tag_rect,
            &opc.tag,
            UI_FONT_FAMILY,
            (10.0 * camera.zoom as f32).clamp(6.0, 14.0),
            FontWeight::BOLD,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );

        // Remote page caption underneath (`p. 2` / `p. 1`)
        let cap_rect = super::rect_to_screen(
            viewport,
            camera,
            Rect::new(bx - 6.0, by + badge_h + 2.0, badge_w + 12.0, 12.0),
        );
        paint_wrapped_text(
            cap_rect,
            &format!("p. {}", opc.remote_page),
            UI_FONT_FAMILY,
            (8.5 * camera.zoom as f32).clamp(5.0, 12.0),
            FontWeight::MEDIUM,
            rgb(MUTED_FOREGROUND).into(),
            TextAlign::Center,
            window,
            cx,
        );
    }
}
