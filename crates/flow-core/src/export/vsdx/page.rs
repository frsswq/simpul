//! Visio `page1.xml` shape, logo, connector, and geometry writer using `quick-xml`.

use std::f64::consts::FRAC_PI_2;
use std::io::{Cursor, Write as _};

use quick_xml::Writer;
use quick_xml::events::{BytesDecl, BytesText, Event};

use crate::hops::{HOP_RADIUS, Hop};
use crate::logo::Logo;
use crate::model::{Point, Rect};
use crate::style::{
    FONT, INK, LINE_FONT_SIZE, PAPER, PX_PER_INCH, STEP_FONT_SIZE, STROKE, SUBPROCESS_BAR,
};
use crate::svg_path::path_polygons;

use super::VsdxError;
use super::geometry::{
    Outline, RowKind, Vertex, label_point_inches, outline_vertices, padded_path,
    write_geometry_section,
};
use super::package::{MasterInfo, XmlWriter, num, write_cell_num, write_cell_str};

#[derive(Debug, Clone, Copy)]
pub struct Glue {
    pub sheet: usize,
    pub row: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub enum Align {
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Margins {
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
pub struct ShapeStyle<'a> {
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
    pub vertical: bool,
    pub margins: Margins,
    pub name: Option<&'a str>,
    pub connections: &'a [Point],
    pub step_id: Option<&'a str>,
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
            vertical: false,
            margins: Margins::default(),
            name: None,
            connections: &[],
            step_id: None,
        }
    }
}

struct ConnectRecord {
    from_sheet: usize,
    from_cell: &'static str,
    from_part: usize,
    to_sheet: usize,
    to_row: usize,
}

pub struct PageWriter {
    next_id: usize,
    shapes_writer: XmlWriter,
    connects: Vec<ConnectRecord>,
    page_height: f64,
}

impl PageWriter {
    pub fn new(page_height: f64) -> Self {
        Self {
            next_id: 1,
            shapes_writer: Writer::new(Cursor::new(Vec::new())),
            connects: Vec::new(),
            page_height,
        }
    }

    fn x(px: f64) -> f64 {
        px / PX_PER_INCH
    }

    fn y(&self, px: f64) -> f64 {
        self.page_height - px / PX_PER_INCH
    }

    pub fn shape(
        &mut self,
        rect: Rect,
        kind: Outline,
        style: ShapeStyle<'_>,
    ) -> Result<usize, VsdxError> {
        let id = self.next_id;
        self.next_id += 1;
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let pin_x = Self::x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        let id_s = id.to_string();

        let line_pattern = if style.line.is_none() {
            0.0
        } else if style.dashed {
            2.0
        } else {
            1.0
        };

        let mut shape_elem = self
            .shapes_writer
            .create_element("Shape")
            .with_attribute(("ID", id_s.as_str()));
        if let Some(name) = style.name {
            shape_elem = shape_elem.with_attributes([("NameU", name), ("Name", name)]);
        }
        shape_elem
            .with_attributes([
                ("Type", "Shape"),
                ("LineStyle", "3"),
                ("FillStyle", "3"),
                ("TextStyle", "3"),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", pin_x, None)?;
                write_cell_num(w, "PinY", pin_y, None)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, None)?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Width*0.5"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Height*0.5"))?;
                write_cell_str(w, "LayerMember", "0", None)?;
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
                write_text_block(w, &style, width, height)?;
                write_text_style(w, style.font, style.size, style.bold, style.color)?;
                write_paragraph(w, style.align)?;

                if !style.connections.is_empty() && rect.width > 0.0 && rect.height > 0.0 {
                    w.create_element("Section")
                        .with_attribute(("N", "Connection"))
                        .write_inner_content(|w| {
                            for (index, pt) in style.connections.iter().enumerate() {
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
                }

                if let Some(step_id) = style.step_id {
                    write_property(w, "StepId", step_id)?;
                }

                write_geometry_section(
                    w,
                    0,
                    matches!(kind, Outline::Top),
                    &outline_vertices(kind, width, height),
                    width,
                    height,
                )?;

                if matches!(kind, Outline::Subprocess) {
                    for (bar_idx, bar_x) in [SUBPROCESS_BAR, 1.0 - SUBPROCESS_BAR]
                        .into_iter()
                        .enumerate()
                    {
                        let bar = [
                            Vertex {
                                kind: RowKind::Move,
                                x: bar_x,
                                y: 0.0,
                                a: None,
                            },
                            Vertex {
                                kind: RowKind::Line,
                                x: bar_x,
                                y: 1.0,
                                a: None,
                            },
                        ];
                        write_geometry_section(w, bar_idx + 1, true, &bar, width, height)?;
                    }
                }

                write_text_elem(w, style.text)?;
                Ok(())
            })?;

        Ok(id)
    }

