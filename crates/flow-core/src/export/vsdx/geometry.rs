//! Visio `ShapeSheet` XML cell/section helpers, box geometry, and connector path padding.

use quick_xml::events::BytesText;

use crate::model::{Point, Rect};
use crate::style::{FONT, INK, PAPER, PX_PER_INCH, STEP_FONT_SIZE, STROKE};

use super::package::{XmlWriter, num, write_cell_num, write_cell_str};

#[derive(Debug, Clone, Copy)]
pub(super) enum GlueTarget {
    /// Static point-to-point glue to a specific `<Connection>` row (`0..=3`).
    ConnectionRow(usize),
    /// Dynamic shape-to-shape glue (`_WALKGLUE`, `ToCell="PinX"`, `ToPart="3"`).
    Dynamic,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Glue {
    pub sheet: usize,
    pub target: GlueTarget,
}

pub(super) struct ConnectRecord {
    pub from_sheet: usize,
    pub from_cell: &'static str,
    pub from_part: usize,
    pub to_sheet: usize,
    pub target: GlueTarget,
}

pub(super) fn write_connects(w: &mut XmlWriter, connects: &[ConnectRecord]) -> std::io::Result<()> {
    if connects.is_empty() {
        return Ok(());
    }
    w.create_element("Connects").write_inner_content(|w| {
        for rec in connects {
            let from_s = rec.from_sheet.to_string();
            let from_p = rec.from_part.to_string();
            let to_s = rec.to_sheet.to_string();
            let (to_cell, to_p) = match rec.target {
                GlueTarget::ConnectionRow(row) => {
                    (format!("Connections.X{}", row + 1), (100 + row).to_string())
                }
                GlueTarget::Dynamic => ("PinX".to_owned(), "3".to_owned()),
            };
            w.create_element("Connect")
                .with_attributes([
                    ("FromSheet", from_s.as_str()),
                    ("FromCell", rec.from_cell),
                    ("FromPart", from_p.as_str()),
                    ("ToSheet", to_s.as_str()),
                    ("ToCell", to_cell.as_str()),
                    ("ToPart", to_p.as_str()),
                ])
                .write_empty()?;
        }
        Ok(())
    })?;
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub(super) enum RowKind {
    Move,
    Line,
}

impl RowKind {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Move => "MoveTo",
            Self::Line => "LineTo",
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) enum Align {
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Margins {
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ShapeStyle<'a> {
    pub fill: Option<&'a str>,
    pub line: Option<&'a str>,
    pub weight: f64,
    pub dashed: bool,
    pub text: Option<&'a str>,
    pub font: &'a str,
    pub color: &'a str,
    pub bold: bool,
    pub size: f64,
    pub align: Align,
    pub margins: Margins,
    pub name: Option<&'a str>,
    pub connections: &'a [Point],
    pub relationships: Option<&'a str>,
    pub props: &'a [(&'a str, &'a str)],
    pub pin_x_formula: Option<&'a str>,
    pub pin_y_formula: Option<&'a str>,
    pub height_formula: Option<&'a str>,
}

impl Default for ShapeStyle<'_> {
    fn default() -> Self {
        Self {
            fill: Some(PAPER),
            line: Some(INK),
            weight: STROKE,
            dashed: false,
            text: None,
            font: FONT,
            color: INK,
            bold: false,
            size: STEP_FONT_SIZE,
            align: Align::Center,
            margins: Margins::default(),
            name: None,
            connections: &[],
            relationships: None,
            props: &[],
            pin_x_formula: None,
            pin_y_formula: None,
            height_formula: None,
        }
    }
}

/// Pad a polyline with midpoints in its first segment until it has at least `rows` points.
pub(super) fn padded_path(points: &[Point], rows: usize) -> Vec<Point> {
    let mut padded = points.to_vec();
    while padded.len() >= 2 && padded.len() < rows {
        let a = padded[0];
        let b = padded[1];
        padded.insert(
            1,
            Point::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y)),
        );
    }
    padded
}

