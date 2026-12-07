//! Step shape, document overlay, resize handles, ports, and `AutoConnect` painting.

use flow_core::{
    ComputedLayout, DOCUMENT_FONT_SIZE, DocumentStyle, FONT, Flow, NUMBER_FONT_SIZE, Rect, STROKE,
    SUBPROCESS_BAR, Side, Step, StepKind, TEXT_SPACING, anchor_permille_to_frac, document_box_rect,
    document_stack_back_rect, end_point_step_at, number_box_rect, shows_number,
    step_connection_ports,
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
    AutoConnectGeometry, autoconnect_geometry, autoconnect_menu_items, has_adjacent_lane,
    is_side_occupied, step_span_handle_rects,
};
use crate::theme::{MUTED_FOREGROUND, UI_FONT_FAMILY};

/// Which connection points of a step are visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PortDisplay {
    /// No glue points (the default outside connector drags).
    Hidden,
    /// Every glue point, while a connector is being drawn and the step is a possible target,
    /// with an optional actively snapped static glue point highlighted in red.
    All {
        snapped: Option<(Side, Option<u16>)>,
    },
    /// Only the glue point under the idle pointer.
    One { side: Side, anchor: Option<u16> },
}

#[derive(Debug, Clone, Copy)]
pub(super) struct StepPaintFlags {
    pub selected: bool,
    pub document_selected: bool,
    pub editing: bool,
    pub editing_document: bool,
    pub is_target: bool,
    pub ports: PortDisplay,
    pub show_span_handles: bool,
}

