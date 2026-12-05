//! Visio-inspired elevated diagram page sheet, page-clipped graph gridlines, and inch rulers.

use flow_core::style::PX_PER_INCH;
use flow_core::{Frame, Point, Rect};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, Font, FontStyle, FontWeight, Pixels, SharedString,
    TextRun, Window, fill, point, px, quad, rgb, rgba, size,
};

use super::{color_paper, rect_to_screen};
use crate::camera::Camera;
use crate::theme::{
    BACKGROUND, BORDER, GRID_MAJOR, GRID_MINOR, MUTED_FOREGROUND, PAGE_BORDER, PRIMARY, RULER_BG,
    RULER_THICKNESS, RULER_TICK, TYPE_RULER_LEADING, TYPE_RULER_SIZE, UI_FONT_FAMILY,
    font_features_tabular,
};

const PAGE_MARGIN_WORLD: f64 = 24.0;

/// Paint the elevated white Visio page sheet with soft drop shadow and optional graph gridlines.
pub(super) fn paint_page_sheet(
    viewport: Bounds<Pixels>,
    camera: Camera,
    frame: &Frame,
    show_grid: bool,
    window: &mut Window,
) {
    let sheet_world = Rect::new(
        -PAGE_MARGIN_WORLD,
        -PAGE_MARGIN_WORLD,
        frame.width + PAGE_MARGIN_WORLD * 2.0,
        frame.height + PAGE_MARGIN_WORLD * 2.0,
    );
    let sheet = rect_to_screen(viewport, camera, sheet_world);

    // Layered soft drop shadow matching Visio's elevated page sheet on neutral pasteboard.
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

    if show_grid {
        paint_page_grid(viewport, camera, sheet_world, sheet, window);
    }
}

fn paint_page_grid(
    viewport: Bounds<Pixels>,
    camera: Camera,
    sheet_world: Rect,
    sheet_screen: Bounds<Pixels>,
    window: &mut Window,
) {
    let major_world = PX_PER_INCH;
    let minor_world = PX_PER_INCH / 4.0;
    let minor_px = minor_world * camera.zoom;
    let show_minor = minor_px >= 10.0;

    let step = if show_minor { minor_world } else { major_world };
    if step * camera.zoom < 12.0 {
        return;
    }

    let ox = f64::from(viewport.origin.x);
    let oy = f64::from(viewport.origin.y);
    let left_clip = f32::from(sheet_screen.origin.x) + 1.0;
    let right_clip = f32::from(sheet_screen.origin.x + sheet_screen.size.width) - 1.0;
    let top_clip = f32::from(sheet_screen.origin.y) + 1.0;
    let bottom_clip = f32::from(sheet_screen.origin.y + sheet_screen.size.height) - 1.0;
    if right_clip <= left_clip || bottom_clip <= top_clip {
        return;
    }

    let first_x = (sheet_world.x / step).ceil() * step;
    let mut wx = first_x;
    while wx < sheet_world.right() {
        let sx = (ox + camera.world_to_local(Point::new(wx, 0.0)).x).round() as f32;
        if sx > left_clip && sx < right_clip {
            let is_major = (wx / major_world - (wx / major_world).round()).abs() < 1e-4;
            let color = if is_major {
                rgb(GRID_MAJOR)
            } else {
                rgb(GRID_MINOR)
            };
            window.paint_quad(fill(
                Bounds::new(
                    point(px(sx), px(top_clip)),
                    size(px(1.0), px(bottom_clip - top_clip)),
                ),
                color,
            ));
        }
        wx += step;
    }

    let first_y = (sheet_world.y / step).ceil() * step;
    let mut wy = first_y;
    while wy < sheet_world.bottom() {
        let sy = (oy + camera.world_to_local(Point::new(0.0, wy)).y).round() as f32;
        if sy > top_clip && sy < bottom_clip {
            let is_major = (wy / major_world - (wy / major_world).round()).abs() < 1e-4;
            let color = if is_major {
                rgb(GRID_MAJOR)
            } else {
                rgb(GRID_MINOR)
            };
            window.paint_quad(fill(
                Bounds::new(
                    point(px(left_clip), px(sy)),
                    size(px(right_clip - left_clip), px(1.0)),
                ),
                color,
            ));
        }
        wy += step;
    }
}

