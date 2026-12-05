//! Step shape, document overlay, resize handles, ports, and `AutoConnect` painting.

use flow_core::style::{
    DOCUMENT_FONT_SIZE, FONT, NUMBER_FONT_SIZE, STEP_FONT_SIZE, STROKE, SUBPROCESS_BAR,
    TEXT_SPACING,
};
use flow_core::{
    End, Flow, Point, Rect, Side, Step, StepKind, document_box, end_point, number_box, shows_number,
};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, FontWeight, Hsla, PathBuilder, Pixels, TextAlign,
    Window, point, px, quad, rgb, size,
};

use super::{
    color_accent, color_danger, color_ink, color_muted_border, color_paper, paint_wrapped_text,
    rect_to_screen, to_screen,
};
use crate::camera::Camera;
use crate::canvas_geom::{
    AutoConnectGeometry, ResizeHandle, autoconnect_geometry, autoconnect_menu_items,
    is_side_occupied,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct StepPaintFlags {
    pub selected: bool,
    pub editing: bool,
    pub is_target: bool,
    pub show_ports: bool,
}

pub(super) fn paint_step(
    viewport: Bounds<Pixels>,
    camera: Camera,
    step: &Step,
    flags: StepPaintFlags,
    window: &mut Window,
    cx: &mut App,
) {
    let StepPaintFlags {
        selected,
        editing,
        is_target,
        show_ports,
    } = flags;
    let stroke_w = if selected { STROKE + 0.5 } else { STROKE };
    let border_color = if selected {
        color_accent()
    } else {
        color_ink()
    };
    paint_shape_outline(
        viewport,
        camera,
        step.rect(),
        step.kind,
        color_paper(),
        border_color,
        stroke_w,
        window,
    );

    // Red AutoConnect target highlight box (Rule D3)
    if is_target {
        let pad = 5.0;
        let highlight = Rect::new(
            step.x - pad,
            step.y - pad,
            step.width + pad * 2.0,
            step.height + pad * 2.0,
        );
        let bounds = rect_to_screen(viewport, camera, highlight);
        window.paint_quad(quad(
            bounds,
            Corners::all(px(2.0)),
            gpui::transparent_black(),
            Edges::all(px((2.0 * camera.zoom).max(1.5) as f32)),
            color_danger(),
            BorderStyle::Solid,
        ));
    }

    // Step text (hidden while inline Textarea editor is open)
    if !editing && !step.text.is_empty() {
        let inset_rect = match step.kind {
            StepKind::Decision => Rect::new(
                step.x + step.width * 0.16,
                step.y + step.height * 0.18,
                step.width * 0.68,
                step.height * 0.64,
            ),
            StepKind::Subprocess => Rect::new(
                step.x + step.width * SUBPROCESS_BAR + 3.0,
                step.y + 3.0,
                step.width * (1.0 - 2.0 * SUBPROCESS_BAR) - 6.0,
                step.height - 6.0,
            ),
            _ => Rect::new(
                step.x + TEXT_SPACING + 2.0,
                step.y + 3.0,
                step.width - (TEXT_SPACING + 2.0) * 2.0,
                step.height - 6.0,
            ),
        };
        let text_bounds = rect_to_screen(viewport, camera, inset_rect);
        paint_wrapped_text(
            text_bounds,
            &step.text,
            FONT,
            (STEP_FONT_SIZE * camera.zoom) as f32,
            FontWeight::NORMAL,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Top-left number box (Process steps only, Rule B2)
    if shows_number(step) {
        let nb = number_box(step);
        let nb_bounds = rect_to_screen(viewport, camera, nb);
        window.paint_quad(quad(
            nb_bounds,
            Corners::all(px(0.0)),
            color_paper(),
            Edges::all(px((STROKE * camera.zoom).max(1.0) as f32)),
            color_ink(),
            BorderStyle::Solid,
        ));
        if !step.number.is_empty() {
            paint_wrapped_text(
                nb_bounds,
                &step.number,
                FONT,
                (NUMBER_FONT_SIZE * camera.zoom) as f32,
                FontWeight::BOLD,
                color_ink(),
                TextAlign::Center,
                window,
                cx,
            );
        }
    }

    // Document overlay (88 x 50 wavy-bottom sheet at bottom-right; disallowed on Start/End)
    if step.kind.allows_document()
        && let Some(ref doc_text) = step.document
    {
        let doc = document_box(step);
        paint_document_shape(viewport, camera, doc, window);
        let text_rect = Rect::new(
            doc.x + TEXT_SPACING,
            doc.y + 2.0,
            doc.width - TEXT_SPACING * 2.0,
            doc.height - 11.0,
        );
        paint_wrapped_text(
            rect_to_screen(viewport, camera, text_rect),
            doc_text,
            FONT,
            (DOCUMENT_FONT_SIZE * camera.zoom) as f32,
            FontWeight::NORMAL,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Small pin indicator at top-right when pinned (Rule B7)
    if step.pinned {
        let pin_pos = to_screen(viewport, camera, Point::new(step.x + step.width, step.y));
        let r = px(3.5);
        window.paint_quad(quad(
            Bounds::new(point(pin_pos.x - r, pin_pos.y - r), size(r * 2.0, r * 2.0)),
            Corners::all(r),
            color_accent(),
            Edges::all(px(1.0)),
            color_paper(),
            BorderStyle::Solid,
        ));
    }

    // 4 midpoint connection dots when hovered or connecting (Rule C1)
    if show_ports && !editing {
        for side in Side::ALL {
            let pt = end_point(
                step,
                &End {
                    step: step.id.clone(),
                    side,
                    at: 0.5,
                },
            );
            let sp = to_screen(viewport, camera, pt);
            let r = px(4.0);
            window.paint_quad(quad(
                Bounds::new(point(sp.x - r, sp.y - r), size(r * 2.0, r * 2.0)),
                Corners::all(r),
                color_paper(),
                Edges::all(px(1.5)),
                color_accent(),
                BorderStyle::Solid,
            ));
        }
    }

    // 8 resize handles on selected step (Rule B6)
    if selected && !editing {
        let rect = step.rect();
        for handle in ResizeHandle::ALL {
            let pos = to_screen(viewport, camera, handle.position(rect));
            let hs = px(4.0);
            window.paint_quad(quad(
                Bounds::new(point(pos.x - hs, pos.y - hs), size(hs * 2.0, hs * 2.0)),
                Corners::all(px(1.0)),
                color_paper(),
                Edges::all(px(1.5)),
                color_accent(),
                BorderStyle::Solid,
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_shape_outline(
    viewport: Bounds<Pixels>,
    camera: Camera,
    rect: Rect,
    kind: StepKind,
    fill_color: Hsla,
    stroke_color: Hsla,
    stroke_world: f64,
    window: &mut Window,
) {
    let bounds = rect_to_screen(viewport, camera, rect);
    let x = bounds.origin.x;
    let y = bounds.origin.y;
    let w = bounds.size.width;
    let h = bounds.size.height;
    let sw = px((stroke_world * camera.zoom).max(1.0) as f32);

    match kind {
        StepKind::Process => {
            window.paint_quad(quad(
                bounds,
                Corners::all(px(0.0)),
                fill_color,
                Edges::all(sw),
                stroke_color,
                BorderStyle::Solid,
            ));
        }
        StepKind::Subprocess => {
            window.paint_quad(quad(
                bounds,
                Corners::all(px(0.0)),
                fill_color,
                Edges::all(sw),
                stroke_color,
                BorderStyle::Solid,
            ));
            let bar = px(f32::from(w) * SUBPROCESS_BAR as f32);
            let mut pb = PathBuilder::stroke(sw);
            pb.move_to(point(x + bar, y));
            pb.line_to(point(x + bar, y + h));
            pb.move_to(point(x + w - bar, y));
            pb.line_to(point(x + w - bar, y + h));
            if let Ok(path) = pb.build() {
                window.paint_path(path, stroke_color);
            }
        }
        StepKind::Decision => {
            let pts = [
                point(x + w * 0.5, y),
                point(x + w, y + h * 0.5),
                point(x + w * 0.5, y + h),
                point(x, y + h * 0.5),
            ];
            let mut fill_pb = PathBuilder::fill();
            fill_pb.add_polygon(&pts, true);
            if let Ok(path) = fill_pb.build() {
                window.paint_path(path, fill_color);
            }
            let mut stroke_pb = PathBuilder::stroke(sw);
            stroke_pb.add_polygon(&pts, true);
            if let Ok(path) = stroke_pb.build() {
                window.paint_path(path, stroke_color);
            }
        }
        StepKind::Start | StepKind::End => {
            let radius = (h * 0.5).min(w * 0.5);
            let build_pill = |mut pb: PathBuilder| -> Option<gpui::Path> {
                pb.move_to(point(x + radius, y));
                pb.line_to(point(x + w - radius, y));
                pb.arc_to(
                    point(radius, radius),
                    px(0.0),
                    false,
                    true,
                    point(x + w - radius, y + h),
                );
                pb.line_to(point(x + radius, y + h));
                pb.arc_to(
                    point(radius, radius),
                    px(0.0),
                    false,
                    true,
                    point(x + radius, y),
                );
                pb.close();
                pb.build().ok()
            };
            if let Some(path) = build_pill(PathBuilder::fill()) {
                window.paint_path(path, fill_color);
            }
            if let Some(path) = build_pill(PathBuilder::stroke(sw)) {
                window.paint_path(path, stroke_color);
            }
        }
    }
}

fn paint_document_shape(viewport: Bounds<Pixels>, camera: Camera, doc: Rect, window: &mut Window) {
    let bounds = rect_to_screen(viewport, camera, doc);
    let x = bounds.origin.x;
    let y = bounds.origin.y;
    let w = bounds.size.width;
    let h = bounds.size.height;
    let base = y + h * 0.85;
    let bulge = h * 0.12;
    let sw = px((STROKE * camera.zoom).max(1.0) as f32);

    let build_doc = |mut pb: PathBuilder| -> Option<gpui::Path> {
        pb.move_to(point(x, y));
        pb.line_to(point(x + w, y));
        pb.line_to(point(x + w, base));
        pb.curve_to(
            point(x + w * 0.5, base),
            point(x + w * 0.75, base - bulge * 2.0),
        );
        pb.curve_to(point(x, base), point(x + w * 0.25, base + bulge * 2.0));
        pb.close();
        pb.build().ok()
    };

    if let Some(path) = build_doc(PathBuilder::fill()) {
        window.paint_path(path, color_paper());
    }
    if let Some(path) = build_doc(PathBuilder::stroke(sw)) {
        window.paint_path(path, color_ink());
    }
}

/// Paint Visio `AutoConnect` hover arrows around `step` on available sides, plus the 4-shape mini menu on `active_side`.
pub(super) fn paint_autoconnect(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    step: &Step,
    active_side: Option<Side>,
    window: &mut Window,
) {
    for side in Side::ALL {
        if is_side_occupied(flow, &step.id, side) {
            continue;
        }
        let geom = autoconnect_geometry(step, side, camera.zoom);
        let arrow_bounds = rect_to_screen(viewport, camera, geom.arrow_rect);
        let x = arrow_bounds.origin.x;
        let y = arrow_bounds.origin.y;
        let w = arrow_bounds.size.width;
        let h = arrow_bounds.size.height;

        let tri = match side {
            Side::Right => [
                point(x + w * 0.2, y + h * 0.15),
                point(x + w * 0.85, y + h * 0.5),
                point(x + w * 0.2, y + h * 0.85),
            ],
            Side::Left => [
                point(x + w * 0.8, y + h * 0.15),
                point(x + w * 0.15, y + h * 0.5),
                point(x + w * 0.8, y + h * 0.85),
            ],
            Side::Bottom => [
                point(x + w * 0.15, y + h * 0.2),
                point(x + w * 0.85, y + h * 0.2),
                point(x + w * 0.5, y + h * 0.85),
            ],
            Side::Top => [
                point(x + w * 0.15, y + h * 0.8),
                point(x + w * 0.85, y + h * 0.8),
                point(x + w * 0.5, y + h * 0.15),
            ],
        };

        let mut pb = PathBuilder::fill();
        pb.add_polygon(&tri, true);
        if let Ok(path) = pb.build() {
            let color = if active_side == Some(side) {
                rgb(0x1D4ED8).into()
            } else {
                color_accent()
            };
            window.paint_path(path, color);
        }

        if active_side == Some(side) {
            paint_autoconnect_menu(viewport, camera, geom, window);
        }
    }
}

fn paint_autoconnect_menu(
    viewport: Bounds<Pixels>,
    camera: Camera,
    geom: AutoConnectGeometry,
    window: &mut Window,
) {
    let menu_bounds = rect_to_screen(viewport, camera, geom.menu_rect);
    window.paint_quad(quad(
        menu_bounds,
        Corners::all(px(6.0)),
        color_paper(),
        Edges::all(px(1.0)),
        color_muted_border(),
        BorderStyle::Solid,
    ));

    for (kind, item_world) in autoconnect_menu_items(geom, camera.zoom) {
        let item_bounds = rect_to_screen(viewport, camera, item_world);
        let pad = px(4.0);
        let icon_rect = Bounds::new(
            point(item_bounds.origin.x + pad, item_bounds.origin.y + pad),
            size(
                (item_bounds.size.width - pad * 2.0).max(px(4.0)),
                (item_bounds.size.height - pad * 2.0).max(px(4.0)),
            ),
        );
        paint_mini_shape_icon(icon_rect, kind, window);
    }
}

fn paint_mini_shape_icon(bounds: Bounds<Pixels>, kind: StepKind, window: &mut Window) {
    let x = bounds.origin.x;
    let y = bounds.origin.y;
    let w = bounds.size.width;
    let h = bounds.size.height;
    let sw = px(1.4);

    match kind {
        StepKind::Process => {
            let box_rect = Bounds::new(point(x, y + h * 0.18), size(w, h * 0.64));
            window.paint_quad(quad(
                box_rect,
                Corners::all(px(0.0)),
                color_paper(),
                Edges::all(sw),
                color_ink(),
                BorderStyle::Solid,
            ));
        }
        StepKind::Decision => {
            let pts = [
                point(x + w * 0.5, y),
                point(x + w, y + h * 0.5),
                point(x + w * 0.5, y + h),
                point(x, y + h * 0.5),
            ];
            let mut pb = PathBuilder::stroke(sw);
            pb.add_polygon(&pts, true);
            if let Ok(path) = pb.build() {
                window.paint_path(path, color_ink());
            }
        }
        StepKind::Subprocess => {
            let box_rect = Bounds::new(point(x, y + h * 0.18), size(w, h * 0.64));
            window.paint_quad(quad(
                box_rect,
                Corners::all(px(0.0)),
                color_paper(),
                Edges::all(sw),
                color_ink(),
                BorderStyle::Solid,
            ));
            let bar = w * 0.18;
            let mut pb = PathBuilder::stroke(sw);
            pb.move_to(point(x + bar, box_rect.origin.y));
            pb.line_to(point(x + bar, box_rect.origin.y + box_rect.size.height));
            pb.move_to(point(x + w - bar, box_rect.origin.y));
            pb.line_to(point(x + w - bar, box_rect.origin.y + box_rect.size.height));
            if let Ok(path) = pb.build() {
                window.paint_path(path, color_ink());
            }
        }
        StepKind::Start | StepKind::End => {
            let pill_h = h * 0.55;
            let pill_y = y + (h - pill_h) * 0.5;
            let radius = pill_h * 0.5;
            let mut pb = PathBuilder::stroke(sw);
            pb.move_to(point(x + radius, pill_y));
            pb.line_to(point(x + w - radius, pill_y));
            pb.arc_to(
                point(radius, radius),
                px(0.0),
                false,
                true,
                point(x + w - radius, pill_y + pill_h),
            );
            pb.line_to(point(x + radius, pill_y + pill_h));
            pb.arc_to(
                point(radius, radius),
                px(0.0),
                false,
                true,
                point(x + radius, pill_y),
            );
            pb.close();
            if let Ok(path) = pb.build() {
                window.paint_path(path, color_ink());
            }
        }
    }
}
