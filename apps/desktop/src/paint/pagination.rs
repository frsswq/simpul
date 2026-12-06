//! Multi-page print split guides (dashed column break lines in `All` view) and Visio
//! Off-Page Connector pentagon badges in single-page print preview mode.

use flow_core::style::{ARROW_SIZE, FONT, LINE_FONT_SIZE, STROKE};
use flow_core::{
    ComputedLayout, Flow, OffPageConnector, Point, Rect, compute_opc_layouts,
    opc_gutters as core_opc_gutters,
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

/// Return `(left_gutter, right_gutter)` world-pixel expansion required by Off-Page Connectors.
pub(super) fn opc_gutters(connectors: &[OffPageConnector]) -> (f64, f64) {
    core_opc_gutters(connectors)
}

/// Paint ISO 5807 / Visio Off-Page Reference downward home-plate pentagons (`A` + `p. N`),
/// straight horizontal connectors, arrowheads, and labels on a single split page.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_off_page_connectors(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    frame_width: f64,
    left_gutter: f64,
    layout: &ComputedLayout,
    connectors: &[OffPageConnector],
    window: &mut Window,
    cx: &mut App,
) {
    let badges = compute_opc_layouts(flow, layout, connectors, frame_width, left_gutter);
    if badges.is_empty() {
        return;
    }
    let stroke_w = px(((STROKE * camera.zoom).max(1.2)) as f32);

    for badge in &badges {
        if badge.connector_path.len() >= 2 {
            let mut pb = PathBuilder::stroke(stroke_w);
            for (i, &pt) in badge.connector_path.iter().enumerate() {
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

            if let (Some(&prev_world), Some(&tip_world)) = (
                badge.connector_path.get(badge.connector_path.len() - 2),
                badge.connector_path.last(),
            ) {
                let vx = tip_world.x - prev_world.x;
                let vy = tip_world.y - prev_world.y;
                let len = vx.hypot(vy);
                if len > 1e-3 {
                    let ux = vx / len;
                    let uy = vy / len;
                    let px_perp = -uy;
                    let py_perp = ux;
                    let wing = ARROW_SIZE * 0.45;
                    let left_wing = Point::new(
                        tip_world.x - ux * ARROW_SIZE + px_perp * wing,
                        tip_world.y - uy * ARROW_SIZE + py_perp * wing,
                    );
                    let right_wing = Point::new(
                        tip_world.x - ux * ARROW_SIZE - px_perp * wing,
                        tip_world.y - uy * ARROW_SIZE - py_perp * wing,
                    );
                    let mut arrow_pb = PathBuilder::stroke(stroke_w);
                    arrow_pb.move_to(to_screen(viewport, camera, left_wing));
                    arrow_pb.line_to(to_screen(viewport, camera, tip_world));
                    arrow_pb.line_to(to_screen(viewport, camera, right_wing));
                    if let Ok(built) = arrow_pb.build() {
                        window.paint_path(built, color_ink());
                    }
                }
            }

            if let Some(ref lbl) = badge.line_label
                && !lbl.trim().is_empty()
            {
                let lbl_rect = super::rect_to_screen(
                    viewport,
                    camera,
                    Rect::new(
                        badge.label_center.x - 36.0,
                        badge.label_center.y - 7.0,
                        72.0,
                        14.0,
                    ),
                );
                paint_wrapped_text(
                    lbl_rect,
                    lbl,
                    FONT,
                    (LINE_FONT_SIZE * camera.zoom).clamp(6.0, 14.0) as f32,
                    FontWeight::NORMAL,
                    color_ink(),
                    TextAlign::Center,
                    window,
                    cx,
                );
            }
        }

        // Horizontal flow-direction Off-Page Reference pentagon (`[A>` forward, `<B]` return)
        let mut fill_pb = PathBuilder::fill();
        let mut stroke_pb = PathBuilder::stroke(stroke_w);
        for (i, &pt) in badge.pentagon.iter().enumerate() {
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

        // Tag letter inside horizontal pentagon body
        let tag_rect = super::rect_to_screen(
            viewport,
            camera,
            Rect::new(
                badge.tag_center.x - 12.0,
                badge.tag_center.y - 8.0,
                24.0,
                16.0,
            ),
        );
        paint_wrapped_text(
            tag_rect,
            &badge.tag,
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
            Rect::new(
                badge.page_ref_center.x - 22.0,
                badge.page_ref_center.y - 6.0,
                44.0,
                12.0,
            ),
        );
        paint_wrapped_text(
            cap_rect,
            &badge.page_ref,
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
