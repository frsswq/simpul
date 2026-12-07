//! Split-page Visio `.vsdx` helpers: page-header title formatting, native 5-vertex
//! Off-Page Reference pentagon shapes with connection points, `"p. N"` labels, and glued
//! `Dynamic connector` arrows.

use std::collections::HashMap;

use crate::geometry::ComputedLayout;
use crate::model::{Flow, Point, Rect, Side};
use crate::pagination::{
    OffPageConnector, OffPageDirection, compute_opc_layouts, encode_page_breaks, is_opc_on_right,
    opc_gutters,
};
use crate::style::{FONT, INK, PAPER, PX_PER_INCH, STROKE};
use crate::template::Template;

use super::VsdxError;
use super::geometry::{
    Align, Glue, GlueTarget, Margins, RowKind, ShapeStyle, write_common_style, write_connections,
    write_properties, write_text_elem,
};
use super::package::{MasterInfo, XmlWriter, write_cell_num, write_cell_str};
use super::page::PageWriter;

pub(super) struct VsdxSplitPageContext<'a> {
    pub(super) page_number: usize,
    pub(super) total_pages: usize,
    pub(super) connectors: &'a [OffPageConnector],
}

pub(super) fn split_page_title(base_title: &str, page_number: usize, total_pages: usize) -> String {
    let trimmed = base_title.trim();
    if trimmed.is_empty() {
        format!("Page {page_number} of {total_pages}")
    } else {
        format!("{trimmed} - Page {page_number} of {total_pages}")
    }
}

/// Shift and widen a page's `ComputedLayout` by the Off-Page Connector gutters on a split page.
pub(super) fn expand_split_layout(
    unshifted: &ComputedLayout,
    split_ctx: Option<&VsdxSplitPageContext<'_>>,
) -> (ComputedLayout, f64) {
    let (left_gutter, right_gutter) =
        split_ctx.map_or((0.0, 0.0), |ctx| opc_gutters(ctx.connectors));
    let mut layout = unshifted.clone();
    if left_gutter > 0.0 || right_gutter > 0.0 {
        layout.frame.width += left_gutter + right_gutter;
        layout.frame.title.width = layout.frame.width;
        layout.frame.code.x = layout.frame.width - layout.frame.code.width;
        for lane in &mut layout.frame.lanes {
            lane.rect.width = layout.frame.width;
        }
        if left_gutter > 0.0 {
            for rect in layout.step_rects.values_mut() {
                rect.x += left_gutter;
            }
            for path in &mut layout.line_paths {
                for pt in path {
                    pt.x += left_gutter;
                }
            }
        }
    }
    (layout, left_gutter)
}

/// Build the diagram-level `CFF Container` custom properties for a full or split Visio page.
pub(super) fn build_cff_props(
    flow: &Flow,
    template: &Template,
    is_split_page: bool,
) -> Vec<(String, String)> {
    let mut props: Vec<(String, String)> = vec![
        ("SimpulFlowId".to_owned(), flow.id.clone()),
        ("SimpulTemplate".to_owned(), flow.template.clone()),
    ];
    if is_split_page {
        props.push(("SimpulSplitPage".to_owned(), "1".to_owned()));
    }
    if let Some(encoded) = encode_page_breaks(flow.page_breaks.as_deref()) {
        props.push(("SimpulPageBreaks".to_owned(), encoded));
    }
    if let Some(h) = flow.spacing.horizontal {
        props.push(("SimpulSpacingH".to_owned(), h.to_string()));
    }
    if let Some(v) = flow.spacing.vertical {
        props.push(("SimpulSpacingV".to_owned(), v.to_string()));
    }
    if let Some(ml) = flow.spacing.left_margin {
        props.push(("SimpulMarginL".to_owned(), ml.to_string()));
    }
    if let Some(mr) = flow.spacing.right_margin {
        props.push(("SimpulMarginR".to_owned(), mr.to_string()));
    }
    if let Some(cg) = flow.spacing.encode_col_gaps() {
        props.push(("SimpulColGaps".to_owned(), cg));
    }
    if let Some(rg) = flow.spacing.encode_row_gaps() {
        props.push(("SimpulRowGaps".to_owned(), rg));
    }
    if let Some(ls) = flow.logo_scale_pct {
        props.push(("SimpulLogoScale".to_owned(), ls.to_string()));
    }
    if let Some(ref font) = flow.title_style.font {
        props.push(("SimpulTitleFont".to_owned(), font.clone()));
    }
    if let Some(size) = flow.title_style.size {
        props.push(("SimpulTitleFontSize".to_owned(), size.to_string()));
    }
    if let Some(bold) = flow.title_style.bold {
        props.push((
            "SimpulTitleBold".to_owned(),
            if bold { "1" } else { "0" }.to_owned(),
        ));
    }
    for (key, val) in &flow.fields {
        if key != template.title_field && key != template.code_field {
            props.push((format!("SimpulField_{key}"), val.clone()));
        }
    }
    props
}