pub(super) fn paint_step(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    step: &Step,
    rect: Rect,
    flags: StepPaintFlags,
    window: &mut Window,
    cx: &mut App,
) {
    let StepPaintFlags {
        selected,
        document_selected,
        editing,
        editing_document,
        is_target,
        ports,
        show_span_handles,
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
        rect,
        step.kind,
        color_paper(),
        border_color,
        stroke_w,
        window,
    );

    // Red AutoConnect / Connect target highlight box
    if is_target {
        let pad = 5.0;
        let highlight = Rect::new(
            rect.x - pad,
            rect.y - pad,
            rect.width + pad * 2.0,
            rect.height + pad * 2.0,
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
                rect.x + rect.width * 0.16,
                rect.y + rect.height * 0.18,
                rect.width * 0.68,
                rect.height * 0.64,
            ),
            StepKind::Subprocess => Rect::new(
                rect.x + rect.width * SUBPROCESS_BAR + 3.0,
                rect.y + 3.0,
                rect.width * (1.0 - 2.0 * SUBPROCESS_BAR) - 6.0,
                rect.height - 6.0,
            ),
            _ => Rect::new(
                rect.x + TEXT_SPACING + 2.0,
                rect.y + 3.0,
                rect.width - (TEXT_SPACING + 2.0) * 2.0,
                rect.height - 6.0,
            ),
        };
        let text_bounds = rect_to_screen(viewport, camera, inset_rect);
        let weight = if step.effective_bold() {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        paint_wrapped_text(
            text_bounds,
            &step.text,
            step.effective_font(),
            (step.effective_font_size() * camera.zoom) as f32,
            weight,
            color_ink(),
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Top-left number box
    if shows_number(step) {
        let nb = number_box_rect(rect);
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

    // Document overlay (auto-sized wavy-bottom sheet at bottom-right; single or stacked multiple)
    if step.kind.allows_document()
        && let Some(ref doc_text) = step.document
    {
        let doc_stroke = if document_selected {
            STROKE + 0.5
        } else {
            STROKE
        };
        let doc_border = if document_selected {
            color_accent()
        } else {
            color_ink()
        };
        let back_rect = (step.document_style == DocumentStyle::Multiple)
            .then(|| document_stack_back_rect(rect, Some(doc_text)));
        if let Some(back) = back_rect {
            paint_document_shape(viewport, camera, back, doc_border, doc_stroke, window);
        }
        let doc = document_box_rect(rect, Some(doc_text));
        paint_document_shape(viewport, camera, doc, doc_border, doc_stroke, window);
        if !editing_document {
            let text_rect = Rect::new(
                doc.x + TEXT_SPACING,
                doc.y + 2.0,
                (doc.width - TEXT_SPACING * 2.0).max(16.0),
                (doc.height * 0.84 - 4.0).max(12.0),
            );
            let align = if doc_text.contains('\n') {
                TextAlign::Left
            } else {
                TextAlign::Center
            };
            paint_wrapped_text(
                rect_to_screen(viewport, camera, text_rect),
                doc_text,
                FONT,
                (DOCUMENT_FONT_SIZE * camera.zoom) as f32,
                FontWeight::NORMAL,
                color_ink(),
                align,
                window,
                cx,
            );
        }
        if document_selected && !editing_document {
            let sel_rect = match back_rect {
                Some(back) => {
                    let min_x = doc.x.min(back.x);
                    let min_y = doc.y.min(back.y);
                    let max_x = doc.right().max(back.right());
                    let max_y = doc.bottom().max(back.bottom());
                    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
                }
                None => doc,
            };
            paint_document_selection_box(viewport, camera, sel_rect, window);
        }
    }

    // Connection points: every point during a connector drag, otherwise only the hovered one.
    if !editing {
        match ports {
            PortDisplay::Hidden => {}
            PortDisplay::All { snapped } => {
                for port in step_connection_ports(flow, layout, step) {
                    let sp = to_screen(viewport, camera, port.point);
                    let r = px(3.5);
                    window.paint_quad(quad(
                        Bounds::new(point(sp.x - r, sp.y - r), size(r * 2.0, r * 2.0)),
                        Corners::all(r),
                        color_paper(),
                        Edges::all(px(1.5)),
                        color_accent(),
                        BorderStyle::Solid,
                    ));
                }
                if let Some((side, anchor)) = snapped {
                    let world =
                        end_point_step_at(step.kind, rect, side, anchor_permille_to_frac(anchor));
                    let sp = to_screen(viewport, camera, world);
                    let outer = px(7.5);
                    window.paint_quad(quad(
                        Bounds::new(
                            point(sp.x - outer, sp.y - outer),
                            size(outer * 2.0, outer * 2.0),
                        ),
                        Corners::all(outer),
                        gpui::transparent_black(),
                        Edges::all(px(1.5)),
                        color_danger(),
                        BorderStyle::Solid,
                    ));
                    let r = px(4.5);
                    window.paint_quad(quad(
                        Bounds::new(point(sp.x - r, sp.y - r), size(r * 2.0, r * 2.0)),
                        Corners::all(r),
                        color_danger(),
                        Edges::all(px(1.5)),
                        color_paper(),
                        BorderStyle::Solid,
                    ));
                }
            }
            PortDisplay::One { side, anchor } => {
                let world =
                    end_point_step_at(step.kind, rect, side, anchor_permille_to_frac(anchor));
                let sp = to_screen(viewport, camera, world);
                let r = px(4.5);
                window.paint_quad(quad(
                    Bounds::new(point(sp.x - r, sp.y - r), size(r * 2.0, r * 2.0)),
                    Corners::all(r),
                    color_accent(),
                    Edges::all(px(1.5)),
                    color_paper(),
                    BorderStyle::Solid,
                ));
            }
        }
    }

    // Square row-span handles on the four corners of a single selected spannable step.
    if show_span_handles && !editing {
        for bottom in [false, true] {
            for grip in step_span_handle_rects(rect, bottom, camera.zoom) {
                window.paint_quad(quad(
                    rect_to_screen(viewport, camera, grip),
                    Corners::all(px(1.0)),
                    color_paper(),
                    Edges::all(px(1.0)),
                    color_accent(),
                    BorderStyle::Solid,
                ));
            }
        }
    }
}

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

fn paint_document_shape(
    viewport: Bounds<Pixels>,
    camera: Camera,
    doc: Rect,
    stroke_color: Hsla,
    stroke_world: f64,
    window: &mut Window,
) {
    let bounds = rect_to_screen(viewport, camera, doc);
    let x = bounds.origin.x;
    let y = bounds.origin.y;
    let w = bounds.size.width;
    let h = bounds.size.height;
    let base = y + h * 0.85;
    let bulge = h * 0.12;
    let sw = px((stroke_world * camera.zoom).max(1.0) as f32);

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
        window.paint_path(path, stroke_color);
    }
}

fn paint_document_selection_box(
    viewport: Bounds<Pixels>,
    camera: Camera,
    doc: Rect,
    window: &mut Window,
) {
    let raw = rect_to_screen(viewport, camera, doc);
    let pad = px(3.0);
    let bounds = Bounds::new(
        point(raw.origin.x - pad, raw.origin.y - pad),
        size(raw.size.width + pad * 2.0, raw.size.height + pad * 2.0),
    );
    window.paint_quad(quad(
        bounds,
        Corners::all(px(1.5)),
        gpui::transparent_black(),
        Edges::all(px(1.25)),
        color_accent(),
        BorderStyle::Solid,
    ));
    let half = px(2.5);
    let handle_size = size(half * 2.0, half * 2.0);
    let corners = [
        point(bounds.origin.x, bounds.origin.y),
        point(bounds.origin.x + bounds.size.width, bounds.origin.y),
        point(bounds.origin.x, bounds.origin.y + bounds.size.height),
        point(
            bounds.origin.x + bounds.size.width,
            bounds.origin.y + bounds.size.height,
        ),
    ];
    for c in corners {
        window.paint_quad(quad(
            Bounds::new(point(c.x - half, c.y - half), handle_size),
            Corners::all(px(1.0)),
            color_paper(),
            Edges::all(px(1.25)),
            color_accent(),
            BorderStyle::Solid,
        ));
    }
}

/// Paint Visio `AutoConnect` hover arrows around `step` on available sides, plus the floating
/// shape mini menu on `active_side` (including a `Same lane` row on Top/Bottom when an adjacent lane exists).
pub(super) fn paint_autoconnect(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    step: &Step,
    step_rect: Rect,
    active_side: Option<Side>,
    window: &mut Window,
    cx: &mut App,
) {
    for side in Side::ALL {
        if is_side_occupied(flow, layout, &step.id, side) {
            continue;
        }
        let two_rows = has_adjacent_lane(flow, &step.id, side);
        let geom = autoconnect_geometry(step_rect, side, two_rows, camera.zoom);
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
            paint_autoconnect_menu(viewport, camera, geom, window, cx);
        }
    }
}

fn paint_autoconnect_menu(
    viewport: Bounds<Pixels>,
    camera: Camera,
    geom: AutoConnectGeometry,
    window: &mut Window,
    cx: &mut App,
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

    if geom.has_same_lane_row {
        let inv = (1.0 / camera.zoom).clamp(0.4, 2.5);
        let pad = 4.0 * inv;
        let label_h = 13.0 * inv;
        let item_size = 26.0 * inv;
        let row_gap = 4.0 * inv;
        let adj_label = if geom.side == Side::Top {
            "Prev lane"
        } else {
            "Next lane"
        };
        let label_font = (9.5_f64).clamp(8.0, 11.0) as f32;
        let top_label_rect = Rect::new(
            geom.menu_rect.x + pad,
            geom.menu_rect.y + pad,
            geom.menu_rect.width - pad * 2.0,
            label_h,
        );
        paint_wrapped_text(
            rect_to_screen(viewport, camera, top_label_rect),
            adj_label,
            UI_FONT_FAMILY,
            label_font,
            FontWeight::MEDIUM,
            rgb(MUTED_FOREGROUND).into(),
            TextAlign::Left,
            window,
            cx,
        );
        let bot_label_rect = Rect::new(
            geom.menu_rect.x + pad,
            geom.menu_rect.y + pad + label_h + item_size + row_gap,
            geom.menu_rect.width - pad * 2.0,
            label_h,
        );
        paint_wrapped_text(
            rect_to_screen(viewport, camera, bot_label_rect),
            "Same lane",
            UI_FONT_FAMILY,
            label_font,
            FontWeight::MEDIUM,
            rgb(MUTED_FOREGROUND).into(),
            TextAlign::Left,
            window,
            cx,
        );
    }

    for item in autoconnect_menu_items(geom, camera.zoom) {
        let item_bounds = rect_to_screen(viewport, camera, item.rect);
        let pad = px(4.0);
        let icon_rect = Bounds::new(
            point(item_bounds.origin.x + pad, item_bounds.origin.y + pad),
            size(
                (item_bounds.size.width - pad * 2.0).max(px(4.0)),
                (item_bounds.size.height - pad * 2.0).max(px(4.0)),
            ),
        );
        paint_mini_shape_icon(icon_rect, item.kind, window);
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