/// Paint Visio-style horizontal and vertical inch rulers along the top and left viewport edges,
/// plus live blue edge/center alignment ticks when dragging or resizing a shape.
pub(super) fn paint_rulers(
    viewport: Bounds<Pixels>,
    camera: Camera,
    drag_bounds: Option<Rect>,
    window: &mut Window,
    cx: &mut App,
) {
    let r = RULER_THICKNESS;
    let ox = f32::from(viewport.origin.x);
    let oy = f32::from(viewport.origin.y);
    let vw = f32::from(viewport.size.width);
    let vh = f32::from(viewport.size.height);
    if vw <= r + 4.0 || vh <= r + 4.0 {
        return;
    }

    let ruler_bg = rgb(RULER_BG);
    let ruler_border = rgb(BORDER);
    let tick_color = rgb(RULER_TICK);
    let label_color: gpui::Hsla = rgb(MUTED_FOREGROUND).into();

    // Top horizontal ruler surface + bottom divider line
    window.paint_quad(fill(
        Bounds::new(point(px(ox + r), px(oy)), size(px(vw - r), px(r))),
        ruler_bg,
    ));
    window.paint_quad(fill(
        Bounds::new(
            point(px(ox + r), px(oy + r - 1.0)),
            size(px(vw - r), px(1.0)),
        ),
        ruler_border,
    ));

    // Left vertical ruler surface + right divider line
    window.paint_quad(fill(
        Bounds::new(point(px(ox), px(oy + r)), size(px(r), px(vh - r))),
        ruler_bg,
    ));
    window.paint_quad(fill(
        Bounds::new(
            point(px(ox + r - 1.0), px(oy + r)),
            size(px(1.0), px(vh - r)),
        ),
        ruler_border,
    ));

    let px_per_inch_screen = PX_PER_INCH * camera.zoom;
    let subs: i32 = if px_per_inch_screen >= 80.0 {
        8
    } else if px_per_inch_screen >= 40.0 {
        4
    } else if px_per_inch_screen >= 20.0 {
        2
    } else {
        1
    };
    let label_every_inches: i32 = if px_per_inch_screen < 24.0 { 2 } else { 1 };
    let font = Font {
        family: SharedString::from(UI_FONT_FAMILY),
        features: font_features_tabular(),
        fallbacks: None,
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    };

    // Horizontal inch ticks + labels
    let min_wx = camera.local_to_world(Point::new(f64::from(r), 0.0)).x;
    let max_wx = camera.local_to_world(Point::new(f64::from(vw), 0.0)).x;
    let first_sub_x = ((min_wx / PX_PER_INCH) * f64::from(subs)).floor() as i32;
    let last_sub_x = ((max_wx / PX_PER_INCH) * f64::from(subs)).ceil() as i32;

    for tick_idx in first_sub_x..=last_sub_x {
        let wx = (f64::from(tick_idx) / f64::from(subs)) * PX_PER_INCH;
        let sx = ox + camera.world_to_local(Point::new(wx, 0.0)).x.round() as f32;
        if sx < ox + r || sx > ox + vw {
            continue;
        }
        let is_major = tick_idx.rem_euclid(subs) == 0;
        let is_half = subs >= 2 && tick_idx.rem_euclid(subs / 2) == 0;
        let tick_h = if is_major {
            r - 2.0
        } else if is_half {
            7.0
        } else {
            4.0
        };
        window.paint_quad(fill(
            Bounds::new(
                point(px(sx), px(oy + r - tick_h)),
                size(px(1.0), px(tick_h)),
            ),
            tick_color,
        ));

        if is_major {
            let inch = tick_idx.div_euclid(subs);
            if inch.rem_euclid(label_every_inches) == 0 {
                let text = SharedString::from(inch.to_string());
                let run = TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: label_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped =
                    window
                        .text_system()
                        .shape_line(text, px(TYPE_RULER_SIZE), &[run], None);
                let _ = shaped.paint(
                    point(px(sx + 3.0), px(oy + 2.0)),
                    px(TYPE_RULER_LEADING),
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
    }

    // Vertical inch ticks + labels
    let min_wy = camera.local_to_world(Point::new(0.0, f64::from(r))).y;
    let max_wy = camera.local_to_world(Point::new(0.0, f64::from(vh))).y;
    let first_sub_y = ((min_wy / PX_PER_INCH) * f64::from(subs)).floor() as i32;
    let last_sub_y = ((max_wy / PX_PER_INCH) * f64::from(subs)).ceil() as i32;

    for tick_idx in first_sub_y..=last_sub_y {
        let wy = (f64::from(tick_idx) / f64::from(subs)) * PX_PER_INCH;
        let sy = oy + camera.world_to_local(Point::new(0.0, wy)).y.round() as f32;
        if sy < oy + r || sy > oy + vh {
            continue;
        }
        let is_major = tick_idx.rem_euclid(subs) == 0;
        let is_half = subs >= 2 && tick_idx.rem_euclid(subs / 2) == 0;
        let tick_w = if is_major {
            r - 2.0
        } else if is_half {
            7.0
        } else {
            4.0
        };
        window.paint_quad(fill(
            Bounds::new(
                point(px(ox + r - tick_w), px(sy)),
                size(px(tick_w), px(1.0)),
            ),
            tick_color,
        ));

        if is_major {
            let inch = tick_idx.div_euclid(subs);
            if inch.rem_euclid(label_every_inches) == 0 {
                let text = SharedString::from(inch.to_string());
                let run = TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: label_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped =
                    window
                        .text_system()
                        .shape_line(text, px(TYPE_RULER_SIZE), &[run], None);
                let _ = shaped.paint(
                    point(px(ox + 2.0), px(sy + 2.0)),
                    px(TYPE_RULER_LEADING),
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
    }

    // Visio-style live blue edge & center guide ticks on both rulers during drag/resize
    if let Some(rect) = drag_bounds {
        let guide_color = rgb(PRIMARY);
        for (idx, wx) in [rect.x, rect.x + rect.width / 2.0, rect.right()]
            .into_iter()
            .enumerate()
        {
            let sx = ox + camera.world_to_local(Point::new(wx, 0.0)).x.round() as f32;
            if sx >= ox + r && sx <= ox + vw {
                let thickness = if idx == 1 { 2.0 } else { 1.5 };
                window.paint_quad(fill(
                    Bounds::new(point(px(sx), px(oy)), size(px(thickness), px(r))),
                    guide_color,
                ));
            }
        }
        for (idx, wy) in [rect.y, rect.y + rect.height / 2.0, rect.bottom()]
            .into_iter()
            .enumerate()
        {
            let sy = oy + camera.world_to_local(Point::new(0.0, wy)).y.round() as f32;
            if sy >= oy + r && sy <= oy + vh {
                let thickness = if idx == 1 { 2.0 } else { 1.5 };
                window.paint_quad(fill(
                    Bounds::new(point(px(ox), px(sy)), size(px(r), px(thickness))),
                    guide_color,
                ));
            }
        }
    }

    // Top-left ruler corner box
    window.paint_quad(quad(
        Bounds::new(point(px(ox), px(oy)), size(px(r), px(r))),
        Corners::all(px(0.0)),
        rgb(BACKGROUND),
        Edges {
            top: px(0.0),
            left: px(0.0),
            right: px(1.0),
            bottom: px(1.0),
        },
        ruler_border,
        BorderStyle::Solid,
    ));
}