/// Emit native Visio Off-Page Reference pentagon shapes, `"p. N"` target-page captions,
/// and glued `Dynamic connector` arrows for a split page.
pub(super) fn emit_vsdx_off_page_connectors(
    page: &mut PageWriter,
    flow: &Flow,
    unshifted_layout: &ComputedLayout,
    connectors: &[OffPageConnector],
    frame_width: f64,
    left_gutter: f64,
    step_sheet_by_id: &HashMap<&str, usize>,
    connector_master: &MasterInfo,
    alloc: &mut impl FnMut() -> usize,
) -> Result<(), VsdxError> {
    if connectors.is_empty() {
        return Ok(());
    }
    let badges = compute_opc_layouts(flow, unshifted_layout, connectors, frame_width, left_gutter);

    for (opc, badge) in connectors.iter().zip(badges.iter()) {
        let Some(&step_sheet) = step_sheet_by_id.get(opc.local_step_id.as_str()) else {
            continue;
        };
        let opc_sheet = alloc();
        let ref_sheet = alloc();
        let line_sheet = alloc();

        let on_right = is_opc_on_right(opc);
        let (from_glue, to_glue) = match (opc.direction, on_right) {
            (OffPageDirection::Outgoing, true) => (
                Glue {
                    sheet: step_sheet,
                    target: GlueTarget::ConnectionRow(super::connection_row(Side::Right)),
                },
                Glue {
                    sheet: opc_sheet,
                    target: GlueTarget::ConnectionRow(0),
                },
            ),
            (OffPageDirection::Outgoing, false) => (
                Glue {
                    sheet: step_sheet,
                    target: GlueTarget::ConnectionRow(super::connection_row(Side::Left)),
                },
                Glue {
                    sheet: opc_sheet,
                    target: GlueTarget::ConnectionRow(1),
                },
            ),
            (OffPageDirection::Incoming, false) => (
                Glue {
                    sheet: opc_sheet,
                    target: GlueTarget::ConnectionRow(1),
                },
                Glue {
                    sheet: step_sheet,
                    target: GlueTarget::ConnectionRow(super::connection_row(Side::Left)),
                },
            ),
            (OffPageDirection::Incoming, true) => (
                Glue {
                    sheet: opc_sheet,
                    target: GlueTarget::ConnectionRow(0),
                },
                Glue {
                    sheet: step_sheet,
                    target: GlueTarget::ConnectionRow(super::connection_row(Side::Right)),
                },
            ),
        };

        // Emit connector before the badge so arrow endpoints render cleanly behind the pentagon.
        page.line(
            line_sheet,
            &badge.connector_path,
            from_glue,
            to_glue,
            connector_master,
            badge.line_label.as_deref(),
            None,
            FONT,
            12.0,
            false,
            None,
            &[("SimpulRole", "off-page-edge")],
        )?;

        page.pentagon_shape(
            opc_sheet,
            badge.badge_rect,
            &badge.pentagon,
            &badge.tag,
            opc.is_forward,
        )?;

        page.box_shape(
            ref_sheet,
            Rect::new(
                badge.page_ref_center.x - 24.0,
                badge.page_ref_center.y - 7.5,
                48.0,
                15.0,
            ),
            &ShapeStyle {
                fill: None,
                line: None,
                text: Some(&badge.page_ref),
                font: FONT,
                size: 8.5,
                bold: false,
                align: Align::Center,
                margins: Margins::default(),
                props: &[("SimpulRole", "off-page-ref")],
                ..ShapeStyle::default()
            },
        )?;
    }

    Ok(())
}

