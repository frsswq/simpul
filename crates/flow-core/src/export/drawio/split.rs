//! Split-page draw.io helpers: page-header title formatting and native `shape=offPageConnector`
//! pentagons, `"p. N"` target-page labels, and glued orthogonal connectors.

use std::borrow::Cow;
use std::io::Cursor;

use quick_xml::Writer;
use quick_xml::events::attributes::Attribute;
use quick_xml::name::QName;

use crate::geometry::ComputedLayout;
use crate::model::{Flow, Point, Side};
use crate::pagination::{OffPageConnector, OffPageDirection, compute_opc_layouts, is_opc_on_right};
use crate::style::{FONT, INK, PAPER, STROKE};

use super::write::{escape_xml_attr_multiline, fraction, line_style, num, write_vertex};

pub(super) struct SplitPageContext<'a> {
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

/// Emit native draw.io `shape=offPageConnector` pentagons, `"p. N"` page-reference captions,
/// and glued orthogonal connectors for every page-crossing edge on a split page.
pub(super) fn write_drawio_off_page_connectors(
    w: &mut Writer<Cursor<Vec<u8>>>,
    flow: &Flow,
    layout: &ComputedLayout,
    connectors: &[OffPageConnector],
    frame_width: f64,
    left_gutter: f64,
) -> std::io::Result<()> {
    if connectors.is_empty() {
        return Ok(());
    }
    let badges = compute_opc_layouts(flow, layout, connectors, frame_width, left_gutter);
    let edge_base = line_style();

    for (idx, (opc, badge)) in connectors.iter().zip(badges.iter()).enumerate() {
        let opc_id = format!("opc-{idx}");
        let ref_id = format!("opc-ref-{idx}");
        let edge_id = format!("opc-line-{idx}");
        let step_id = format!("step-{}", opc.local_step_id);

        // Native draw.io `shape=offPageConnector` (default points south; `direction=north` points
        // right for forward flow, `direction=south` points left for return flow).
        let (dir, sp_left, sp_right) = if opc.is_forward {
            ("north", 4, 12)
        } else {
            ("south", 12, 4)
        };
        let opc_style = format!(
            "shape=offPageConnector;rounded=0;size=0.5;whiteSpace=wrap;html=1;strokeWidth={STROKE};fillColor={PAPER};strokeColor={INK};fontFamily={FONT};fontSize=14;fontStyle=1;align=center;verticalAlign=middle;direction={dir};spacingLeft={sp_left};spacingRight={sp_right};simpulRole=off-page-connector;"
        );
        write_vertex(
            w,
            &opc_id,
            "1",
            &badge.tag,
            &opc_style,
            badge.badge_rect.x,
            badge.badge_rect.y,
            badge.badge_rect.width,
            badge.badge_rect.height,
        )?;

        let ref_style = format!(
            "text;html=0;strokeColor=none;fillColor=none;align=center;verticalAlign=top;fontFamily={FONT};fontSize=10;fontStyle=2;simpulRole=off-page-ref;"
        );
        write_vertex(
            w,
            &ref_id,
            "1",
            &badge.page_ref,
            &ref_style,
            badge.page_ref_center.x - 24.0,
            badge.page_ref_center.y - 7.5,
            48.0,
            16.0,
        )?;

        let on_right = is_opc_on_right(opc);
        let (src_id, tgt_id, from_side, to_side) = match (opc.direction, on_right) {
            (OffPageDirection::Outgoing, true) => {
                (step_id.as_str(), opc_id.as_str(), Side::Right, Side::Left)
            }
            (OffPageDirection::Outgoing, false) => {
                (step_id.as_str(), opc_id.as_str(), Side::Left, Side::Right)
            }
            (OffPageDirection::Incoming, false) => {
                (opc_id.as_str(), step_id.as_str(), Side::Right, Side::Left)
            }
            (OffPageDirection::Incoming, true) => {
                (opc_id.as_str(), step_id.as_str(), Side::Left, Side::Right)
            }
        };
        let (exit_x, exit_y) = fraction(from_side, 0.5);
        let (entry_x, entry_y) = fraction(to_side, 0.5);
        let edge_style = format!(
            "{edge_base}fontFamily={FONT};fontSize=12;exitX={};exitY={};exitDx=0;exitDy=0;entryX={};entryY={};entryDx=0;entryDy=0;simpulRole=off-page-edge;",
            num(exit_x),
            num(exit_y),
            num(entry_x),
            num(entry_y),
        );
        let label_val = escape_xml_attr_multiline(badge.line_label.as_deref().unwrap_or(""));
        let waypoints: &[Point] = if badge.connector_path.len() > 2 {
            &badge.connector_path[1..badge.connector_path.len() - 1]
        } else {
            &[]
        };

        w.create_element("mxCell")
            .with_attribute(("id", edge_id.as_str()))
            .with_attribute(Attribute {
                key: QName(b"value"),
                value: Cow::Borrowed(label_val.as_bytes()),
            })
            .with_attributes([
                ("style", edge_style.as_str()),
                ("edge", "1"),
                ("parent", "1"),
                ("source", src_id),
                ("target", tgt_id),
            ])
            .write_inner_content(|w| {
                w.create_element("mxGeometry")
                    .with_attributes([("relative", "1"), ("as", "geometry")])
                    .write_inner_content(|w| {
                        w.create_element("Array")
                            .with_attribute(("as", "points"))
                            .write_inner_content(|w| {
                                for pt in waypoints {
                                    let px_s = num(pt.x);
                                    let py_s = num(pt.y);
                                    w.create_element("mxPoint")
                                        .with_attributes([
                                            ("x", px_s.as_str()),
                                            ("y", py_s.as_str()),
                                        ])
                                        .write_empty()?;
                                }
                                Ok(())
                            })?;
                        Ok(())
                    })?;
                Ok(())
            })?;
    }
    Ok(())
}