/// Write evaluated `Geometry IX="0"` rows for a rectangular master shape/subshape (`F="Inh"`).
pub(super) fn write_inh_box_geometry(
    w: &mut XmlWriter,
    width: f64,
    height: f64,
) -> std::io::Result<()> {
    const CORNERS: [(RowKind, f64, f64); 5] = [
        (RowKind::Move, 0.0, 0.0),
        (RowKind::Line, 1.0, 0.0),
        (RowKind::Line, 1.0, 1.0),
        (RowKind::Line, 0.0, 1.0),
        (RowKind::Line, 0.0, 0.0),
    ];
    w.create_element("Section")
        .with_attributes([("N", "Geometry"), ("IX", "0")])
        .write_inner_content(|w| {
            for (index, (kind, vx, vy)) in CORNERS.iter().enumerate() {
                let row_ix = (index + 1).to_string();
                w.create_element("Row")
                    .with_attributes([("T", kind.as_str()), ("IX", row_ix.as_str())])
                    .write_inner_content(|w| {
                        write_cell_num(w, "X", vx * width, Some("Inh"))?;
                        write_cell_num(w, "Y", vy * height, Some("Inh"))?;
                        Ok(())
                    })?;
            }
            Ok(())
        })?;
    Ok(())
}

/// Write evaluated `TxtPin*` / `TxtWidth` / `TxtHeight` / `TxtLocPin*` cells (`F="Inh"`).
pub(super) fn write_inh_text_box(
    w: &mut XmlWriter,
    pin_x: f64,
    pin_y: f64,
    txt_w: f64,
    txt_h: f64,
) -> std::io::Result<()> {
    write_cell_num(w, "TxtPinX", pin_x, Some("Inh"))?;
    write_cell_num(w, "TxtPinY", pin_y, Some("Inh"))?;
    write_cell_num(w, "TxtWidth", txt_w, Some("Inh"))?;
    write_cell_num(w, "TxtHeight", txt_h, Some("Inh"))?;
    write_cell_num(w, "TxtLocPinX", txt_w / 2.0, Some("Inh"))?;
    write_cell_num(w, "TxtLocPinY", txt_h / 2.0, Some("Inh"))?;
    Ok(())
}