/// Emit a native Visio 5-vertex closed pentagon `Shape` (`NameU="Off-page reference"`) with
/// Left (`IX="0"`) and Right (`IX="1"`) connection points so Visio connectors glue natively.
pub(super) fn write_pentagon_shape(
    w: &mut XmlWriter,
    id: usize,
    rect: Rect,
    pentagon: &[Point; 5],
    pin: Point,
    tag: &str,
    is_forward: bool,
) -> Result<(), VsdxError> {
    let width = rect.width / PX_PER_INCH;
    let height = rect.height / PX_PER_INCH;
    let id_s = id.to_string();
    let margins = if is_forward {
        Margins {
            left: Some(0.0),
            right: Some(7.0),
            top: Some(0.0),
            bottom: Some(0.0),
        }
    } else {
        Margins {
            left: Some(7.0),
            right: Some(0.0),
            top: Some(0.0),
            bottom: Some(0.0),
        }
    };
    let style = ShapeStyle {
        fill: Some(PAPER),
        line: Some(INK),
        weight: STROKE,
        text: Some(tag),
        font: FONT,
        size: 10.0,
        bold: true,
        align: Align::Center,
        margins,
        props: &[("SimpulRole", "off-page-connector")],
        ..ShapeStyle::default()
    };
    let connections = [
        Point::new(0.0, rect.height / 2.0),
        Point::new(rect.width, rect.height / 2.0),
    ];

    w.create_element("Shape")
        .with_attributes([
            ("ID", id_s.as_str()),
            ("NameU", "Off-page reference"),
            ("Name", "Off-page reference"),
            ("Type", "Shape"),
        ])
        .write_inner_content(|w| {
            write_cell_num(w, "PinX", pin.x, None)?;
            write_cell_num(w, "PinY", pin.y, None)?;
            write_cell_num(w, "Width", width, None)?;
            write_cell_num(w, "Height", height, None)?;
            write_cell_num(w, "LocPinX", width / 2.0, None)?;
            write_cell_num(w, "LocPinY", height / 2.0, None)?;
            write_common_style(w, &style)?;
            write_cell_str(w, "LayerMember", "0", None)?;
            write_properties(w, style.props)?;
            write_connections(w, rect, width, height, &connections)?;
            w.create_element("Section")
                .with_attributes([("N", "Geometry"), ("IX", "0")])
                .write_inner_content(|w| {
                    write_cell_num(w, "NoFill", 0.0, None)?;
                    write_cell_num(w, "NoLine", 0.0, None)?;
                    write_cell_num(w, "NoShow", 0.0, None)?;
                    write_cell_num(w, "NoSnap", 0.0, None)?;
                    write_cell_num(w, "NoQuickDrag", 0.0, None)?;
                    for idx in 0..=5 {
                        let pt = pentagon[idx % 5];
                        let lx = (pt.x - rect.x) / PX_PER_INCH;
                        let ly = (rect.bottom() - pt.y) / PX_PER_INCH;
                        let kind = if idx == 0 {
                            RowKind::Move
                        } else {
                            RowKind::Line
                        };
                        let ix_s = (idx + 1).to_string();
                        w.create_element("Row")
                            .with_attributes([("T", kind.as_str()), ("IX", ix_s.as_str())])
                            .write_inner_content(|w| {
                                write_cell_num(w, "X", lx, None)?;
                                write_cell_num(w, "Y", ly, None)?;
                                Ok(())
                            })?;
                    }
                    Ok(())
                })?;
            write_text_elem(w, Some(tag))?;
            Ok(())
        })?;
    Ok(())
}
