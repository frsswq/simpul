//! Multi-page print split guides (dashed column break lines in `All` view) and Visio
//! Off-Page Connector pentagon badges in single-page print preview mode.

use flow_core::{
    ARROW_SIZE, ComputedLayout, FONT, Flow, LINE_FONT_SIZE, OffPageConnector, Point, Rect,
    SOP_TEMPLATE, STROKE, StepKind, compute_opc_layouts, opc_gutters as core_opc_gutters,
};
use rune::{Align, Path};

use super::{
    CanvasOut, LocalRect, color_accent, color_accent_soft, color_frame_line, color_ink,
    color_muted_border, color_paper, minimap_transform, rect_to_screen, to_screen,
};
use crate::camera::Camera;
use crate::theme::{
    MUTED_FOREGROUND, PRIMARY, UI_FONT_FAMILY, WEIGHT_BOLD, WEIGHT_MEDIUM, WEIGHT_NORMAL,
    WEIGHT_SEMIBOLD, rgb, rgba,
};

/// Paint vertical dashed print page-break lines and page number pills in `All` view.
pub(super) fn paint_page_breaks(
    camera: Camera,
    layout: &ComputedLayout,
    break_cols: &[u16],
    out: &mut CanvasOut,
) {
    if break_cols.is_empty() || layout.lanes.is_empty() {
        return;
    }
    let (Some(first_lane), Some(last_lane)) = (layout.lanes.first(), layout.lanes.last()) else {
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

        let top_sp = to_screen(camera, Point::new(seam_x, top_y));
        let bot_sp = to_screen(camera, Point::new(seam_x, bot_y));
        let dash_path = Path::new().move_to(top_sp).line_to(bot_sp);
        out.stroke_path_dashed(&dash_path, 1.5, &[6.0, 5.0], rgb(PRIMARY));

        let label = format!("Page {}", idx + 2);
        let badge_w = 54.0_f32;
        let badge_h = 16.0_f32;
        let badge = LocalRect::new(
            top_sp[0] - badge_w * 0.5,
            top_sp[1] - badge_h - 4.0,
            badge_w,
            badge_h,
        );
        out.fill_rounded_rect(badge, 3.0, rgb(PRIMARY));
        out.push_text(
            badge,
            &label,
            UI_FONT_FAMILY,
            9.5,
            WEIGHT_SEMIBOLD,
            color_paper(),
            Align::Center,
        );
    }
}

/// Return `(left_gutter, right_gutter)` world-pixel expansion required by Off-Page Connectors.
pub(super) fn opc_gutters(connectors: &[OffPageConnector]) -> (f64, f64) {
    core_opc_gutters(connectors)
}

/// Paint ISO 5807 / Visio Off-Page Reference pentagons (`A` + `p. N`), straight horizontal
/// connectors, arrowheads, and labels on a single split page.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_off_page_connectors(
    camera: Camera,
    flow: &Flow,
    frame_width: f64,
    left_gutter: f64,
    layout: &ComputedLayout,
    connectors: &[OffPageConnector],
    out: &mut CanvasOut,
) {
    let badges = compute_opc_layouts(flow, layout, connectors, frame_width, left_gutter);
    if badges.is_empty() {
        return;
    }
    let stroke_w = ((STROKE * camera.zoom).max(1.2)) as f32;

    for badge in &badges {
        if badge.connector_path.len() >= 2 {
            let mut pb = Path::new();
            for (i, &pt) in badge.connector_path.iter().enumerate() {
                let sp = to_screen(camera, pt);
                if i == 0 {
                    pb = pb.move_to(sp);
                } else {
                    pb = pb.line_to(sp);
                }
            }
            out.stroke_path(&pb, stroke_w, color_ink());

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
                    let arrow_pb = Path::new()
                        .move_to(to_screen(camera, left_wing))
                        .line_to(to_screen(camera, tip_world))
                        .line_to(to_screen(camera, right_wing));
                    out.stroke_path(&arrow_pb, stroke_w, color_ink());
                }
            }

            if let Some(ref lbl) = badge.line_label
                && !lbl.trim().is_empty()
            {
                let lbl_rect = rect_to_screen(
                    camera,
                    Rect::new(
                        badge.label_center.x - 36.0,
                        badge.label_center.y - 7.0,
                        72.0,
                        14.0,
                    ),
                );
                out.push_text(
                    lbl_rect,
                    lbl,
                    FONT,
                    (LINE_FONT_SIZE * camera.zoom).clamp(6.0, 14.0) as f32,
                    WEIGHT_NORMAL,
                    color_ink(),
                    Align::Center,
                );
            }
        }

        let mut pent = Path::new();
        for (i, &pt) in badge.pentagon.iter().enumerate() {
            let sp = to_screen(camera, pt);
            if i == 0 {
                pent = pent.move_to(sp);
            } else {
                pent = pent.line_to(sp);
            }
        }
        pent = pent.close();
        out.fill_path(&pent, color_paper());
        out.stroke_path(&pent, stroke_w, color_ink());

        let tag_rect = rect_to_screen(
            camera,
            Rect::new(
                badge.tag_center.x - 12.0,
                badge.tag_center.y - 8.0,
                24.0,
                16.0,
            ),
        );
        out.push_text(
            tag_rect,
            &badge.tag,
            UI_FONT_FAMILY,
            (10.0 * camera.zoom as f32).clamp(6.0, 14.0),
            WEIGHT_BOLD,
            color_ink(),
            Align::Center,
        );

        let cap_rect = rect_to_screen(
            camera,
            Rect::new(
                badge.page_ref_center.x - 22.0,
                badge.page_ref_center.y - 6.0,
                44.0,
                12.0,
            ),
        );
        out.push_text(
            cap_rect,
            &badge.page_ref,
            UI_FONT_FAMILY,
            (8.5 * camera.zoom as f32).clamp(5.0, 12.0),
            WEIGHT_MEDIUM,
            rgb(MUTED_FOREGROUND),
            Align::Center,
        );
    }
}

