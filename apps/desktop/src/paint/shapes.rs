//! Step shape, document overlay, resize handles, ports, and `AutoConnect` painting.

use flow_core::{
    ComputedLayout, DOCUMENT_FONT_SIZE, DocumentStyle, FONT, Flow, NUMBER_FONT_SIZE, Rect, STROKE,
    SUBPROCESS_BAR, Side, Step, StepKind, TEXT_SPACING, anchor_permille_to_frac, document_box_rect,
    document_stack_back_rect, end_point_step_at, number_box_rect, shows_number,
    step_connection_ports,
};
use rune::{Align, Color, Path};

use super::{
    CanvasOut, LocalRect, color_accent, color_danger, color_ink, color_muted_border, color_paper,
    rect_to_screen, rounded_rect_path, to_screen,
};
use crate::camera::Camera;
use crate::canvas_geom::{
    AutoConnectGeometry, autoconnect_geometry, autoconnect_menu_items, has_adjacent_lane,
    is_side_occupied, step_span_handle_rects,
};
use crate::theme::{
    MUTED_FOREGROUND, UI_FONT_FAMILY, WEIGHT_BOLD, WEIGHT_MEDIUM, WEIGHT_NORMAL, rgb,
};

/// Which connection points of a step are visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PortDisplay {
    Hidden,
    All {
        snapped: Option<(Side, Option<u16>)>,
    },
    One {
        side: Side,
        anchor: Option<u16>,
    },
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

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_step(
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    step: &Step,
    rect: Rect,
    flags: StepPaintFlags,
    out: &mut CanvasOut,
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
        camera,
        rect,
        step.kind,
        color_paper(),
        border_color,
        stroke_w,
        out,
    );

    if is_target {
        let pad = 5.0;
        let highlight = Rect::new(
            rect.x - pad,
            rect.y - pad,
            rect.width + pad * 2.0,
            rect.height + pad * 2.0,
        );
        let r = rect_to_screen(camera, highlight);
        let sw = ((2.0 * camera.zoom).max(1.5)) as f32;
        out.stroke_path(&rounded_rect_path(r, 2.0), sw, color_danger());
    }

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
        let text_bounds = rect_to_screen(camera, inset_rect);
        let weight = if step.effective_bold() {
            WEIGHT_BOLD
        } else {
            WEIGHT_NORMAL
        };
        out.push_text(
            text_bounds,
            &step.text,
            step.effective_font(),
            (step.effective_font_size() * camera.zoom) as f32,
            weight,
            color_ink(),
            Align::Center,
        );
    }

    if shows_number(step) {
        let nb = number_box_rect(rect);
        let nb_bounds = rect_to_screen(camera, nb);
        out.fill_stroke_rect(
            nb_bounds,
            color_paper(),
            ((STROKE * camera.zoom).max(1.0)) as f32,
            color_ink(),
        );
        if !step.number.is_empty() {
            out.push_text(
                nb_bounds,
                &step.number,
                FONT,
                (NUMBER_FONT_SIZE * camera.zoom) as f32,
                WEIGHT_BOLD,
                color_ink(),
                Align::Center,
            );
        }
    }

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
            paint_document_shape(camera, back, doc_border, doc_stroke, out);
        }
        let doc = document_box_rect(rect, Some(doc_text));
        paint_document_shape(camera, doc, doc_border, doc_stroke, out);
        if !editing_document {
            let text_rect = Rect::new(
                doc.x + TEXT_SPACING,
                doc.y + 2.0,
                (doc.width - TEXT_SPACING * 2.0).max(16.0),
                (doc.height * 0.84 - 4.0).max(12.0),
            );
            let align = if doc_text.contains('\n') {
                Align::Start
            } else {
                Align::Center
            };
            out.push_text(
                rect_to_screen(camera, text_rect),
                doc_text,
                FONT,
                (DOCUMENT_FONT_SIZE * camera.zoom) as f32,
                WEIGHT_NORMAL,
                color_ink(),
                align,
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
            paint_document_selection_box(camera, sel_rect, out);
        }
    }

    if !editing {
        match ports {
            PortDisplay::Hidden => {}
            PortDisplay::All { snapped } => {
                for port in step_connection_ports(flow, layout, step) {
                    let sp = to_screen(camera, port.point);
                    out.fill_stroke_circle(sp[0], sp[1], 3.5, color_paper(), 1.5, color_accent());
                }
                if let Some((side, anchor)) = snapped {
                    let world =
                        end_point_step_at(step.kind, rect, side, anchor_permille_to_frac(anchor));
                    let sp = to_screen(camera, world);
                    out.fill_stroke_circle(
                        sp[0],
                        sp[1],
                        7.5,
                        Color::default(),
                        1.5,
                        color_danger(),
                    );
                    out.fill_stroke_circle(sp[0], sp[1], 4.5, color_danger(), 1.5, color_paper());
                }
            }
            PortDisplay::One { side, anchor } => {
                let world =
                    end_point_step_at(step.kind, rect, side, anchor_permille_to_frac(anchor));
                let sp = to_screen(camera, world);
                out.fill_stroke_circle(sp[0], sp[1], 4.5, color_accent(), 1.5, color_paper());
            }
        }
    }

    if show_span_handles && !editing {
        for bottom in [false, true] {
            for grip in step_span_handle_rects(rect, bottom, camera.zoom) {
                out.fill_stroke_rounded_rect(
                    rect_to_screen(camera, grip),
                    1.0,
                    color_paper(),
                    1.0,
                    color_accent(),
                );
            }
        }
    }
}