/// Write evaluated cached `Txt*`, `Scratch`, and `Geometry` sections (`F="Inh"`) for a resized
/// Visio flowchart stencil master so Visio renders exact geometry on open without recalculation.
pub(super) fn write_master_step_geometry(
    w: &mut XmlWriter,
    master_name: &str,
    width: f64,
    height: f64,
) -> std::io::Result<()> {
    match master_name {
        "Process" => {
            write_inh_text_box(w, width / 2.0, height / 2.0, width, height)?;
            write_inh_box_geometry(w, width, height)?;
        }
        "Decision" => {
            let tw = width * (5.0 / 6.0);
            let th = height * 0.75;
            write_inh_text_box(w, width / 2.0, height / 2.0, tw, th)?;
            let pts = [
                (RowKind::Move, 0.0, height * 0.5),
                (RowKind::Line, width * 0.5, height),
                (RowKind::Line, width, height * 0.5),
                (RowKind::Line, width * 0.5, 0.0),
                (RowKind::Line, 0.0, height * 0.5),
            ];
            w.create_element("Section")
                .with_attributes([("N", "Geometry"), ("IX", "0")])
                .write_inner_content(|w| {
                    for (index, (kind, x, y)) in pts.iter().enumerate() {
                        let row_ix = (index + 1).to_string();
                        w.create_element("Row")
                            .with_attributes([("T", kind.as_str()), ("IX", row_ix.as_str())])
                            .write_inner_content(|w| {
                                write_cell_num(w, "X", *x, Some("Inh"))?;
                                write_cell_num(w, "Y", *y, Some("Inh"))?;
                                Ok(())
                            })?;
                    }
                    Ok(())
                })?;
        }
        "Subprocess" => {
            let inset = (width / 4.0).clamp(0.0, 0.125);
            write_inh_text_box(
                w,
                width / 2.0,
                height / 2.0,
                (width - 2.0 * inset).max(0.0),
                height,
            )?;
            w.create_element("Section")
                .with_attribute(("N", "Scratch"))
                .write_inner_content(|w| {
                    w.create_element("Row")
                        .with_attribute(("IX", "0"))
                        .write_inner_content(|w| {
                            write_cell_num(w, "Y", inset, Some("Inh"))?;
                            Ok(())
                        })?;
                    Ok(())
                })?;
            write_inh_box_geometry(w, width, height)?;
            for (ix, bar_x) in [("1", inset), ("2", width - inset)] {
                w.create_element("Section")
                    .with_attributes([("N", "Geometry"), ("IX", ix)])
                    .write_inner_content(|w| {
                        w.create_element("Row")
                            .with_attributes([("T", "MoveTo"), ("IX", "1")])
                            .write_inner_content(|w| {
                                write_cell_num(w, "X", bar_x, Some("Inh"))?;
                                write_cell_num(w, "Y", 0.0, Some("Inh"))?;
                                Ok(())
                            })?;
                        w.create_element("Row")
                            .with_attributes([("T", "LineTo"), ("IX", "2")])
                            .write_inner_content(|w| {
                                write_cell_num(w, "X", bar_x, Some("Inh"))?;
                                write_cell_num(w, "Y", height, Some("Inh"))?;
                                Ok(())
                            })?;
                        Ok(())
                    })?;
            }
        }
        "Start/End" => {
            write_inh_text_box(w, width / 2.0, height / 2.0, width, height)?;
            let x1 = (height / 2.0).min(width / 4.0);
            let x2 = width - x1;
            let d3 = if height > 1e-6 {
                2.0 * x1 / height
            } else {
                1.0
            };
            w.create_element("Section")
                .with_attributes([("N", "Geometry"), ("IX", "0")])
                .write_inner_content(|w| {
                    w.create_element("Row")
                        .with_attributes([("T", "MoveTo"), ("IX", "1")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", x1, Some("Inh"))?;
                            write_cell_num(w, "Y", 0.0, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "LineTo"), ("IX", "2")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", x2, Some("Inh"))?;
                            write_cell_num(w, "Y", 0.0, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "EllipticalArcTo"), ("IX", "3")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", x2, Some("Inh"))?;
                            write_cell_num(w, "Y", height, Some("Inh"))?;
                            write_cell_num(w, "A", width, Some("Inh"))?;
                            write_cell_num(w, "B", height * 0.5, Some("Inh"))?;
                            write_cell_num(w, "C", 0.0, Some("Inh"))?;
                            write_cell_num(w, "D", d3, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "LineTo"), ("IX", "4")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", x1, Some("Inh"))?;
                            write_cell_num(w, "Y", height, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "EllipticalArcTo"), ("IX", "5")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", x1, Some("Inh"))?;
                            write_cell_num(w, "Y", 0.0, Some("Inh"))?;
                            write_cell_num(w, "A", 0.0, Some("Inh"))?;
                            write_cell_num(w, "B", height * 0.5, Some("Inh"))?;
                            write_cell_num(w, "C", 0.0, Some("Inh"))?;
                            write_cell_num(w, "D", d3, Some("Inh"))?;
                            Ok(())
                        })?;
                    Ok(())
                })?;
        }
        "Document" => {
            let sy = width / 12.0;
            let sx = (width.min(height) / 8.0).min(sy);
            write_inh_text_box(
                w,
                width / 2.0,
                height * 0.5 + sx,
                width,
                (height - 2.0 * sx).max(0.0),
            )?;
            w.create_element("Section")
                .with_attribute(("N", "Scratch"))
                .write_inner_content(|w| {
                    w.create_element("Row")
                        .with_attribute(("IX", "0"))
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", sx, Some("Inh"))?;
                            write_cell_num(w, "Y", sy, Some("Inh"))?;
                            Ok(())
                        })?;
                    Ok(())
                })?;
            w.create_element("Section")
                .with_attributes([("N", "Geometry"), ("IX", "0")])
                .write_inner_content(|w| {
                    w.create_element("Row")
                        .with_attributes([("T", "MoveTo"), ("IX", "1")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", 0.0, Some("Inh"))?;
                            write_cell_num(w, "Y", sx, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "LineTo"), ("IX", "2")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", 0.0, Some("Inh"))?;
                            write_cell_num(w, "Y", height, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "LineTo"), ("IX", "3")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", width, Some("Inh"))?;
                            write_cell_num(w, "Y", height, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "LineTo"), ("IX", "4")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", width, Some("Inh"))?;
                            write_cell_num(w, "Y", sx, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "EllipticalArcTo"), ("IX", "5")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", width * 0.5, Some("Inh"))?;
                            write_cell_num(w, "Y", sx, Some("Inh"))?;
                            write_cell_num(w, "A", width * 0.75, Some("Inh"))?;
                            write_cell_num(w, "B", 2.0 * sx, Some("Inh"))?;
                            write_cell_num(w, "C", 0.0, Some("Inh"))?;
                            write_cell_num(w, "D", 1.0, Some("Inh"))?;
                            Ok(())
                        })?;
                    w.create_element("Row")
                        .with_attributes([("T", "EllipticalArcTo"), ("IX", "6")])
                        .write_inner_content(|w| {
                            write_cell_num(w, "X", 0.0, Some("Inh"))?;
                            write_cell_num(w, "Y", sx, Some("Inh"))?;
                            write_cell_num(w, "A", width * 0.25, Some("Inh"))?;
                            write_cell_num(w, "B", 0.0, Some("Inh"))?;
                            write_cell_num(w, "C", 0.0, Some("Inh"))?;
                            write_cell_num(w, "D", 1.0, Some("Inh"))?;
                            Ok(())
                        })?;
                    Ok(())
                })?;
        }
        _ => {}
    }
    Ok(())
}

