//! Visio `page1.xml` writer emitting native CFF containers, swimlane lists, swimlanes,
//! official flowchart stencil masters, callout-linked badges/documents, and glued connectors.

use std::io::{Cursor, Write as _};

use quick_xml::Writer;
use quick_xml::events::{BytesDecl, Event};

use crate::logo::Logo;
use crate::model::{Point, Rect};
use crate::style::{FRAME_LINE, FRAME_STROKE, INK, LANE_DIVIDER, PAPER, PX_PER_INCH, STROKE};
use crate::svg_path::path_polygons;

use super::VsdxError;
pub use super::geometry::{Align, Margins, ShapeStyle};
use super::geometry::{
    ConnectRecord, RowKind, label_point_inches, padded_path, write_box_geometry,
    write_common_style, write_connections, write_connects, write_inh_box_geometry,
    write_inh_text_box, write_master_step_geometry, write_paragraph, write_properties,
    write_text_block, write_text_elem, write_text_style, write_user_row,
};
use super::package::{MasterInfo, XmlWriter, num, write_cell_num, write_cell_str};

pub const SWIMLANE_LIST_GUID: &str = "{B6A5E7C1-4F3A-4E2B-8D9A-100000000001}";

pub use super::geometry::{Glue, GlueTarget};

pub struct PageWriter {
    shapes_writer: XmlWriter,
    connects: Vec<ConnectRecord>,
    page_height: f64,
    margin_px: f64,
}

impl PageWriter {
    pub fn new(page_height: f64, margin_px: f64) -> Self {
        Self {
            shapes_writer: Writer::new(Cursor::new(Vec::new())),
            connects: Vec::new(),
            page_height,
            margin_px,
        }
    }

    fn x(&self, px: f64) -> f64 {
        (px + self.margin_px) / PX_PER_INCH
    }

    fn y(&self, px: f64) -> f64 {
        self.page_height - (px + self.margin_px) / PX_PER_INCH
    }

    /// Emit a native Visio `CFF Container` (`Type="Group"`) with its body and title subshapes.
    pub fn cff_container(
        &mut self,
        id: usize,
        body_sub_id: usize,
        title_sub_id: usize,
        master: &MasterInfo,
        rect: Rect,
        title_height_px: f64,
        title: &str,
        title_font: &str,
        title_size: f64,
        title_bold: bool,
        num_lanes: usize,
        margins: Margins,
        relationships: &str,
        props: &[(&str, &str)],
    ) -> Result<(), VsdxError> {
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let title_h = title_height_px / PX_PER_INCH;
        let pin_x = self.x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        let id_s = id.to_string();
        let body_s = body_sub_id.to_string();
        let title_s = title_sub_id.to_string();

        self.shapes_writer
            .create_element("Shape")
            .with_attributes([
                ("ID", id_s.as_str()),
                ("NameU", "CFF Container"),
                ("Name", "CFF Container"),
                ("Type", "Group"),
                ("Master", master.id.as_str()),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", pin_x, None)?;
                write_cell_num(w, "PinY", pin_y, None)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, None)?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Inh"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Inh"))?;
                write_cell_str(w, "FillForegnd", PAPER, None)?;
                write_cell_num(w, "FillPattern", 1.0, None)?;
                write_cell_str(w, "LineColor", FRAME_LINE, None)?;
                write_cell_num(w, "LineWeight", FRAME_STROKE / PX_PER_INCH, None)?;
                write_cell_num(w, "LinePattern", 0.0, None)?;
                write_cell_str(w, "Relationships", "0", Some(relationships))?;

                let title_h_s = num(title_h);
                w.create_element("Section")
                    .with_attribute(("N", "User"))
                    .write_inner_content(|w| {
                        write_user_row(w, "numLanes", &num_lanes.to_string(), None, None)?;
                        write_user_row(w, "visHeadingHeight", &title_h_s, Some("IN"), Some("Inh"))?;
                        write_user_row(w, "visShowTitle", "1", None, None)?;
                        write_user_row(w, "visShowPhase", "0", None, None)?;
                        write_user_row(w, "visMargins", "0", Some("IN"), None)?;
                        write_user_row(w, "msvSDContainerLocked", "0", Some("BOOL"), None)?;
                        Ok(())
                    })?;

                write_properties(w, props)?;