pub(super) fn paint_shape_outline(
    camera: Camera,
    rect: Rect,
    kind: StepKind,
    fill_color: Color,
    stroke_color: Color,
    stroke_world: f64,
    out: &mut CanvasOut,
) {
    let bounds = rect_to_screen(camera, rect);
    let sw = ((stroke_world * camera.zoom).max(1.0)) as f32;

    match kind {
        StepKind::Process => {
            out.fill_stroke_rect(bounds, fill_color, sw, stroke_color);
        }
        StepKind::Subprocess => {
            out.fill_stroke_rect(bounds, fill_color, sw, stroke_color);
            let bar = (rect.width * SUBPROCESS_BAR * camera.zoom) as f32;
            let x_l = bounds.x + bar;
            let x_r = bounds.x + bounds.w - bar;
            out.line(
                [x_l, bounds.y],
                [x_l, bounds.y + bounds.h],
                sw,
                stroke_color,
            );
            out.line(
                [x_r, bounds.y],
                [x_r, bounds.y + bounds.h],
                sw,
                stroke_color,
            );
        }
        StepKind::Decision => {
            let cx = bounds.x + bounds.w * 0.5;
            let cy = bounds.y + bounds.h * 0.5;
            let path = Path::new()
                .move_to([cx, bounds.y])
                .line_to([bounds.x + bounds.w, cy])
                .line_to([cx, bounds.y + bounds.h])
                .line_to([bounds.x, cy])
                .close();
            out.fill_path(&path, fill_color);
            out.stroke_path(&path, sw, stroke_color);
        }
        StepKind::Start | StepKind::End => {
            let r = (bounds.h * 0.5).min(bounds.w * 0.5);
            out.fill_stroke_rounded_rect(bounds, r, fill_color, sw, stroke_color);
        }
    }
}

fn paint_document_shape(
    camera: Camera,
    rect: Rect,
    stroke_color: Color,
    stroke_world: f64,
    out: &mut CanvasOut,
) {
    let bounds = rect_to_screen(camera, rect);
    let sw = ((stroke_world * camera.zoom).max(1.0)) as f32;
    let x0 = bounds.x;
    let y0 = bounds.y;
    let width = bounds.w;
    let height = bounds.h;
    let wave_y = y0 + height * 0.85;
    let amp = height * 0.14;
    let path = Path::new()
        .move_to([x0, y0])
        .line_to([x0 + width, y0])
        .line_to([x0 + width, wave_y])
        .quad_to(
            [x0 + width * 0.75, wave_y - amp],
            [x0 + width * 0.5, wave_y],
        )
        .quad_to([x0 + width * 0.25, wave_y + amp], [x0, wave_y])
        .close();
    out.fill_path(&path, color_paper());
    out.stroke_path(&path, sw, stroke_color);
}

fn paint_document_selection_box(camera: Camera, doc_rect: Rect, out: &mut CanvasOut) {
    let pad = 3.0 / camera.zoom.max(0.25);
    let sel = Rect::new(
        doc_rect.x - pad,
        doc_rect.y - pad,
        doc_rect.width + pad * 2.0,
        doc_rect.height + pad * 2.0,
    );
    let b = rect_to_screen(camera, sel);
    out.stroke_path(&rounded_rect_path(b, 1.5), 1.25, color_accent());
    let half = 2.5_f32;
    for [cx, cy] in [
        [b.x, b.y],
        [b.x + b.w, b.y],
        [b.x, b.y + b.h],
        [b.x + b.w, b.y + b.h],
    ] {
        out.fill_stroke_rounded_rect(
            LocalRect::new(cx - half, cy - half, half * 2.0, half * 2.0),
            1.0,
            color_paper(),
            1.25,
            color_accent(),
        );
    }
}

