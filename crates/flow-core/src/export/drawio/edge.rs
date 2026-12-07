//! Draw.io edge (`mxCell edge="1"`) serialization with beside-the-line label offsets,
//! overlap-aware label background, and Simpul metadata round-tripping.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Cursor;

use quick_xml::Writer;
use quick_xml::events::attributes::Attribute;
use quick_xml::name::QName;

use crate::geometry::ComputedLayout;
use crate::line_label::{
    estimate_line_label_box, label_overlaps_path, line_label_center_with_offset, line_label_point,
};
use crate::model::{Flow, Point, Side, Step, StepKind, Waypoint};
use crate::style::PAPER;

use super::write::{
    escape_xml_attr_multiline, fraction, line_style, num, safe_drawio_display_font,
    simpul_text_style_attrs,
};

pub(super) fn write_edges(
    w: &mut Writer<Cursor<Vec<u8>>>,
    flow: &Flow,
    layout: &ComputedLayout,
    steps: &HashMap<&str, &Step>,
    paths: &[Vec<Point>],
    left_gutter: f64,
) -> std::io::Result<()> {
    let edge_base = line_style();
    for (index, line) in flow.lines.iter().enumerate() {
        let (Some(from), Some(to)) = (
            steps.get(line.from.step.as_str()),
            steps.get(line.to.step.as_str()),
        ) else {
            continue;
        };
        let path = &paths[index];
        let (from_side, to_side) = layout
            .resolved_ends
            .get(index)
            .copied()
            .unwrap_or((Side::Right, Side::Left));
        let (from_frac, to_frac) = layout
            .resolved_anchors
            .get(index)
            .copied()
            .unwrap_or((0.5, 0.5));
        let (exit_x, exit_y) = step_fraction(from.kind, from_side, from_frac);
        let (entry_x, entry_y) = step_fraction(to.kind, to_side, to_frac);
        let from_override = line
            .from
            .side
            .map_or_else(String::new, |s| format!("simpulFromSide={};", s.as_str()));
        let to_override = line
            .to
            .side
            .map_or_else(String::new, |s| format!("simpulToSide={};", s.as_str()));
        let from_anchor_attr = line
            .from
            .anchor
            .map_or_else(String::new, |a| format!("simpulFromAnchor={a};"));
        let to_anchor_attr = line
            .to
            .anchor
            .map_or_else(String::new, |a| format!("simpulToAnchor={a};"));
        let via_override = Waypoint::encode_list(&line.via, '|')
            .map_or_else(String::new, |v| format!("simpulVia={v};"));
        let label_offset_attr = line.label_offset.map_or_else(String::new, |wp| {
            format!("simpulLabelOffset={};", wp.encode_one())
        });
        let bold = line.effective_bold();
        let bold_part = if bold { "fontStyle=1;" } else { "" };
        let custom_text = simpul_text_style_attrs(&line.style);

        let label_placement = line.label.as_deref().and_then(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            let (est_w, est_h) = estimate_line_label_box(trimmed, line.effective_font_size(), bold);
            let base = line_label_point(path)?;
            let center = line_label_center_with_offset(path, est_w, est_h, line.label_offset)?;
            let overlaps = label_overlaps_path(path, center, est_w, est_h);
            Some((
                num(label_relative_x(path)),
                num(center.x - base.x),
                num(center.y - base.y),
                overlaps,
            ))
        });

        let label_bg_part = match label_placement {
            Some((_, _, _, true)) => format!("labelBackgroundColor={PAPER};"),
            Some((_, _, _, false)) => "labelBackgroundColor=none;".to_owned(),
            None => String::new(),
        };

        let edge_style = format!(
            "{edge_base}{label_bg_part}fontFamily={};fontSize={};{bold_part}exitX={};exitY={};exitDx=0;exitDy=0;entryX={};entryY={};entryDx=0;entryDy=0;{from_override}{to_override}{from_anchor_attr}{to_anchor_attr}{via_override}{label_offset_attr}{custom_text}",
            safe_drawio_display_font(line.effective_font()),
            num(line.effective_font_size()),
            num(exit_x),
            num(exit_y),
            num(entry_x),
            num(entry_y),
        );
        let cell_id = format!("line-{}", line.id);
        let src_id = format!("step-{}", from.id);
        let tgt_id = format!("step-{}", to.id);
        let label_val = escape_xml_attr_multiline(line.label.as_deref().unwrap_or(""));
        let waypoints: &[Point] = if path.len() > 2 {
            &path[1..path.len() - 1]
        } else {
            &[]
        };

        w.create_element("mxCell")
            .with_attribute(("id", cell_id.as_str()))
            .with_attribute(Attribute {
                key: QName(b"value"),
                value: Cow::Borrowed(label_val.as_bytes()),
            })
            .with_attributes([
                ("style", edge_style.as_str()),
                ("edge", "1"),
                ("parent", "1"),
                ("source", src_id.as_str()),
                ("target", tgt_id.as_str()),
            ])
            .write_inner_content(|w| {
                let mut geom = w.create_element("mxGeometry");
                if let Some((ref lx, _, _, _)) = label_placement {
                    geom = geom.with_attribute(("x", lx.as_str()));
                }
                geom.with_attributes([("relative", "1"), ("as", "geometry")])
                    .write_inner_content(|w| {
                        w.create_element("Array")
                            .with_attribute(("as", "points"))
                            .write_inner_content(|w| {
                                for pt in waypoints {
                                    let px_s = num(pt.x + left_gutter);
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
                        if let Some((_, ref ox, ref oy, _)) = label_placement {
                            w.create_element("mxPoint")
                                .with_attributes([
                                    ("x", ox.as_str()),
                                    ("y", oy.as_str()),
                                    ("as", "offset"),
                                ])
                                .write_empty()?;
                        }
                        Ok(())
                    })?;
                Ok(())
            })?;
    }
    Ok(())
}

fn label_relative_x(path: &[Point]) -> f64 {
    let lengths: Vec<f64> = path
        .windows(2)
        .map(|pair| (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y))
        .collect();
    let total: f64 = lengths.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    let first = lengths.first().copied().unwrap_or(0.0);
    let along = 20.0_f64.min(first / 2.0);
    -1.0 + (2.0 * along) / total
}

fn step_fraction(kind: StepKind, side: Side, at: f64) -> (f64, f64) {
    if kind != StepKind::Decision {
        return fraction(side, at);
    }
    let off = (0.5 - at).abs();
    match side {
        Side::Left => (off, at),
        Side::Right => (1.0 - off, at),
        Side::Top => (at, off),
        Side::Bottom => (at, 1.0 - off),
    }
}
