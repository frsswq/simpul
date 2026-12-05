//! Elevated diagram page sheet, strict swimlane-column cell outlines, column headers (`+`/`x`),
//! active cell cursor, and snapped slot drop ghost.

use flow_core::{ComputedLayout, Flow, GridSlot, Rect, StepKind, step_at_slot};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, FontWeight, Pixels, TextAlign, Window, fill, point,
    px, quad, rgb, rgba,
};

use super::shapes::paint_shape_outline;
use super::{color_accent, color_accent_soft, color_paper, paint_wrapped_text, rect_to_screen};
use crate::camera::Camera;
use crate::canvas_geom::{column_header_buttons, column_header_rect, visible_col_count};
use crate::theme::{
    BORDER, CARD, CONTAINER_ACTIVE, GRID_MAJOR, LANE_INSERT, MUTED_FOREGROUND, PAGE_BORDER,
    PRIMARY, UI_FONT_FAMILY,
};

const PAGE_MARGIN_X: f64 = 24.0;
const PAGE_MARGIN_TOP: f64 = 34.0;
const PAGE_MARGIN_BOTTOM: f64 = 24.0;

/// Paint the elevated white page sheet with soft drop shadow.
pub(super) fn paint_page_sheet(
    viewport: Bounds<Pixels>,
    camera: Camera,
    layout: &ComputedLayout,
    window: &mut Window,
) {
    let sheet_world = Rect::new(
        -PAGE_MARGIN_X,
        -PAGE_MARGIN_TOP,
        layout.frame.width + PAGE_MARGIN_X * 2.0,
        layout.frame.height + PAGE_MARGIN_TOP + PAGE_MARGIN_BOTTOM,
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

/// Paint subtle grid cell outlines inside each swimlane and the interactive Column Header strip
/// (`1, 2, 3...` with `+` insert and `x` delete controls) above the diagram title bar.
pub(super) fn paint_grid_slots(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    show_grid: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if !show_grid {
        return;
    }

    let visible_cols = visible_col_count(layout);
    let occupied_cols = layout.col_count();

    // 1. Subtle cell slot outlines inside every swimlane track.
    for lane in &layout.lanes {
        for track in 0..lane.track_ys.len() {
            for col in 0..visible_cols {
                let Some(cell) = layout.cell_rect(flow, &lane.id, track as u16, col) else {
                    continue;
                };
                let bounds = rect_to_screen(viewport, camera, cell);
                window.paint_quad(quad(
                    bounds,
                    Corners::all(px(2.0)),
                    gpui::transparent_black(),
                    Edges::all(px(1.0)),
                    rgb(GRID_MAJOR),
                    BorderStyle::Dashed,
                ));
            }
        }
    }

    // 2. Column header pills (`+` | `Col N` | `x`) above the title bar.
    let font_px = (10.5 * camera.zoom).clamp(6.0, 16.0) as f32;
    for col in 0..visible_cols {
        let header = column_header_rect(flow, layout, col);
        let bounds = rect_to_screen(viewport, camera, header);
        let is_occupied = col < occupied_cols;
        window.paint_quad(quad(
            bounds,
            Corners::all(px(3.0)),
            rgb(if is_occupied { CARD } else { 0xF7F7F7 }),
            Edges::all(px(1.0)),
            rgb(BORDER),
            BorderStyle::Solid,
        ));

        let label = format!("Col {}", col + 1);
        paint_wrapped_text(
            bounds,
            &label,
            UI_FONT_FAMILY,
            font_px,
            FontWeight::MEDIUM,
            rgb(MUTED_FOREGROUND).into(),
            TextAlign::Center,
            window,
            cx,
        );

        let (ins_rect, del_rect) = column_header_buttons(header);
        let ins_bounds = rect_to_screen(viewport, camera, ins_rect);
        paint_wrapped_text(
            ins_bounds,
            "+",
            UI_FONT_FAMILY,
            font_px,
            FontWeight::SEMIBOLD,
            rgb(PRIMARY).into(),
            TextAlign::Center,
            window,
            cx,
        );

        if is_occupied {
            let del_bounds = rect_to_screen(viewport, camera, del_rect);
            paint_wrapped_text(
                del_bounds,
                "×",
                UI_FONT_FAMILY,
                font_px,
                FontWeight::SEMIBOLD,
                rgb(MUTED_FOREGROUND).into(),
                TextAlign::Center,
                window,
                cx,
            );
        }
    }
}

/// Paint the active grid cursor cell highlight (with subtle keyboard prompt on empty cells).
pub(super) fn paint_grid_cursor(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    cursor_slot: Option<&GridSlot>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(slot) = cursor_slot else {
        return;
    };
    let Some(cell) = layout.cell_rect(flow, &slot.lane, slot.track, slot.col) else {
        return;
    };
    let bounds = rect_to_screen(viewport, camera, cell);
    let occupied = step_at_slot(flow, slot).is_some();

    window.paint_quad(quad(
        bounds,
        Corners::all(px(3.0)),
        if occupied {
            gpui::transparent_black()
        } else {
            color_accent_soft()
        },
        Edges::all(px(2.0)),
        color_accent(),
        BorderStyle::Solid,
    ));

    if !occupied {
        let font_px = (10.0 * camera.zoom).clamp(6.0, 14.0) as f32;
        paint_wrapped_text(
            bounds,
            "P · D · S · T",
            UI_FONT_FAMILY,
            font_px,
            FontWeight::MEDIUM,
            rgb(PRIMARY).into(),
            TextAlign::Center,
            window,
            cx,
        );
    }
}

/// Paint a snapped drop target cell preview while dragging a step or stencil shape.
pub(super) fn paint_slot_drop_preview(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    layout: &ComputedLayout,
    target_slot: &GridSlot,
    kind: Option<StepKind>,
    is_swap: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(cell) = layout.cell_rect(flow, &target_slot.lane, target_slot.track, target_slot.col)
    else {
        return;
    };
    let bounds = rect_to_screen(viewport, camera, cell);
    let border_rgb = if is_swap {
        LANE_INSERT
    } else {
        CONTAINER_ACTIVE
    };
    let fill_rgba = if is_swap {
        rgba((LANE_INSERT << 8) | 0x24)
    } else {
        rgba((CONTAINER_ACTIVE << 8) | 0x1E)
    };

    window.paint_quad(quad(
        bounds,
        Corners::all(px(3.0)),
        fill_rgba,
        Edges::all(px(2.0)),
        rgb(border_rgb),
        BorderStyle::Solid,
    ));

    if let Some(shape_kind) = kind {
        let (w, h) = shape_kind.default_size();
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
            shape_kind,
            color_accent_soft(),
            color_accent(),
            1.5,
            window,
        );
    } else if is_swap {
        let badge_world = Rect::new(cell.x + cell.width / 2.0 - 24.0, cell.y - 18.0, 48.0, 16.0);
        let badge = rect_to_screen(viewport, camera, badge_world);
        window.paint_quad(quad(
            badge,
            Corners::all(px(3.0)),
            rgb(LANE_INSERT),
            Edges::all(px(0.0)),
            gpui::transparent_black(),
            BorderStyle::Solid,
        ));
        paint_wrapped_text(
            badge,
            "Swap",
            UI_FONT_FAMILY,
            (9.5 * camera.zoom).clamp(7.0, 13.0) as f32,
            FontWeight::SEMIBOLD,
            color_paper(),
            TextAlign::Center,
            window,
            cx,
        );
    }
}

/// Paint a small badge on a step that is the source in keyboard connect mode (`C`).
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
