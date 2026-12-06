//! Template frame, swimlanes, vertical lane headers, and Visio-style lane selection/container overlays.

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, OnceLock};

use flow_core::style::{FRAME_STROKE, LANE_FONT, LANE_FONT_SIZE};
use flow_core::{
    Flow, FlowLogo, Frame, Point, compute_header_metrics, decode_logo_png_base64,
    logo_fit_rect_scaled, logo_place_scaled, logo_svg,
};
use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, FontWeight, Image, ImageFormat, PathBuilder, Pixels,
    RenderImage, SharedString, TextAlign, TransformationMatrix, Window, fill, point, px, quad,
    radians, rgb, rgba, size,
};

use super::{
    color_frame_line, color_ink, color_lane_divider, color_logo, color_paper, paint_wrapped_text,
    rect_to_screen, to_screen, xml_escape,
};
use crate::camera::Camera;
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, CONTAINER_ACTIVE, DISABLED_FOREGROUND,
    LANE_INSERT, LANE_SELECTED, PRIMARY, RADIUS_SM, SLIDER_TRACK, UI_FONT_FAMILY,
};

fn cached_custom_logo(data_base64: &str, cx: &App) -> Option<Arc<RenderImage>> {
    static CACHE: OnceLock<Mutex<Option<(u64, Arc<RenderImage>)>>> = OnceLock::new();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    data_base64.hash(&mut hasher);
    let key = hasher.finish();

    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some((cached_key, img)) = guard.as_ref()
        && *cached_key == key
    {
        return Some(Arc::clone(img));
    }

    let (png_bytes, _, _) = decode_logo_png_base64(data_base64)?;
    let image = Image::from_bytes(ImageFormat::Png, png_bytes);
    let rendered = image.to_image_data(cx.svg_renderer()).ok()?;
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((key, Arc::clone(&rendered)));
    }
    Some(rendered)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_frame(
    viewport: Bounds<Pixels>,
    camera: Camera,
    flow: &Flow,
    frame: &Frame,
    template: &flow_core::Template,
    editing_lane: Option<&str>,
    editing_field: Option<&str>,
    selected_header_field: Option<&str>,
    hovered_logo: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let stroke = px((FRAME_STROKE * camera.zoom).max(1.0) as f32);

    // Title bar box
    let title_bounds = rect_to_screen(viewport, camera, frame.title);
    window.paint_quad(quad(
        title_bounds,
        Corners::all(px(0.0)),
        color_paper(),
        Edges::all(stroke),
        color_frame_line(),
        BorderStyle::Solid,
    ));

    // Logo frame box
    let logo_box_bounds = rect_to_screen(viewport, camera, frame.logo);
    window.paint_quad(quad(
        logo_box_bounds,
        Corners::all(px(0.0)),
        gpui::transparent_black(),
        Edges::all(stroke),
        color_frame_line(),
        BorderStyle::Solid,
    ));

    // Brand logo (optional template vector, custom raster PNG, or subtle click-to-add placeholder)
    let logo_scale = flow.effective_logo_scale();
    match &flow.logo {
        None => {
            if let Some(logo) = template.logo {
                let mark = logo_place_scaled(frame.logo, &logo, logo_scale);
                let mark_bounds = rect_to_screen(viewport, camera, mark);
                let logo_xml = logo_svg(&logo);
                let _ = window.paint_svg(
                    mark_bounds,
                    SharedString::from("template-logo"),
                    Some(logo_xml.as_bytes()),
                    TransformationMatrix::unit(),
                    color_logo(),
                    cx,
                );
            } else {
                paint_empty_logo_placeholder(
                    logo_box_bounds,
                    camera.zoom,
                    hovered_logo,
                    window,
                    cx,
                );
            }
        }
        Some(FlowLogo::Hidden) => {
            paint_empty_logo_placeholder(logo_box_bounds, camera.zoom, hovered_logo, window, cx);
        }
        Some(FlowLogo::Png {
            width,
            height,
            data_base64,
        }) => {
            if let Some(render_img) = cached_custom_logo(data_base64, cx) {
                let mark = logo_fit_rect_scaled(
                    frame.logo,
                    f64::from(*width),
                    f64::from(*height),
                    logo_scale,
                );
                let mark_bounds = rect_to_screen(viewport, camera, mark);
                let _ = window.paint_image(
                    mark_bounds,
                    mark_bounds,
                    Corners::all(px(0.0)),
                    render_img,
                    0,
                    false,
                );
            }
            if hovered_logo {
                window.paint_quad(quad(
                    logo_box_bounds,
                    Corners::all(px(0.0)),
                    gpui::transparent_black(),
                    Edges::all(px(1.5)),
                    rgb(ACCENT_BORDER),
                    BorderStyle::Solid,
                ));
            }
        }
    }

    let header_metrics = compute_header_metrics(flow, frame.width, None);

    // Title text (editable font/size/bold, wrapped cleanly; hidden while editing inline)
    if editing_field != Some(template.title_field) {
        let title_empty = header_metrics.title_lines.is_empty();
        let display_title = if title_empty {
            "Click to add title".to_owned()
        } else {
            header_metrics.title_lines.join("\n")
        };
        let title_color = if title_empty {
            rgb(DISABLED_FOREGROUND).into()
        } else {
            color_ink()
        };
        let pad_left = (frame.logo.width + 28.0) * camera.zoom;
        let pad_right = (frame.code.width + 28.0) * camera.zoom;
        let text_bounds = Bounds::new(
            point(
                title_bounds.origin.x + px(pad_left as f32),
                title_bounds.origin.y,
            ),
            size(
                (title_bounds.size.width - px((pad_left + pad_right) as f32)).max(px(10.0)),
                title_bounds.size.height,
            ),
        );
        if selected_header_field == Some(template.title_field) {
            window.paint_quad(quad(
                Bounds::new(
                    point(
                        text_bounds.origin.x - px(4.0),
                        text_bounds.origin.y + px(4.0),
                    ),
                    size(
                        text_bounds.size.width + px(8.0),
                        (text_bounds.size.height - px(8.0)).max(px(12.0)),
                    ),
                ),
                Corners::all(px(4.0)),
                rgba((PRIMARY << 8) | 0x10),
                Edges::all(px(1.5)),
                rgb(PRIMARY),
                BorderStyle::Solid,
            ));
        }
        paint_wrapped_text(
            text_bounds,
            &display_title,
            flow.effective_title_font(),
            (flow.effective_title_font_size() * camera.zoom) as f32,
            if flow.effective_title_bold() {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            title_color,
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Code text (editable font/size/bold, right-aligned & wrapped; hidden while editing inline)
    if editing_field != Some(template.code_field) {
        let code_empty = header_metrics.code_lines.is_empty();
        let display_code = if code_empty {
            "Code".to_owned()
        } else {
            header_metrics.code_lines.join("\n")
        };
        let code_color = if code_empty {
            rgb(DISABLED_FOREGROUND).into()
        } else {
            color_ink()
        };
        let code_bounds = rect_to_screen(viewport, camera, frame.code);
        let pad_right = px((16.0 * camera.zoom) as f32);
        let text_bounds = Bounds::new(
            code_bounds.origin,
            size(
                (code_bounds.size.width - pad_right).max(px(10.0)),
                code_bounds.size.height,
            ),
        );
        if selected_header_field == Some(template.code_field) {
            window.paint_quad(quad(
                Bounds::new(
                    point(
                        code_bounds.origin.x + px(4.0),
                        code_bounds.origin.y + px(4.0),
                    ),
                    size(
                        (code_bounds.size.width - px(8.0)).max(px(12.0)),
                        (code_bounds.size.height - px(8.0)).max(px(12.0)),
                    ),
                ),
                Corners::all(px(4.0)),
                rgba((PRIMARY << 8) | 0x10),
                Edges::all(px(1.5)),
                rgb(PRIMARY),
                BorderStyle::Solid,
            ));
        }
        paint_wrapped_text(
            text_bounds,
            &display_code,
            flow.effective_code_font(),
            (flow.effective_code_font_size() * camera.zoom) as f32,
            if flow.effective_code_bold() {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            code_color,
            TextAlign::Right,
            window,
            cx,
        );
    }

    // Swimlanes
    for (idx, lane) in frame.lanes.iter().enumerate() {
        let lane_bounds = rect_to_screen(viewport, camera, lane.rect);
        window.paint_quad(quad(
            lane_bounds,
            Corners::all(px(0.0)),
            color_paper(),
            Edges::all(stroke),
            color_frame_line(),
            BorderStyle::Solid,
        ));

        // Lane header box
        let header_bounds = rect_to_screen(viewport, camera, lane.header);
        window.paint_quad(quad(
            header_bounds,
            Corners::all(px(0.0)),
            color_paper(),
            Edges::all(stroke),
            color_frame_line(),
            BorderStyle::Solid,
        ));

        // Bottom-to-top vertical lane header via rotated SVG (hidden during horizontal inline edit)
        if editing_lane != Some(lane.id.as_str()) && !lane.name.is_empty() {
            let (font, size, bold) =
                flow.lanes
                    .get(idx)
                    .map_or((LANE_FONT, LANE_FONT_SIZE, true), |l| {
                        (
                            l.effective_font(),
                            l.effective_font_size(),
                            l.effective_bold(),
                        )
                    });
            paint_vertical_lane_header(
                header_bounds,
                &lane.name,
                font,
                size,
                bold,
                camera.zoom,
                window,
                cx,
            );
        }

        // Dashed grey divider at the top of the lane body (matching Visio/draw.io FRAME_STROKE)
        let div_start = to_screen(
            viewport,
            camera,
            Point::new(lane.header.right(), lane.rect.y),
        );
        let div_end = to_screen(viewport, camera, Point::new(lane.rect.right(), lane.rect.y));
        let dash_on = px((5.0 * camera.zoom).max(2.0) as f32);
        let dash_off = px((3.5 * camera.zoom).max(2.0) as f32);
        let mut pb = PathBuilder::stroke(px((FRAME_STROKE * camera.zoom).max(1.25) as f32))
            .dash_array(&[dash_on, dash_off]);
        pb.move_to(div_start);
        pb.line_to(div_end);
        if let Ok(path) = pb.build() {
            window.paint_path(path, color_lane_divider());
        }
    }
}

/// Paint Visio-style swimlane ownership/drop-target green borders, selected-lane grey border
/// with bottom divider resize pill, and orange horizontal lane insertion bar during drag.
pub(super) fn paint_swimlane_overlays(
    viewport: Bounds<Pixels>,
    camera: Camera,
    frame: &Frame,
    selected_lane: Option<&str>,
    active_container_lanes: &HashSet<String>,
    dragging_over_lane: bool,
    lane_insert_index: Option<usize>,
    window: &mut Window,
) {
    // 1. Visio green container-membership / drag-target highlight border
    for lane in &frame.lanes {
        if !active_container_lanes.contains(&lane.id) {
            continue;
        }
        let lane_bounds = rect_to_screen(viewport, camera, lane.rect);
        let fill_tint = if dragging_over_lane {
            rgba((CONTAINER_ACTIVE << 8) | 0x14).into()
        } else {
            gpui::transparent_black()
        };
        window.paint_quad(quad(
            lane_bounds,
            Corners::all(px(0.0)),
            fill_tint,
            Edges::all(px(2.5)),
            rgb(CONTAINER_ACTIVE),
            BorderStyle::Solid,
        ));
    }

    // 2. Selected swimlane bold neutral-grey border (lane height is auto-computed from grid tracks)
    if let Some(sel_id) = selected_lane
        && let Some(lane) = frame.lanes.iter().find(|l| l.id == sel_id)
    {
        let lane_bounds = rect_to_screen(viewport, camera, lane.rect);
        window.paint_quad(quad(
            lane_bounds,
            Corners::all(px(0.0)),
            gpui::transparent_black(),
            Edges::all(px(2.5)),
            rgb(LANE_SELECTED),
            BorderStyle::Solid,
        ));
    }

    // 3. Visio-style horizontal orange insertion bar when reordering or inserting a swimlane
    if let Some(insert_idx) = lane_insert_index
        && !frame.lanes.is_empty()
    {
        let seam_y = if insert_idx >= frame.lanes.len() {
            frame.lanes[frame.lanes.len() - 1].rect.bottom()
        } else {
            frame.lanes[insert_idx].rect.y
        };
        let left = to_screen(viewport, camera, Point::new(0.0, seam_y));
        let right = to_screen(viewport, camera, Point::new(frame.width, seam_y));
        let bar_h = px(3.0);
        window.paint_quad(fill(
            Bounds::new(
                point(left.x, left.y - bar_h * 0.5),
                size((right.x - left.x).max(px(4.0)), bar_h),
            ),
            rgb(LANE_INSERT),
        ));
        let cap_r = px(4.5);
        for cap_pt in [left, right] {
            window.paint_quad(quad(
                Bounds::new(
                    point(cap_pt.x - cap_r, cap_pt.y - cap_r),
                    size(cap_r * 2.0, cap_r * 2.0),
                ),
                Corners::all(cap_r),
                rgb(LANE_INSERT),
                Edges::all(px(1.0)),
                color_paper(),
                BorderStyle::Solid,
            ));
        }
    }
}

/// Render a lane name reading bottom-to-top using an inline SVG rotated -90 degrees.
#[allow(clippy::too_many_arguments)]
fn paint_vertical_lane_header(
    header_bounds: Bounds<Pixels>,
    name: &str,
    font: &str,
    base_font_size: f64,
    bold: bool,
    zoom: f64,
    window: &mut Window,
    cx: &mut App,
) {
    let w_screen = f32::from(header_bounds.size.width);
    let h_screen = f32::from(header_bounds.size.height);
    if w_screen < 6.0 || h_screen < 6.0 {
        return;
    }

    let svg_w = (h_screen - (12.0 * zoom as f32)).max(12.0);
    let svg_h = (w_screen - (8.0 * zoom as f32)).max(12.0);
    let font_size = (base_font_size * zoom).clamp(6.0, 96.0);
    let weight = if bold { "700" } else { "400" };

    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{svg_w:.1}" height="{svg_h:.1}" viewBox="0 0 {svg_w:.1} {svg_h:.1}"><text x="{cx:.1}" y="{cy:.1}" fill="black" font-family="{font_esc}, Carlito, DejaVu Sans, sans-serif" font-size="{font_size:.2}" font-weight="{weight}" text-anchor="middle" dominant-baseline="central">{text}</text></svg>"#,
        cx = svg_w / 2.0,
        cy = svg_h / 2.0,
        font_esc = xml_escape(font),
        text = xml_escape(name),
    );

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    svg.hash(&mut hasher);
    let cache_key = SharedString::from(format!("lane-hdr-{:x}", hasher.finish()));

    let center = header_bounds.center();
    let svg_bounds = Bounds::new(
        point(center.x - px(svg_w / 2.0), center.y - px(svg_h / 2.0)),
        size(px(svg_w), px(svg_h)),
    );
    let sf = window.scale_factor();
    let transform = TransformationMatrix::unit()
        .translate(center.scale(sf))
        .rotate(radians(-FRAC_PI_2))
        .translate(point(-center.x, -center.y).scale(sf));

    let _ = window.paint_svg(
        svg_bounds,
        cache_key,
        Some(svg.as_bytes()),
        transform,
        color_ink(),
        cx,
    );
}

/// Paint a subtle interactive canvas-only cue inside the empty top-left logo box so users know
/// they can click to add a custom logo (exports leave the logo box completely blank).
fn paint_empty_logo_placeholder(
    logo_box_bounds: Bounds<Pixels>,
    zoom: f64,
    hovered: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let inset = (6.0 * zoom).clamp(3.0, 10.0) as f32;
    let inner_w = f32::from(logo_box_bounds.size.width) - inset * 2.0;
    let inner_h = f32::from(logo_box_bounds.size.height) - inset * 2.0;
    if inner_w < 24.0 || inner_h < 14.0 {
        return;
    }

    let inner = Bounds::new(
        point(
            logo_box_bounds.origin.x + px(inset),
            logo_box_bounds.origin.y + px(inset),
        ),
        size(px(inner_w), px(inner_h)),
    );
    let bg = if hovered {
        rgb(ACCENT).into()
    } else {
        gpui::transparent_black()
    };
    let border = if hovered {
        rgb(ACCENT_BORDER)
    } else {
        rgb(BORDER)
    };
    window.paint_quad(quad(
        inner,
        Corners::all(px((RADIUS_SM * zoom as f32).clamp(2.0, 6.0))),
        bg,
        Edges::all(px(1.0)),
        border,
        BorderStyle::Dashed,
    ));

    let text_color = if hovered {
        rgb(ACCENT_FOREGROUND).into()
    } else {
        rgb(SLIDER_TRACK).into()
    };
    let font_size = (11.0 * zoom as f32).clamp(8.5, 13.5);
    paint_wrapped_text(
        inner,
        "Add logo",
        UI_FONT_FAMILY,
        font_size,
        FontWeight::MEDIUM,
        text_color,
        TextAlign::Center,
        window,
        cx,
    );
}