                w.create_element("Shapes").write_inner_content(|w| {
                    w.create_element("Shape")
                        .with_attributes([
                            ("ID", body_s.as_str()),
                            ("Type", "Shape"),
                            ("MasterShape", "6"),
                        ])
                        .write_inner_content(|w| {
                            write_cell_num(w, "PinX", width / 2.0, Some("Inh"))?;
                            write_cell_num(w, "PinY", height / 2.0, Some("Inh"))?;
                            write_cell_num(w, "Width", width, Some("Inh"))?;
                            write_cell_num(w, "Height", height, Some("Inh"))?;
                            write_cell_num(w, "LocPinX", width / 2.0, Some("Inh"))?;
                            write_cell_num(w, "LocPinY", height / 2.0, Some("Inh"))?;
                            write_cell_str(w, "FillForegnd", PAPER, None)?;
                            write_cell_num(w, "FillPattern", 1.0, None)?;
                            write_cell_str(w, "LineColor", FRAME_LINE, None)?;
                            write_cell_num(w, "LineWeight", FRAME_STROKE / PX_PER_INCH, None)?;
                            write_cell_num(w, "LinePattern", 0.0, None)?;
                            write_inh_box_geometry(w, width, height)?;
                            Ok(())
                        })?;
                    let title_style = ShapeStyle {
                        fill: Some(PAPER),
                        line: Some(FRAME_LINE),
                        weight: FRAME_STROKE,
                        text: Some(title),
                        font: title_font,
                        size: title_size,
                        bold: title_bold,
                        margins,
                        ..ShapeStyle::default()
                    };
                    w.create_element("Shape")
                        .with_attributes([
                            ("ID", title_s.as_str()),
                            ("Type", "Shape"),
                            ("MasterShape", "7"),
                        ])
                        .write_inner_content(|w| {
                            write_cell_num(w, "PinX", width / 2.0, Some("Inh"))?;
                            write_cell_num(w, "PinY", height - title_h / 2.0, Some("Inh"))?;
                            write_cell_num(w, "Width", width, Some("Inh"))?;
                            write_cell_num(w, "Height", title_h, None)?;
                            write_cell_num(w, "LocPinX", width / 2.0, Some("Inh"))?;
                            write_cell_num(w, "LocPinY", title_h / 2.0, Some("Inh"))?;
                            write_cell_str(w, "FillForegnd", PAPER, None)?;
                            write_cell_num(w, "FillPattern", 1.0, None)?;
                            write_cell_str(w, "LineColor", FRAME_LINE, None)?;
                            write_cell_num(w, "LineWeight", FRAME_STROKE / PX_PER_INCH, None)?;
                            write_cell_num(w, "LinePattern", 0.0, None)?;
                            write_text_block(w, &title_style)?;
                            write_inh_text_box(w, width / 2.0, title_h / 2.0, width, title_h)?;
                            write_text_style(w, title_font, title_size, title_bold, INK)?;
                            write_paragraph(w, Align::Center)?;
                            write_inh_box_geometry(w, width, title_h)?;
                            write_text_elem(w, Some(title))?;
                            Ok(())
                        })?;
                    Ok(())
                })?;
                Ok(())
            })?;
        Ok(())
    }

    /// Emit a native Visio `Swimlane List` (`Type="Shape"`, `LocPinX=0`, `LocPinY=Height`).
    pub fn swimlane_list(
        &mut self,
        id: usize,
        master: &MasterInfo,
        rect: Rect,
        header_width_px: f64,
        relationships: &str,
    ) -> Result<(), VsdxError> {
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let pin_x = self.x(rect.x);
        let pin_y = self.y(rect.y);
        let id_s = id.to_string();
        let heading_h = num(header_width_px / PX_PER_INCH);

        self.shapes_writer
            .create_element("Shape")
            .with_attributes([
                ("ID", id_s.as_str()),
                ("NameU", "Swimlane List"),
                ("Name", "Swimlane List"),
                ("Type", "Shape"),
                ("Master", master.id.as_str()),
                ("UniqueID", SWIMLANE_LIST_GUID),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", pin_x, None)?;
                write_cell_num(w, "PinY", pin_y, None)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, None)?;
                write_cell_num(w, "LocPinX", 0.0, Some("Inh"))?;
                write_cell_num(w, "LocPinY", height, Some("Inh"))?;
                write_cell_str(w, "Relationships", "0", Some(relationships))?;
                w.create_element("Section")
                    .with_attribute(("N", "User"))
                    .write_inner_content(|w| {
                        write_user_row(w, "visHeadingHeight", &heading_h, Some("IN"), None)?;
                        Ok(())
                    })?;
                write_inh_box_geometry(w, width, height)?;
                Ok(())
            })?;
        Ok(())
    }

    /// Emit a native Visio `Swimlane` container (`Type="Group"`) with body and vertical header subshapes.
    pub fn swimlane(
        &mut self,
        id: usize,
        body_sub_id: usize,
        header_sub_id: usize,
        list_id: usize,
        master: &MasterInfo,
        rect: Rect,
        header_width_px: f64,
        lane_name: &str,
        font: &str,
        font_size: f64,
        bold: bool,
        relationships: &str,
        props: &[(&str, &str)],
    ) -> Result<(), VsdxError> {
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let header_h = header_width_px / PX_PER_INCH;
        let pin_x = self.x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        let id_s = id.to_string();
        let body_s = body_sub_id.to_string();
        let header_s = header_sub_id.to_string();
        let heading_formula = format!("Sheet.{list_id}!User.visHeadingHeight");

        self.shapes_writer
            .create_element("Shape")
            .with_attributes([
                ("ID", id_s.as_str()),
                ("NameU", "Swimlane"),
                ("Name", "Swimlane"),
                ("Type", "Group"),
                ("Master", master.id.as_str()),
            ])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", pin_x, None)?;
                write_cell_num(w, "PinY", pin_y, None)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, None)?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Inh"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Inh"))?;
                write_cell_str(w, "FillForegnd", PAPER, None)?;
                write_cell_num(w, "FillPattern", 1.0, None)?;
                write_cell_str(w, "LineColor", FRAME_LINE, None)?;
                write_cell_num(w, "LineWeight", FRAME_STROKE / PX_PER_INCH, None)?;
                write_cell_num(w, "LinePattern", 1.0, None)?;
                write_cell_str(w, "Relationships", "0", Some(relationships))?;

                w.create_element("Section")
                    .with_attribute(("N", "User"))
                    .write_inner_content(|w| {
                        write_user_row(w, "visHeadingText", lane_name, Some("STR"), Some("Inh"))?;
                        write_user_row(
                            w,
                            "SwimlaneListGUID",
                            SWIMLANE_LIST_GUID,
                            Some("GUID"),
                            None,
                        )?;
                        Ok(())
                    })?;

                write_properties(w, props)?;

                w.create_element("Shapes").write_inner_content(|w| {
                    w.create_element("Shape")
                        .with_attributes([
                            ("ID", body_s.as_str()),
                            ("Type", "Shape"),
                            ("MasterShape", "6"),
                        ])
                        .write_inner_content(|w| {
                            write_cell_num(w, "PinX", width / 2.0, Some("Inh"))?;
                            write_cell_num(w, "PinY", height / 2.0, Some("Inh"))?;
                            write_cell_num(w, "Width", width, Some("Inh"))?;
                            write_cell_num(w, "Height", height, Some("Inh"))?;
                            write_cell_num(w, "LocPinX", width / 2.0, Some("Inh"))?;
                            write_cell_num(w, "LocPinY", height / 2.0, Some("Inh"))?;
                            write_cell_str(w, "FillForegnd", PAPER, None)?;
                            write_cell_num(w, "FillPattern", 1.0, None)?;
                            write_cell_str(w, "LineColor", FRAME_LINE, None)?;
                            write_cell_num(w, "LineWeight", FRAME_STROKE / PX_PER_INCH, None)?;
                            write_cell_num(w, "LinePattern", 1.0, None)?;
                            write_inh_box_geometry(w, width, height)?;
                            Ok(())
                        })?;
                    w.create_element("Shape")
                        .with_attributes([
                            ("ID", header_s.as_str()),
                            ("Type", "Shape"),
                            ("MasterShape", "7"),
                        ])
                        .write_inner_content(|w| {
                            write_cell_num(w, "PinX", header_h / 2.0, Some("Inh"))?;
                            write_cell_num(w, "PinY", height / 2.0, Some("Inh"))?;
                            write_cell_num(w, "Width", height, Some("Inh"))?;
                            write_cell_num(w, "Height", header_h, Some(&heading_formula))?;
                            write_cell_num(w, "LocPinX", height / 2.0, Some("Inh"))?;
                            write_cell_num(w, "LocPinY", header_h / 2.0, Some("Inh"))?;
                            write_cell_str(w, "FillForegnd", PAPER, None)?;
                            write_cell_num(w, "FillPattern", 1.0, None)?;
                            write_cell_str(w, "LineColor", FRAME_LINE, None)?;
                            write_cell_num(w, "LineWeight", FRAME_STROKE / PX_PER_INCH, None)?;
                            write_inh_text_box(w, height / 2.0, header_h / 2.0, height, header_h)?;
                            write_text_style(w, font, font_size, bold, INK)?;
                            write_paragraph(w, Align::Center)?;
                            write_inh_box_geometry(w, height, header_h)?;
                            write_text_elem(w, Some(lane_name))?;
                            Ok(())
                        })?;
                    Ok(())
                })?;
                Ok(())
            })?;
        Ok(())
    }

    /// Emit a native Visio master shape (`Process`, `Decision`, `Subprocess`, `Start/End`, `Document`).
    pub fn master_shape(
        &mut self,
        id: usize,
        master: &MasterInfo,
        rect: Rect,
        style: &ShapeStyle<'_>,
    ) -> Result<(), VsdxError> {
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let pin_x = self.x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        let id_s = id.to_string();

        let mut shape_elem = self
            .shapes_writer
            .create_element("Shape")
            .with_attribute(("ID", id_s.as_str()));
        if let Some(name) = style.name {
            shape_elem = shape_elem.with_attributes([("NameU", name), ("Name", name)]);
        }
        shape_elem
            .with_attributes([("Type", "Shape"), ("Master", master.id.as_str())])
            .write_inner_content(|w| {
                write_cell_num(w, "PinX", pin_x, style.pin_x_formula)?;
                write_cell_num(w, "PinY", pin_y, style.pin_y_formula)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, style.height_formula)?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Inh"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Inh"))?;
                write_cell_str(w, "LayerMember", "0", None)?;
                write_common_style(w, style)?;
                if let Some(rel) = style.relationships {
                    write_cell_str(w, "Relationships", "0", Some(rel))?;
                }
                write_connections(w, rect, width, height, style.connections)?;
                write_properties(w, style.props)?;
                write_master_step_geometry(w, &master.name_u, width, height)?;
                write_text_elem(w, style.text)?;
                Ok(())
            })?;
        Ok(())
    }

    /// Emit a dashed horizontal grey divider line across the top of a swimlane body.
    ///
    /// Bound via `GUARD(...)` `ShapeSheet` formulas to the owning `Swimlane` (`lane_sheet_id`) and
    /// `Swimlane List` (`list_sheet_id`) so resizing or moving a swimlane in Visio keeps its
    /// dashed top border aligned automatically.
    #[allow(clippy::too_many_arguments)]
    pub fn lane_divider(
        &mut self,
        id: usize,
        lane_sheet_id: usize,
        list_sheet_id: usize,
        x_start_px: f64,
        x_end_px: f64,
        y_px: f64,
        relationships: &str,
    ) -> Result<(), VsdxError> {
        let bx = self.x(x_start_px);
        let ex = self.x(x_end_px);
        let py = self.y(y_px);
        let width = (ex - bx).max(0.0);
        let id_s = id.to_string();
        let begin_x_f = format!(
            "GUARD(Sheet.{lane_sheet_id}!PinX-Sheet.{lane_sheet_id}!LocPinX+Sheet.{list_sheet_id}!User.visHeadingHeight)"
        );
        let end_x_f = format!(
            "GUARD(Sheet.{lane_sheet_id}!PinX-Sheet.{lane_sheet_id}!LocPinX+Sheet.{lane_sheet_id}!Width)"
        );
        let top_y_f = format!(
            "GUARD(Sheet.{lane_sheet_id}!PinY-Sheet.{lane_sheet_id}!LocPinY+Sheet.{lane_sheet_id}!Height)"
        );
        self.shapes_writer
            .create_element("Shape")
            .with_attributes([
                ("ID", id_s.as_str()),
                ("Type", "Shape"),
                ("LineStyle", "3"),
                ("FillStyle", "3"),
                ("TextStyle", "3"),
            ])
            .write_inner_content(|w| {
                write_cell_num(
                    w,
                    "PinX",
                    f64::midpoint(bx, ex),
                    Some("GUARD((BeginX+EndX)*0.5)"),
                )?;
                write_cell_num(w, "PinY", py, Some("GUARD((BeginY+EndY)*0.5)"))?;
                write_cell_num(w, "Width", width, Some("GUARD(MAX(0,EndX-BeginX))"))?;
                write_cell_num(w, "Height", 0.0, Some("GUARD(0)"))?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("GUARD(Width*0.5)"))?;
                write_cell_num(w, "LocPinY", 0.0, Some("GUARD(0)"))?;
                write_cell_num(w, "BeginX", bx, Some(&begin_x_f))?;
                write_cell_num(w, "BeginY", py, Some(&top_y_f))?;
                write_cell_num(w, "EndX", ex, Some(&end_x_f))?;
                write_cell_num(w, "EndY", py, Some(&top_y_f))?;
                write_cell_num(w, "LockMoveX", 1.0, None)?;
                write_cell_num(w, "LockMoveY", 1.0, None)?;
                write_cell_num(w, "LockBegin", 1.0, None)?;
                write_cell_num(w, "LockEnd", 1.0, None)?;
                write_cell_str(w, "LayerMember", "0", None)?;
                write_cell_num(w, "FillPattern", 0.0, None)?;
                write_cell_str(w, "LineColor", LANE_DIVIDER, None)?;
                write_cell_num(w, "LineWeight", 1.0 / PX_PER_INCH, None)?;
                write_cell_num(w, "LinePattern", 2.0, None)?;
                write_cell_str(w, "Relationships", "0", Some(relationships))?;
                write_properties(w, &[("SimpulRole", "lane-divider")])?;
                w.create_element("Section")
                    .with_attributes([("N", "Geometry"), ("IX", "0")])
                    .write_inner_content(|w| {
                        write_cell_num(w, "NoFill", 1.0, None)?;
                        write_cell_num(w, "NoLine", 0.0, None)?;
                        write_cell_num(w, "NoShow", 0.0, None)?;
                        write_cell_num(w, "NoSnap", 1.0, None)?;
                        w.create_element("Row")
                            .with_attributes([("T", "MoveTo"), ("IX", "1")])
                            .write_inner_content(|w| {
                                write_cell_num(w, "X", 0.0, None)?;
                                write_cell_num(w, "Y", 0.0, None)?;
                                Ok(())
                            })?;
                        w.create_element("Row")
                            .with_attributes([("T", "LineTo"), ("IX", "2")])
                            .write_inner_content(|w| {
                                write_cell_num(w, "X", width, Some("Width"))?;
                                write_cell_num(w, "Y", 0.0, None)?;
                                Ok(())
                            })?;
                        Ok(())
                    })?;
                Ok(())
            })?;
        Ok(())
    }

    /// Emit a lightweight rectangular non-master shape (code box, logo border, or step number badge).
    pub fn box_shape(
        &mut self,
        id: usize,
        rect: Rect,
        style: &ShapeStyle<'_>,
    ) -> Result<(), VsdxError> {
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let pin_x = self.x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        let id_s = id.to_string();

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
                write_cell_num(w, "PinX", pin_x, style.pin_x_formula)?;
                write_cell_num(w, "PinY", pin_y, style.pin_y_formula)?;
                write_cell_num(w, "Width", width, None)?;
                write_cell_num(w, "Height", height, style.height_formula)?;
                write_cell_num(w, "LocPinX", width / 2.0, Some("Width*0.5"))?;
                write_cell_num(w, "LocPinY", height / 2.0, Some("Height*0.5"))?;
                write_cell_str(w, "LayerMember", "0", None)?;
                write_common_style(w, style)?;
                if let Some(rel) = style.relationships {
                    write_cell_str(w, "Relationships", "0", Some(rel))?;
                }
                write_properties(w, style.props)?;
                write_box_geometry(w, width, height)?;
                write_text_elem(w, style.text)?;
                Ok(())
            })?;
        Ok(())
    }

    /// Emit the vector brand mark shape inside the header logo area.
    pub fn logo(&mut self, id: usize, rect: Rect, logo: &Logo) -> Result<(), VsdxError> {
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let sx = width / logo.width;
        let sy = height / logo.height;
        let pin_x = self.x(rect.x) + width / 2.0;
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
                write_properties(w, &[("SimpulRole", "logo-image")])?;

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
        Ok(())
    }

    /// Emit a native Visio `Dynamic connector` glued to step connection points,
    /// relying on Visio's native page `LineJumpCode`/`LineJumpStyle` for crossing arcs.
    pub fn line(
        &mut self,
        id: usize,
        path: &[Point],
        from: Glue,
        to: Glue,
        master: &MasterInfo,
        label: Option<&str>,
        font: &str,
        font_size: f64,
        bold: bool,
        relationships: Option<&str>,
        props: &[(&str, &str)],
    ) -> Result<(), VsdxError> {
        let page_pt = |pt: Point| Point::new(self.x(pt.x), self.y(pt.y));
        let raw_points: Vec<Point> = path.iter().copied().map(page_pt).collect();
        let points = padded_path(&raw_points, master.geometry_rows);
        let (Some(&begin), Some(&end)) = (points.first(), points.last()) else {
            return Ok(());
        };

        let width = end.x - begin.x;
        let height = end.y - begin.y;
        let glue_formula = |g: Glue, is_begin: bool| match g.target {
            GlueTarget::ConnectionRow(row) => format!(
                "PAR(PNT(Sheet.{}!Connections.X{},Sheet.{}!Connections.Y{}))",
                g.sheet,
                row + 1,
                g.sheet,
                row + 1,
            ),
            GlueTarget::Dynamic => {
                if is_begin {
                    "_WALKGLUE(BegTrigger,EndTrigger,WalkPreference)".to_owned()
                } else {
                    "_WALKGLUE(EndTrigger,BegTrigger,WalkPreference)".to_owned()
                }
            }
        };

        let id_s = id.to_string();
        let from_f = glue_formula(from, true);
        let to_f = glue_formula(to, false);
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
                if let Some(rel) = relationships {
                    write_cell_str(w, "Relationships", "0", Some(rel))?;
                }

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

                write_properties(w, props)?;
                write_text_style(w, font, font_size, bold, INK)?;
                w.create_element("Section")
                    .with_attributes([("N", "Geometry"), ("IX", "0")])
                    .write_inner_content(|w| {
                        write_cell_num(w, "NoFill", 1.0, None)?;
                        write_cell_num(w, "NoLine", 0.0, None)?;
                        write_cell_num(w, "NoShow", 0.0, None)?;
                        write_cell_num(w, "NoSnap", 0.0, None)?;
                        write_cell_num(w, "NoQuickDrag", 0.0, None)?;
                        for (index, pt) in points.iter().enumerate() {
                            let kind = if index == 0 {
                                RowKind::Move
                            } else {
                                RowKind::Line
                            };
                            let row_ix = (index + 1).to_string();
                            w.create_element("Row")
                                .with_attributes([("T", kind.as_str()), ("IX", row_ix.as_str())])
                                .write_inner_content(|w| {
                                    write_cell_num(w, "X", pt.x - begin.x, None)?;
                                    write_cell_num(w, "Y", pt.y - begin.y, None)?;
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
            target: from.target,
        });
        self.connects.push(ConnectRecord {
            from_sheet: id,
            from_cell: "EndX",
            from_part: 12,
            to_sheet: to.sheet,
            target: to.target,
        });
        Ok(())
    }

    /// Emit a native Visio `Type="Foreign"` PNG bitmap shape linked via `rIdLogo`.
    pub fn foreign_logo(&mut self, id: usize, rect: Rect) -> Result<(), VsdxError> {
        let width = rect.width / PX_PER_INCH;
        let height = rect.height / PX_PER_INCH;
        let pin_x = self.x(rect.x) + width / 2.0;
        let pin_y = self.y(rect.y) - height / 2.0;
        super::media::write_foreign_logo_shape(&mut self.shapes_writer, id, rect, pin_x, pin_y)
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
                write_connects(w, &self.connects)?;
                Ok(())
            })?;
        Ok(writer.into_inner().into_inner())
    }
}
