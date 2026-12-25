//! Visio `ShapeSheet` XML cell/section helpers, box geometry, and connector path padding.

use std::io::Write as _;

use quick_xml::events::BytesText;

use crate::export::{NumBuf, write_xml_attr};
use crate::model::{Point, Rect};
use crate::style::{FONT, INK, PAPER, PX_PER_INCH, STEP_FONT_SIZE, STROKE};

use super::package::{XmlWriter, write_cell_num, write_cell_str};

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
    let out = w.get_mut();
    out.write_all(b"<Connects>")?;
    for rec in connects {
        out.write_all(b"<Connect FromSheet=\"")?;
        out.write_all(NumBuf::format_usize(rec.from_sheet).as_str().as_bytes())?;
        out.write_all(b"\" FromCell=\"")?;
        out.write_all(rec.from_cell.as_bytes())?;
        out.write_all(b"\" FromPart=\"")?;
        out.write_all(NumBuf::format_usize(rec.from_part).as_str().as_bytes())?;
        out.write_all(b"\" ToSheet=\"")?;
        out.write_all(NumBuf::format_usize(rec.to_sheet).as_str().as_bytes())?;
        match rec.target {
            GlueTarget::ConnectionRow(row) => {
                out.write_all(b"\" ToCell=\"Connections.X")?;
                out.write_all(NumBuf::format_usize(row + 1).as_str().as_bytes())?;
                out.write_all(b"\" ToPart=\"")?;
                out.write_all(NumBuf::format_usize(100 + row).as_str().as_bytes())?;
            }
            GlueTarget::Dynamic => out.write_all(b"\" ToCell=\"PinX\" ToPart=\"3")?,
        }
        out.write_all(b"\"/>")?;
    }
    out.write_all(b"</Connects>")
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

fn write_inh_xy_row(
    w: &mut XmlWriter,
    kind: RowKind,
    ix: usize,
    x: f64,
    y: f64,
) -> std::io::Result<()> {
    let out = w.get_mut();
    out.write_all(b"<Row T=\"")?;
    out.write_all(kind.as_str().as_bytes())?;
    out.write_all(b"\" IX=\"")?;
    out.write_all(NumBuf::format_usize(ix).as_str().as_bytes())?;
    out.write_all(b"\">")?;
    write_cell_num(w, "X", x, Some("Inh"))?;
    write_cell_num(w, "Y", y, Some("Inh"))?;
    w.get_mut().write_all(b"</Row>")
}