/// Write a standard rectangular `Geometry` section (`0..1` in `Width`/`Height`).
pub(super) fn write_box_geometry(
    w: &mut XmlWriter,
    width: f64,
    height: f64,
) -> std::io::Result<()> {
    const CORNERS: [(RowKind, f64, f64); 5] = [
        (RowKind::Move, 0.0, 0.0),
        (RowKind::Line, 1.0, 0.0),
        (RowKind::Line, 1.0, 1.0),
        (RowKind::Line, 0.0, 1.0),
        (RowKind::Line, 0.0, 0.0),
    ];
    w.create_element("Section")
        .with_attributes([("N", "Geometry"), ("IX", "0")])
        .write_inner_content(|w| {
            write_cell_num(w, "NoFill", 0.0, None)?;
            write_cell_num(w, "NoLine", 0.0, None)?;
            write_cell_num(w, "NoShow", 0.0, None)?;
            write_cell_num(w, "NoSnap", 0.0, None)?;
            for (index, (kind, vx, vy)) in CORNERS.iter().enumerate() {
                let row_ix = (index + 1).to_string();
                let xf = format!("Width*{}", num(*vx));
                let yf = format!("Height*{}", num(*vy));
                w.create_element("Row")
                    .with_attributes([("T", kind.as_str()), ("IX", row_ix.as_str())])
                    .write_inner_content(|w| {
                        write_cell_num(w, "X", vx * width, Some(&xf))?;
                        write_cell_num(w, "Y", vy * height, Some(&yf))?;
                        Ok(())
                    })?;
            }
            Ok(())
        })?;
    Ok(())
}

pub(super) fn label_point_inches(points: &[Point]) -> Point {
    let [a, b, ..] = points else {
        return points.first().copied().unwrap_or(Point::ZERO);
    };
    let length = (b.x - a.x).hypot(b.y - a.y);
    let denom = if length > 1e-6 { length } else { 1.0 };
    let along = 0.25_f64.min(denom / 2.0);
    Point::new(
        a.x + ((b.x - a.x) / denom) * along,
        a.y + ((b.y - a.y) / denom) * along,
    )
}

pub(super) fn write_common_style(w: &mut XmlWriter, style: &ShapeStyle<'_>) -> std::io::Result<()> {
    let line_pattern = if style.line.is_none() {
        0.0
    } else if style.dashed {
        2.0
    } else {
        1.0
    };
    write_cell_str(w, "FillForegnd", style.fill.unwrap_or(PAPER), None)?;
    write_cell_num(
        w,
        "FillPattern",
        if style.fill.is_none() { 0.0 } else { 1.0 },
        None,
    )?;
    write_cell_str(w, "LineColor", style.line.unwrap_or(INK), None)?;
    write_cell_num(w, "LineWeight", style.weight / PX_PER_INCH, None)?;
    write_cell_num(w, "LinePattern", line_pattern, None)?;
    write_text_block(w, style)?;
    write_text_style(w, style.font, style.size, style.bold, style.color)?;
    write_paragraph(w, style.align)?;
    Ok(())
}