    pub fn logo(&mut self, rect: Rect, logo: &Logo) -> Result<usize, VsdxError> {
        let id = self.next_id;
        self.next_id += 1;
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let sx = width / logo.width;
        let sy = height / logo.height;
        let pin_x = Self::x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        let id_s = id.to_string();

        let mut all_polygons: Vec<Vec<Point>> = Vec::new();
        for path in logo.paths {
            all_polygons.extend(path_polygons(path)?);
        }

        self.shapes_writer
            .create_element("Shape")
            .with_attributes([
                ("ID", id_s.as_str()),
                ("NameU", "Logo"),
                ("Name", "Logo"),
                ("Type", "Shape"),
                ("LineStyle", "3"),
                ("FillStyle", "3"),
                ("TextStyle", "3"),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", pin_x, None)?;
                write_cell_num(w, "PinY", pin_y, None)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, None)?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Width*0.5"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Height*0.5"))?;
                write_cell_str(w, "LayerMember", "0", None)?;
                write_cell_str(w, "FillForegnd", logo.color, None)?;
                write_cell_num(w, "FillPattern", 1.0, None)?;
                write_cell_num(w, "LinePattern", 0.0, None)?;

                for (section_idx, polygon) in all_polygons.iter().enumerate() {
                    let Some(&first) = polygon.first() else {
                        continue;
                    };
                    let ix_s = section_idx.to_string();
                    w.create_element("Section")
                        .with_attributes([("N", "Geometry"), ("IX", ix_s.as_str())])
                        .write_inner_content(|w| {
                            write_cell_num(w, "NoFill", 0.0, None)?;
                            write_cell_num(w, "NoLine", 1.0, None)?;
                            write_cell_num(w, "NoShow", 0.0, None)?;
                            write_cell_num(w, "NoSnap", 0.0, None)?;
                            for (index, pt) in
                                polygon.iter().chain(std::iter::once(&first)).enumerate()
                            {
                                let row_t = if index == 0 { "MoveTo" } else { "LineTo" };
                                let row_ix = (index + 1).to_string();
                                w.create_element("Row")
                                    .with_attributes([("T", row_t), ("IX", row_ix.as_str())])
                                    .write_inner_content(|w| {
                                        write_cell_num(w, "X", pt.x * sx, None)?;
                                        write_cell_num(w, "Y", height - pt.y * sy, None)?;
                                        Ok(())
                                    })?;
                            }
                            Ok(())
                        })?;
                }
                Ok(())
            })?;

        Ok(id)
    }

    pub fn line(
        &mut self,
        path: &[Point],
        hops: &[Hop],
        from: Glue,
        to: Glue,
        master: &MasterInfo,
        label: Option<&str>,
    ) -> Result<usize, VsdxError> {
        let id = self.next_id;
        self.next_id += 1;

        let page_pt = |pt: Point| Point::new(Self::x(pt.x), self.y(pt.y));
        let raw_points: Vec<Point> = path.iter().copied().map(page_pt).collect();
        let points = if hops.is_empty() {
            padded_path(&raw_points, master.geometry_rows)
        } else {
            raw_points
        };
        let (Some(&begin), Some(&end)) = (points.first(), points.last()) else {
            return Ok(id);
        };

        let width = end.x - begin.x;
        let height = end.y - begin.y;
        let glue_formula = |g: Glue| {
            format!(
                "PAR(PNT(Sheet.{}!Connections.X{},Sheet.{}!Connections.Y{}))",
                g.sheet,
                g.row + 1,
                g.sheet,
                g.row + 1,
            )
        };

        let mut vertices: Vec<(RowKind, Point, Option<f64>)> = Vec::new();
        for (index, &pt) in points.iter().enumerate() {
            if index == 0 {
                vertices.push((RowKind::Move, pt, None));
                continue;
            }
            let a = points[index - 1];
            let dx = signum_zero(pt.x - a.x);
            let dy = signum_zero(pt.y - a.y);
            let r = HOP_RADIUS / PX_PER_INCH;
            for hop in hops.iter().filter(|h| h.segment == index - 1) {
                let c = page_pt(hop.at);
                vertices.push((RowKind::Line, Point::new(c.x - dx * r, c.y - dy * r), None));
                let bulge = if dx > 0.0 || dy > 0.0 { -r } else { r };
                vertices.push((
                    RowKind::Arc,
                    Point::new(c.x + dx * r, c.y + dy * r),
                    Some(bulge),
                ));
            }
            vertices.push((RowKind::Line, pt, None));
        }

        let id_s = id.to_string();
        let from_f = glue_formula(from);
        let to_f = glue_formula(to);
        let beg_trig = format!("_XFTRIGGER(Sheet.{}!EventXFMod)", from.sheet);
        let end_trig = format!("_XFTRIGGER(Sheet.{}!EventXFMod)", to.sheet);
        let label_at = label.map(|_| label_point_inches(&points));

        self.shapes_writer
            .create_element("Shape")
            .with_attributes([
                ("ID", id_s.as_str()),
                ("Type", "Shape"),
                ("Master", master.id.as_str()),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", f64::midpoint(begin.x, end.x), Some("Inh"))?;
                write_cell_num(w, "PinY", f64::midpoint(begin.y, end.y), Some("Inh"))?;
                write_cell_num(w, "Width", width, Some("Inh"))?;
                write_cell_num(w, "Height", height, Some("Inh"))?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Inh"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Inh"))?;
                write_cell_num(w, "BeginX", begin.x, Some(&from_f))?;
                write_cell_num(w, "BeginY", begin.y, Some(&from_f))?;
                write_cell_num(w, "EndX", end.x, Some(&to_f))?;
                write_cell_num(w, "EndY", end.y, Some(&to_f))?;
                write_cell_num(w, "BegTrigger", 2.0, Some(&beg_trig))?;
                write_cell_num(w, "EndTrigger", 2.0, Some(&end_trig))?;
                write_cell_str(w, "LayerMember", "1", None)?;
                write_cell_num(w, "ShapeRouteStyle", 1.0, None)?;
                write_cell_str(w, "LineColor", INK, None)?;
                write_cell_num(w, "LineWeight", STROKE / PX_PER_INCH, None)?;
                write_cell_num(w, "EndArrow", 1.0, None)?;
                write_cell_num(w, "EndArrowSize", 2.0, None)?;

                if let Some(pos) = label_at {
                    write_cell_num(w, "TxtPinX", pos.x - begin.x, None)?;
                    write_cell_num(w, "TxtPinY", pos.y - begin.y, None)?;
                    w.create_element("Section")
                        .with_attribute(("N", "Control"))
                        .write_inner_content(|w| {
                            w.create_element("Row")
                                .with_attribute(("N", "TextPosition"))
                                .write_inner_content(|w| {
                                    write_cell_num(w, "X", pos.x - begin.x, None)?;
                                    write_cell_num(w, "Y", pos.y - begin.y, None)?;
                                    Ok(())
                                })?;
                            Ok(())
                        })?;
                }

                write_text_style(w, FONT, LINE_FONT_SIZE, false, INK)?;
                w.create_element("Section")
                    .with_attributes([("N", "Geometry"), ("IX", "0")])
                    .write_inner_content(|w| {
                        write_cell_num(w, "NoFill", 1.0, None)?;
                        write_cell_num(w, "NoLine", 0.0, None)?;
                        write_cell_num(w, "NoShow", 0.0, None)?;
                        write_cell_num(w, "NoSnap", 0.0, None)?;
                        write_cell_num(w, "NoQuickDrag", 0.0, None)?;
                        for (index, (kind, at, bulge)) in vertices.iter().enumerate() {
                            let row_ix = (index + 1).to_string();
                            w.create_element("Row")
                                .with_attributes([("T", kind.as_str()), ("IX", row_ix.as_str())])
                                .write_inner_content(|w| {
                                    write_cell_num(w, "X", at.x - begin.x, None)?;
                                    write_cell_num(w, "Y", at.y - begin.y, None)?;
                                    if let Some(b) = bulge {
                                        write_cell_num(w, "A", *b, None)?;
                                    }
                                    Ok(())
                                })?;
                        }
                        Ok(())
                    })?;
                write_text_elem(w, label)?;
                Ok(())
            })?;

        self.connects.push(ConnectRecord {
            from_sheet: id,
            from_cell: "BeginX",
            from_part: 9,
            to_sheet: from.sheet,
            to_row: from.row,
        });
        self.connects.push(ConnectRecord {
            from_sheet: id,
            from_cell: "EndX",
            from_part: 12,
            to_sheet: to.sheet,
            to_row: to.row,
        });
        Ok(id)
    }

    pub fn into_xml_bytes(self) -> Result<Vec<u8>, VsdxError> {
        let shapes_bytes = self.shapes_writer.into_inner().into_inner();
        let mut writer = Writer::new(Cursor::new(Vec::new()));
        writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("utf-8"), None)))?;
        writer
            .create_element("PageContents")
            .with_attributes([
                (
                    "xmlns",
                    "http://schemas.microsoft.com/office/visio/2012/main",
                ),
                (
                    "xmlns:r",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                ),
                ("xml:space", "preserve"),
            ])
            .write_inner_content(|w| {
                w.create_element("Shapes").write_inner_content(|w| {
                    w.get_mut().write_all(&shapes_bytes)?;
                    Ok(())
                })?;
                if !self.connects.is_empty() {
                    w.create_element("Connects").write_inner_content(|w| {
                        for rec in &self.connects {
                            let from_s = rec.from_sheet.to_string();
                            let from_p = rec.from_part.to_string();
                            let to_s = rec.to_sheet.to_string();
                            let to_cell = format!("Connections.X{}", rec.to_row + 1);
                            let to_p = (100 + rec.to_row).to_string();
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
                }
                Ok(())
            })?;
        Ok(writer.into_inner().into_inner())
    }
}

fn write_text_style(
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

fn write_paragraph(w: &mut XmlWriter, align: Align) -> std::io::Result<()> {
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

fn write_text_block(
    w: &mut XmlWriter,
    style: &ShapeStyle<'_>,
    width: f64,
    height: f64,
) -> std::io::Result<()> {
    let margin = |v: Option<f64>| v.unwrap_or(2.0) / PX_PER_INCH;
    write_cell_num(w, "LeftMargin", margin(style.margins.left), None)?;
    write_cell_num(w, "RightMargin", margin(style.margins.right), None)?;
    write_cell_num(w, "TopMargin", margin(style.margins.top), None)?;
    write_cell_num(w, "BottomMargin", margin(style.margins.bottom), None)?;
    if style.vertical {
        write_cell_num(w, "TxtPinX", width / 2.0, Some("Width*0.5"))?;
        write_cell_num(w, "TxtPinY", height / 2.0, Some("Height*0.5"))?;
        write_cell_num(w, "TxtWidth", height, Some("Height*1"))?;
        write_cell_num(w, "TxtHeight", width, Some("Width*1"))?;
        write_cell_num(w, "TxtLocPinX", height / 2.0, Some("TxtWidth*0.5"))?;
        write_cell_num(w, "TxtLocPinY", width / 2.0, Some("TxtHeight*0.5"))?;
        write_cell_num(w, "TxtAngle", FRAC_PI_2, None)?;
    }
    Ok(())
}

fn write_property(w: &mut XmlWriter, name: &str, value: &str) -> std::io::Result<()> {
    w.create_element("Section")
        .with_attribute(("N", "Property"))
        .write_inner_content(|w| {
            w.create_element("Row")
                .with_attribute(("N", name))
                .write_inner_content(|w| {
                    write_cell_str(w, "Value", value, None)?;
                    write_cell_num(w, "Invisible", 1.0, None)?;
                    Ok(())
                })?;
            Ok(())
        })?;
    Ok(())
}

fn write_text_elem(w: &mut XmlWriter, value: Option<&str>) -> std::io::Result<()> {
    if let Some(v) = value
        && !v.is_empty()
    {
        w.create_element("Text")
            .write_text_content(BytesText::new(v))?;
    }
    Ok(())
}

fn signum_zero(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}