fn write_inh_arc_row(
    writer: &mut XmlWriter,
    ix: usize,
    end_x: f64,
    end_y: f64,
    ctrl_x: f64,
    ctrl_y: f64,
    angle: f64,
    ecc: f64,
) -> std::io::Result<()> {
    let out = writer.get_mut();
    out.write_all(b"<Row T=\"EllipticalArcTo\" IX=\"")?;
    out.write_all(NumBuf::format_usize(ix).as_str().as_bytes())?;
    out.write_all(b"\">")?;
    write_cell_num(writer, "X", end_x, Some("Inh"))?;
    write_cell_num(writer, "Y", end_y, Some("Inh"))?;
    write_cell_num(writer, "A", ctrl_x, Some("Inh"))?;
    write_cell_num(writer, "B", ctrl_y, Some("Inh"))?;
    write_cell_num(writer, "C", angle, Some("Inh"))?;
    write_cell_num(writer, "D", ecc, Some("Inh"))?;
    writer.get_mut().write_all(b"</Row>")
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
    w.get_mut()
        .write_all(b"<Section N=\"Geometry\" IX=\"0\">")?;
    for (index, &(kind, vx, vy)) in CORNERS.iter().enumerate() {
        write_inh_xy_row(w, kind, index + 1, vx * width, vy * height)?;
    }
    w.get_mut().write_all(b"</Section>")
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
            write_inh_text_box(
                w,
                width / 2.0,
                height / 2.0,
                width * (5.0 / 6.0),
                height * 0.75,
            )?;
            let pts = [
                (RowKind::Move, 0.0, height * 0.5),
                (RowKind::Line, width * 0.5, height),
                (RowKind::Line, width, height * 0.5),
                (RowKind::Line, width * 0.5, 0.0),
                (RowKind::Line, 0.0, height * 0.5),
            ];
            w.get_mut()
                .write_all(b"<Section N=\"Geometry\" IX=\"0\">")?;
            for (index, &(kind, x, y)) in pts.iter().enumerate() {
                write_inh_xy_row(w, kind, index + 1, x, y)?;
            }
            w.get_mut().write_all(b"</Section>")?;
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
            w.get_mut()
                .write_all(b"<Section N=\"Scratch\"><Row IX=\"0\">")?;
            write_cell_num(w, "Y", inset, Some("Inh"))?;
            w.get_mut().write_all(b"</Row></Section>")?;
            write_inh_box_geometry(w, width, height)?;
            for (ix, bar_x) in [(b"1", inset), (b"2", width - inset)] {
                let out = w.get_mut();
                out.write_all(b"<Section N=\"Geometry\" IX=\"")?;
                out.write_all(ix)?;
                out.write_all(b"\">")?;
                write_inh_xy_row(w, RowKind::Move, 1, bar_x, 0.0)?;
                write_inh_xy_row(w, RowKind::Line, 2, bar_x, height)?;
                w.get_mut().write_all(b"</Section>")?;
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
            w.get_mut()
                .write_all(b"<Section N=\"Geometry\" IX=\"0\">")?;
            write_inh_xy_row(w, RowKind::Move, 1, x1, 0.0)?;
            write_inh_xy_row(w, RowKind::Line, 2, x2, 0.0)?;
            write_inh_arc_row(w, 3, x2, height, width, height * 0.5, 0.0, d3)?;
            write_inh_xy_row(w, RowKind::Line, 4, x1, height)?;
            write_inh_arc_row(w, 5, x1, 0.0, 0.0, height * 0.5, 0.0, d3)?;
            w.get_mut().write_all(b"</Section>")?;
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
            w.get_mut()
                .write_all(b"<Section N=\"Scratch\"><Row IX=\"0\">")?;
            write_cell_num(w, "X", sx, Some("Inh"))?;
            write_cell_num(w, "Y", sy, Some("Inh"))?;
            w.get_mut()
                .write_all(b"</Row></Section><Section N=\"Geometry\" IX=\"0\">")?;
            write_inh_xy_row(w, RowKind::Move, 1, 0.0, sx)?;
            write_inh_xy_row(w, RowKind::Line, 2, 0.0, height)?;
            write_inh_xy_row(w, RowKind::Line, 3, width, height)?;
            write_inh_xy_row(w, RowKind::Line, 4, width, sx)?;
            write_inh_arc_row(w, 5, width * 0.5, sx, width * 0.75, 2.0 * sx, 0.0, 1.0)?;
            write_inh_arc_row(w, 6, 0.0, sx, width * 0.25, 0.0, 0.0, 1.0)?;
            w.get_mut().write_all(b"</Section>")?;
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
    const CORNERS: [(RowKind, f64, f64, &str, &str); 5] = [
        (RowKind::Move, 0.0, 0.0, "Width*0", "Height*0"),
        (RowKind::Line, 1.0, 0.0, "Width*1", "Height*0"),
        (RowKind::Line, 1.0, 1.0, "Width*1", "Height*1"),
        (RowKind::Line, 0.0, 1.0, "Width*0", "Height*1"),
        (RowKind::Line, 0.0, 0.0, "Width*0", "Height*0"),
    ];
    w.get_mut().write_all(
        b"<Section N=\"Geometry\" IX=\"0\"><Cell N=\"NoFill\" V=\"0\"/><Cell N=\"NoLine\" V=\"0\"/><Cell N=\"NoShow\" V=\"0\"/><Cell N=\"NoSnap\" V=\"0\"/>",
    )?;
    for (index, &(kind, vx, vy, xf, yf)) in CORNERS.iter().enumerate() {
        let out = w.get_mut();
        out.write_all(b"<Row T=\"")?;
        out.write_all(kind.as_str().as_bytes())?;
        out.write_all(b"\" IX=\"")?;
        out.write_all(NumBuf::format_usize(index + 1).as_str().as_bytes())?;
        out.write_all(b"\">")?;
        write_cell_num(w, "X", vx * width, Some(xf))?;
        write_cell_num(w, "Y", vy * height, Some(yf))?;
        w.get_mut().write_all(b"</Row>")?;
    }
    w.get_mut().write_all(b"</Section>")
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
    let out = w.get_mut();
    out.write_all(b"<Section N=\"Connection\">")?;
    for (index, pt) in connections.iter().enumerate() {
        let fx = pt.x / rect.width;
        let fy = 1.0 - pt.y / rect.height;
        out.write_all(b"<Row T=\"Connection\" IX=\"")?;
        out.write_all(NumBuf::format_usize(index).as_str().as_bytes())?;
        out.write_all(b"\"><Cell N=\"X\" V=\"")?;
        out.write_all(NumBuf::format_rounded(fx * width, 1e6).as_str().as_bytes())?;
        out.write_all(b"\" F=\"Width*")?;
        out.write_all(NumBuf::format_rounded(fx, 1e6).as_str().as_bytes())?;
        out.write_all(b"\"/><Cell N=\"Y\" V=\"")?;
        out.write_all(NumBuf::format_rounded(fy * height, 1e6).as_str().as_bytes())?;
        out.write_all(b"\" F=\"Height*")?;
        out.write_all(NumBuf::format_rounded(fy, 1e6).as_str().as_bytes())?;
        out.write_all(
            b"\"/><Cell N=\"DirX\" V=\"0\"/><Cell N=\"DirY\" V=\"0\"/><Cell N=\"Type\" V=\"0\"/><Cell N=\"AutoGen\" V=\"0\"/></Row>",
        )?;
    }
    out.write_all(b"</Section>")
}

pub(super) fn write_user_row(
    w: &mut XmlWriter,
    name: &str,
    value: &str,
    unit: Option<&str>,
    formula: Option<&str>,
) -> std::io::Result<()> {
    let out = w.get_mut();
    out.write_all(b"<Row N=\"")?;
    write_xml_attr(out, name)?;
    out.write_all(b"\"><Cell N=\"Value\" V=\"")?;
    write_xml_attr(out, value)?;
    if let Some(u) = unit {
        out.write_all(b"\" U=\"")?;
        write_xml_attr(out, u)?;
    }
    if let Some(f) = formula {
        out.write_all(b"\" F=\"")?;
        write_xml_attr(out, f)?;
    }
    out.write_all(b"\"/></Row>")
}

pub(super) fn write_text_style(
    w: &mut XmlWriter,
    font: &str,
    size: f64,
    bold: bool,
    color: &str,
) -> std::io::Result<()> {
    w.get_mut()
        .write_all(b"<Section N=\"Character\"><Row IX=\"0\">")?;
    write_cell_str(w, "Font", font, None)?;
    write_cell_str(w, "Color", color, None)?;
    write_cell_num(w, "Size", size / PX_PER_INCH, None)?;
    write_cell_str(w, "Style", if bold { "1" } else { "0" }, None)?;
    w.get_mut().write_all(b"</Row></Section>")
}

pub(super) fn write_paragraph(w: &mut XmlWriter, align: Align) -> std::io::Result<()> {
    let v = match align {
        Align::Center => b"1",
        Align::Right => b"2",
    };
    let out = w.get_mut();
    out.write_all(b"<Section N=\"Paragraph\"><Row IX=\"0\"><Cell N=\"HorzAlign\" V=\"")?;
    out.write_all(v)?;
    out.write_all(b"\"/></Row></Section>")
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
    let out = w.get_mut();
    out.write_all(b"<Section N=\"Property\">")?;
    for (name, value) in props {
        out.write_all(b"<Row N=\"")?;
        write_xml_attr(out, name)?;
        out.write_all(b"\"><Cell N=\"Value\" V=\"")?;
        write_xml_attr(out, value)?;
        out.write_all(
            b"\" U=\"STR\"/><Cell N=\"Type\" V=\"0\"/><Cell N=\"Invisible\" V=\"1\"/></Row>",
        )?;
    }
    out.write_all(b"</Section>")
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