pub(super) fn paint_minimap(
    viewport_w: f32,
    viewport_h: f32,
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    out: &mut CanvasOut,
) {
    let frame = &layout.frame;
    let tf = minimap_transform(viewport_w, viewport_h, frame);
    out.fill_stroke_rounded_rect(tf.bounds, 8.0, rgba(0xFFFFFFEE), 1.0, color_muted_border());

    let f_tl = tf.world_to_screen(Point::ZERO);
    let f_br = tf.world_to_screen(Point::new(frame.width, frame.height));
    out.fill_stroke_rect(
        LocalRect::new(
            f_tl[0],
            f_tl[1],
            (f_br[0] - f_tl[0]).max(1.0),
            (f_br[1] - f_tl[1]).max(1.0),
        ),
        color_paper(),
        1.0,
        color_frame_line(),
    );

    let spec = SOP_TEMPLATE.frame;
    let sep_x = tf.world_to_screen(Point::new(spec.lane_header_width, 0.0))[0];
    let sep_top = tf.world_to_screen(Point::new(0.0, frame.title.bottom()))[1];
    out.line([sep_x, sep_top], [sep_x, f_br[1]], 1.0, color_frame_line());
    for lane in &frame.lanes {
        let ly = tf.world_to_screen(Point::new(0.0, lane.rect.y))[1];
        out.line([f_tl[0], ly], [f_br[0], ly], 1.0, color_frame_line());
    }

    for path in &layout.line_paths {
        if path.len() < 2 {
            continue;
        }
        let mut pb = Path::new();
        for (i, &pt) in path.iter().enumerate() {
            let sp = tf.world_to_screen(pt);
            if i == 0 {
                pb = pb.move_to(sp);
            } else {
                pb = pb.line_to(sp);
            }
        }
        out.stroke_path(&pb, 1.0, rgb(0x94A3B8));
    }

    for step in &flow.steps {
        if let Some(rect) = layout.step_rect(&step.id) {
            let tl = tf.world_to_screen(Point::new(rect.x, rect.y));
            let br = tf.world_to_screen(Point::new(rect.right(), rect.bottom()));
            let fill = match step.kind {
                StepKind::Decision => rgb(0xFEF3C7),
                StepKind::Start | StepKind::End => rgb(0xDCFCE7),
                _ => rgb(0xDBEAFE),
            };
            out.fill_stroke_rect(
                LocalRect::new(
                    tl[0],
                    tl[1],
                    (br[0] - tl[0]).max(2.0),
                    (br[1] - tl[1]).max(2.0),
                ),
                fill,
                0.75,
                rgb(0x475569),
            );
        }
    }

    let vp_tl_world = camera.local_to_world(Point::ZERO);
    let vp_br_world =
        camera.local_to_world(Point::new(f64::from(viewport_w), f64::from(viewport_h)));
    let vp_tl = tf.world_to_screen(vp_tl_world);
    let vp_br = tf.world_to_screen(vp_br_world);
    let min_x = tf.bounds.x + 2.0;
    let min_y = tf.bounds.y + 2.0;
    let max_x = tf.bounds.x + tf.bounds.w - 2.0;
    let max_y = tf.bounds.y + tf.bounds.h - 2.0;
    let rx0 = vp_tl[0].clamp(min_x, max_x);
    let ry0 = vp_tl[1].clamp(min_y, max_y);
    let rx1 = vp_br[0].clamp(min_x, max_x);
    let ry1 = vp_br[1].clamp(min_y, max_y);
    if rx1 - rx0 > 2.0 && ry1 - ry0 > 2.0 {
        out.fill_stroke_rounded_rect(
            LocalRect::new(rx0, ry0, rx1 - rx0, ry1 - ry0),
            2.0,
            color_accent_soft(),
            1.5,
            color_accent(),
        );
    }
}
