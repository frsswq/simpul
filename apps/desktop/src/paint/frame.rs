//! Template frame, swimlanes, vertical lane headers, and Visio-style lane selection/container overlays.

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, OnceLock};

use flow_core::style::{
    CODE_FONT_SIZE, FRAME_STROKE, LANE_FONT, LANE_FONT_SIZE, TITLE_FONT, TITLE_FONT_SIZE,
};
use flow_core::{
    Flow, FlowLogo, Frame, Point, decode_logo_png_base64, logo_fit_rect, logo_place, logo_svg,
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
use crate::theme::{CONTAINER_ACTIVE, DISABLED_FOREGROUND, LANE_INSERT, LANE_SELECTED};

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

    // Brand logo (default vector, custom raster PNG, or hidden)
    match &flow.logo {
        None => {
            let mark = logo_place(frame.logo, &template.logo);
            let mark_bounds = rect_to_screen(viewport, camera, mark);
            let logo_xml = logo_svg(&template.logo);
            let _ = window.paint_svg(
                mark_bounds,
                SharedString::from("brand-template-logo"),
                Some(logo_xml.as_bytes()),
                TransformationMatrix::unit(),
                color_logo(),
                cx,
            );
        }
        Some(FlowLogo::Hidden) => {}
        Some(FlowLogo::Png {
            width,
            height,
            data_base64,
        }) => {
            if let Some(render_img) = cached_custom_logo(data_base64, cx) {
                let mark = logo_fit_rect(frame.logo, f64::from(*width), f64::from(*height));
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
        }
    }

    // Title text (Georgia 18 px bold centered; hidden while editing inline)
    if editing_field != Some(template.title_field) {
        let title = flow
            .fields
            .get(template.title_field)
            .map_or("", String::as_str);
        let (display_title, title_color) = if title.is_empty() {
            ("Click to add title", rgb(DISABLED_FOREGROUND).into())
        } else {
            (title, color_ink())
        };
        let pad_left = (frame.logo.width + 40.0) * camera.zoom;
        let pad_right = (frame.code.width + 40.0) * camera.zoom;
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
        paint_wrapped_text(
            text_bounds,
            display_title,
            TITLE_FONT,
            (TITLE_FONT_SIZE * camera.zoom) as f32,
            FontWeight::BOLD,
            title_color,
            TextAlign::Center,
            window,
            cx,
        );
    }

    // Code text (Georgia 17 px bold right-aligned, no border; hidden while editing inline)
    if editing_field != Some(template.code_field) {
        let code = flow
            .fields
            .get(template.code_field)
            .map_or("", String::as_str);
        let (display_code, code_color) = if code.is_empty() {
            ("Code", rgb(DISABLED_FOREGROUND).into())
        } else {
            (code, color_ink())
        };
        let code_bounds = rect_to_screen(viewport, camera, frame.code);
        let pad_right = px((20.0 * camera.zoom) as f32);
        let text_bounds = Bounds::new(
            code_bounds.origin,
            size(
                (code_bounds.size.width - pad_right).max(px(10.0)),
                code_bounds.size.height,
            ),
        );
        paint_wrapped_text(
            text_bounds,
            display_code,
            TITLE_FONT,
            (CODE_FONT_SIZE * camera.zoom) as f32,
            FontWeight::BOLD,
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

        // 1 px dashed grey divider at the top of the lane body (Rule A6)
        let div_start = to_screen(
            viewport,
            camera,
            Point::new(lane.header.right(), lane.rect.y),
        );
        let div_end = to_screen(viewport, camera, Point::new(lane.rect.right(), lane.rect.y));
        let dash_on = px((5.0 * camera.zoom).max(2.0) as f32);
        let dash_off = px((3.5 * camera.zoom).max(2.0) as f32);
        let mut pb = PathBuilder::stroke(px((1.0 * camera.zoom).max(1.0) as f32))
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