pub(super) fn write_connections(
    w: &mut XmlWriter,
    rect: Rect,
    width: f64,
    height: f64,
    connections: &[Point],
) -> std::io::Result<()> {
    if connections.is_empty() || rect.width <= 0.0 || rect.height <= 0.0 {
        return Ok(());
    }
    w.create_element("Section")
        .with_attribute(("N", "Connection"))
        .write_inner_content(|w| {
            for (index, pt) in connections.iter().enumerate() {
                let fx = pt.x / rect.width;
                let fy = 1.0 - pt.y / rect.height;
                let ix_s = index.to_string();
                let xf = format!("Width*{}", num(fx));
                let yf = format!("Height*{}", num(fy));
                w.create_element("Row")
                    .with_attributes([("T", "Connection"), ("IX", ix_s.as_str())])
                    .write_inner_content(|w| {
                        write_cell_num(w, "X", fx * width, Some(&xf))?;
                        write_cell_num(w, "Y", fy * height, Some(&yf))?;
                        write_cell_num(w, "DirX", 0.0, None)?;
                        write_cell_num(w, "DirY", 0.0, None)?;
                        write_cell_num(w, "Type", 0.0, None)?;
                        write_cell_num(w, "AutoGen", 0.0, None)?;
                        Ok(())
                    })?;
            }
            Ok(())
        })?;
    Ok(())
}

pub(super) fn write_user_row(
    w: &mut XmlWriter,
    name: &str,
    value: &str,
    unit: Option<&str>,
    formula: Option<&str>,
) -> std::io::Result<()> {
    w.create_element("Row")
        .with_attribute(("N", name))
        .write_inner_content(|w| {
            let mut elem = w
                .create_element("Cell")
                .with_attributes([("N", "Value"), ("V", value)]);
            if let Some(u) = unit {
                elem = elem.with_attribute(("U", u));
            }
            if let Some(f) = formula {
                elem = elem.with_attribute(("F", f));
            }
            elem.write_empty()?;
            Ok(())
        })?;
    Ok(())
}

pub(super) fn write_text_style(
    w: &mut XmlWriter,
    font: &str,
    size: f64,
    bold: bool,
    color: &str,
) -> std::io::Result<()> {
    w.create_element("Section")
        .with_attribute(("N", "Character"))
        .write_inner_content(|w| {
            w.create_element("Row")
                .with_attribute(("IX", "0"))
                .write_inner_content(|w| {
                    write_cell_str(w, "Font", font, None)?;
                    write_cell_str(w, "Color", color, None)?;
                    write_cell_num(w, "Size", size / PX_PER_INCH, None)?;
                    write_cell_num(w, "Style", if bold { 1.0 } else { 0.0 }, None)?;
                    Ok(())
                })?;
            Ok(())
        })?;
    Ok(())
}

pub(super) fn write_paragraph(w: &mut XmlWriter, align: Align) -> std::io::Result<()> {
    let v = match align {
        Align::Center => 1.0,
        Align::Right => 2.0,
    };
    w.create_element("Section")
        .with_attribute(("N", "Paragraph"))
        .write_inner_content(|w| {
            w.create_element("Row")
                .with_attribute(("IX", "0"))
                .write_inner_content(|w| {
                    write_cell_num(w, "HorzAlign", v, None)?;
                    Ok(())
                })?;
            Ok(())
        })?;
    Ok(())
}

pub(super) fn write_text_block(w: &mut XmlWriter, style: &ShapeStyle<'_>) -> std::io::Result<()> {
    let margin = |v: Option<f64>| v.unwrap_or(2.0) / PX_PER_INCH;
    write_cell_num(w, "LeftMargin", margin(style.margins.left), None)?;
    write_cell_num(w, "RightMargin", margin(style.margins.right), None)?;
    write_cell_num(w, "TopMargin", margin(style.margins.top), None)?;
    write_cell_num(w, "BottomMargin", margin(style.margins.bottom), None)?;
    Ok(())
}

pub(super) fn write_properties(w: &mut XmlWriter, props: &[(&str, &str)]) -> std::io::Result<()> {
    if props.is_empty() {
        return Ok(());
    }
    w.create_element("Section")
        .with_attribute(("N", "Property"))
        .write_inner_content(|w| {
            for (name, value) in props {
                w.create_element("Row")
                    .with_attribute(("N", *name))
                    .write_inner_content(|w| {
                        w.create_element("Cell")
                            .with_attributes([("N", "Value"), ("V", *value), ("U", "STR")])
                            .write_empty()?;
                        write_cell_num(w, "Type", 0.0, None)?;
                        write_cell_num(w, "Invisible", 1.0, None)?;
                        Ok(())
                    })?;
            }
            Ok(())
        })?;
    Ok(())
}

pub(super) fn write_text_elem(w: &mut XmlWriter, value: Option<&str>) -> std::io::Result<()> {
    if let Some(v) = value
        && !v.is_empty()
    {
        w.create_element("Text")
            .write_text_content(BytesText::new(v))?;
    }
    Ok(())
}