pub(super) fn paint_autoconnect(
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    step: &Step,
    step_rect: Rect,
    active_side: Option<Side>,
    out: &mut CanvasOut,
) {
    for side in Side::ALL {
        if is_side_occupied(flow, layout, &step.id, side) {
            continue;
        }
        let two_rows = has_adjacent_lane(flow, &step.id, side);
        let geom = autoconnect_geometry(step_rect, side, two_rows, camera.zoom);
        let bounds = rect_to_screen(camera, geom.arrow_rect);
        let (x0, y0, width, height) = (bounds.x, bounds.y, bounds.w, bounds.h);
        let tri = match side {
            Side::Right => [
                [x0 + width * 0.2, y0 + height * 0.15],
                [x0 + width * 0.85, y0 + height * 0.5],
                [x0 + width * 0.2, y0 + height * 0.85],
            ],
            Side::Left => [
                [x0 + width * 0.8, y0 + height * 0.15],
                [x0 + width * 0.15, y0 + height * 0.5],
                [x0 + width * 0.8, y0 + height * 0.85],
            ],
            Side::Bottom => [
                [x0 + width * 0.15, y0 + height * 0.2],
                [x0 + width * 0.85, y0 + height * 0.2],
                [x0 + width * 0.5, y0 + height * 0.85],
            ],
            Side::Top => [
                [x0 + width * 0.15, y0 + height * 0.8],
                [x0 + width * 0.85, y0 + height * 0.8],
                [x0 + width * 0.5, y0 + height * 0.15],
            ],
        };
        let path = Path::new().polygon(tri.to_vec()).close();
        let color = if active_side == Some(side) {
            rgb(0x1D4ED8)
        } else {
            color_accent()
        };
        out.fill_path(&path, color);

        if active_side == Some(side) {
            paint_autoconnect_menu(camera, geom, out);
        }
    }
}

fn paint_autoconnect_menu(camera: Camera, geom: AutoConnectGeometry, out: &mut CanvasOut) {
    let menu_bounds = rect_to_screen(camera, geom.menu_rect);
    out.fill_stroke_rounded_rect(menu_bounds, 6.0, color_paper(), 1.0, color_muted_border());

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
        let top_label = Rect::new(
            geom.menu_rect.x + pad,
            geom.menu_rect.y + pad,
            geom.menu_rect.width - pad * 2.0,
            label_h,
        );
        out.push_text(
            rect_to_screen(camera, top_label),
            adj_label,
            UI_FONT_FAMILY,
            9.5,
            WEIGHT_MEDIUM,
            rgb(MUTED_FOREGROUND),
            Align::Start,
        );
        let bot_label = Rect::new(
            geom.menu_rect.x + pad,
            geom.menu_rect.y + pad + label_h + item_size + row_gap,
            geom.menu_rect.width - pad * 2.0,
            label_h,
        );
        out.push_text(
            rect_to_screen(camera, bot_label),
            "Same lane",
            UI_FONT_FAMILY,
            9.5,
            WEIGHT_MEDIUM,
            rgb(MUTED_FOREGROUND),
            Align::Start,
        );
    }

    for item in autoconnect_menu_items(geom, camera.zoom) {
        let ib = rect_to_screen(camera, item.rect);
        let pad = 4.0_f32;
        let icon = LocalRect::new(
            ib.x + pad,
            ib.y + pad,
            (ib.w - pad * 2.0).max(4.0),
            (ib.h - pad * 2.0).max(4.0),
        );
        paint_mini_shape_icon(icon, item.kind, out);
    }
}

fn paint_mini_shape_icon(bounds: LocalRect, kind: StepKind, out: &mut CanvasOut) {
    let (x0, y0, width, height) = (bounds.x, bounds.y, bounds.w, bounds.h);
    let sw = 1.4_f32;
    match kind {
        StepKind::Process => {
            out.fill_stroke_rect(
                LocalRect::new(x0, y0 + height * 0.18, width, height * 0.64),
                color_paper(),
                sw,
                color_ink(),
            );
        }
        StepKind::Decision => {
            let path = Path::new()
                .move_to([x0 + width * 0.5, y0])
                .line_to([x0 + width, y0 + height * 0.5])
                .line_to([x0 + width * 0.5, y0 + height])
                .line_to([x0, y0 + height * 0.5])
                .close();
            out.stroke_path(&path, sw, color_ink());
        }
        StepKind::Subprocess => {
            let rect = LocalRect::new(x0, y0 + height * 0.18, width, height * 0.64);
            out.fill_stroke_rect(rect, color_paper(), sw, color_ink());
            let bar = width * 0.18;
            out.line(
                [x0 + bar, rect.y],
                [x0 + bar, rect.y + rect.h],
                sw,
                color_ink(),
            );
            out.line(
                [x0 + width - bar, rect.y],
                [x0 + width - bar, rect.y + rect.h],
                sw,
                color_ink(),
            );
        }
        StepKind::Start | StepKind::End => {
            let pill_h = height * 0.55;
            let pill_y = y0 + (height - pill_h) * 0.5;
            let rect = LocalRect::new(x0, pill_y, width, pill_h);
            out.stroke_path(&rounded_rect_path(rect, pill_h * 0.5), sw, color_ink());
        }
    }
}
