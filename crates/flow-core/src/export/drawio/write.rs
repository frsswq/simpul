//! Export a flowchart to native draw.io XML (`.drawio`) using `quick-xml`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Cursor;

use quick_xml::Writer;
use quick_xml::events::attributes::Attribute;
use quick_xml::name::QName;

use crate::geometry::{
    document_box_rect, document_stack_back_rect, layout_flow, shows_number, step_by_id,
};
use crate::header_layout::logo_fit_rect_scaled;
use crate::model::{
    DocumentStyle, Flow, FlowLogo, Point, Rect, Side, Step, StepKind, TextStyle, Waypoint,
};
use crate::pagination::{
    DEFAULT_MAX_COLS_PER_PAGE, encode_page_breaks, opc_gutters, split_flow_pages,
};
use crate::style::{
    DOCUMENT_FONT_SIZE, FONT, FRAME_LINE, FRAME_STROKE, INK, JUMP_SIZE, LANE_DIVIDER,
    NUMBER_FONT_SIZE, STROKE, TEXT_SPACING,
};
use crate::template::SOP_TEMPLATE;
use crate::workbook::{Sheet, Workbook};

use super::split::{SplitPageContext, split_page_title, write_drawio_off_page_connectors};

fn box_style() -> String {
    format!(
        "whiteSpace=wrap;rounded=0;dashed=0;strokeWidth={STROKE};spacingLeft={TEXT_SPACING};spacingRight={TEXT_SPACING};fontFamily={FONT};"
    )
}

fn encode_drawio_style_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '%' => out.push_str("%25"),
            ';' => out.push_str("%3B"),
            '=' => out.push_str("%3D"),
            _ => out.push(ch),
        }
    }
    out
}

fn safe_drawio_display_font(font: &str) -> String {
    font.chars()
        .map(|ch| if matches!(ch, ';' | '=') { ' ' } else { ch })
        .collect()
}

fn simpul_text_style_attrs(style: &TextStyle) -> String {
    let mut out = String::new();
    if let Some(ref font) = style.font {
        out.push_str("simpulFont=");
        out.push_str(&encode_drawio_style_value(font));
        out.push(';');
    }
    if let Some(size) = style.size {
        out.push_str("simpulFontSize=");
        out.push_str(&size.to_string());
        out.push(';');
    }
    if let Some(bold) = style.bold {
        out.push_str(if bold {
            "simpulBold=1;"
        } else {
            "simpulBold=0;"
        });
    }
    out
}

fn step_style(step: &Step) -> String {
    let (shape_part, kind_tag) = match step.kind {
        StepKind::Process => ("", "process"),
        StepKind::Decision => ("shape=mxgraph.flowchart.decision;", "decision"),
        StepKind::Subprocess => ("shape=process;size=0.14;", "subprocess"),
        StepKind::Start => ("shape=mxgraph.dfd.start;", "start"),
        StepKind::End => ("shape=mxgraph.dfd.start;", "end"),
    };
    let doc_style_part = if step.document_style == DocumentStyle::Multiple {
        "simpulDocStyle=multiple;"
    } else {
        ""
    };
    let bold_part = if step.effective_bold() {
        "fontStyle=1;"
    } else {
        ""
    };
    let custom_text = simpul_text_style_attrs(&step.style);
    let span_part = step.end_lane.as_deref().map_or_else(String::new, |el| {
        format!("simpulLane={};simpulEndLane={el};", step.lane)
    });
    let end_track_part = step
        .end_track
        .map_or_else(String::new, |et| format!("simpulEndTrack={et};"));
    format!(
        "whiteSpace=wrap;rounded=0;dashed=0;strokeWidth={STROKE};spacingLeft={TEXT_SPACING};spacingRight={TEXT_SPACING};fontFamily={};{shape_part}fontSize={};{bold_part}simpulKind={kind_tag};simpulCol={};simpulTrack={};{end_track_part}{doc_style_part}{span_part}{custom_text}",
        safe_drawio_display_font(step.effective_font()),
        num(step.effective_font_size()),
        step.col,
        step.track
    )
}

fn number_style() -> String {
    format!(
        "whiteSpace=wrap;rounded=0;fillColor=none;strokeColor={INK};dashed=0;strokeWidth={STROKE};fontFamily={FONT};fontStyle=1;fontSize={NUMBER_FONT_SIZE};fontColor={INK};align=center;verticalAlign=middle;simpulRole=number;"
    )
}

fn document_style() -> String {
    format!(
        "{}shape=document;boundedLbl=1;fontSize={DOCUMENT_FONT_SIZE};align=center;verticalAlign=middle;simpulRole=document;",
        box_style()
    )
}

fn document_back_style() -> String {
    format!(
        "{}shape=document;boundedLbl=1;simpulRole=document-back;",
        box_style()
    )
}

pub(super) fn line_style() -> String {
    format!(
        "edgeStyle=orthogonalEdgeStyle;orthogonalLoop=1;rounded=0;jettySize=20;endArrow=open;strokeWidth={STROKE};jumpStyle=arc;jumpSize={JUMP_SIZE};"
    )
}

/// Escape an XML attribute value including newlines (`&#xa;`) so XML 1.0 attribute-value
/// normalization and draw.io preserve multi-line text (e.g. bulleted document callouts).
pub(super) fn escape_xml_attr_multiline(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' => out.push_str("&#xa;"),
            '\r' => out.push_str("&#xd;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn write_vertex(
    writer: &mut Writer<Cursor<Vec<u8>>>,
    id: &str,
    parent: &str,
    value: &str,
    style: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> std::io::Result<()> {
    let x_s = num(x);
    let y_s = num(y);
    let w_s = num(width);
    let h_s = num(height);
    let escaped_val = escape_xml_attr_multiline(value);
    writer
        .create_element("mxCell")
        .with_attribute(("id", id))
        .with_attribute(Attribute {
            key: QName(b"value"),
            value: Cow::Borrowed(escaped_val.as_bytes()),
        })
        .with_attributes([("style", style), ("vertex", "1"), ("parent", parent)])
        .write_inner_content(|w| {
            w.create_element("mxGeometry")
                .with_attributes([
                    ("x", x_s.as_str()),
                    ("y", y_s.as_str()),
                    ("width", w_s.as_str()),
                    ("height", h_s.as_str()),
                    ("as", "geometry"),
                ])
                .write_empty()?;
            Ok(())
        })?;
    Ok(())
}

fn write_title_object(
    writer: &mut Writer<Cursor<Vec<u8>>>,
    flow: &Flow,
    title: &str,
    title_field: &str,
    code_field: &str,
    style: &str,
    width: f64,
    height: f64,
    is_split_page: bool,
) -> std::io::Result<()> {
    let w_s = num(width);
    let h_s = num(height);
    let mut obj = writer.create_element("object").with_attributes([
        ("id", "title"),
        ("label", title),
        ("simpulRole", "title"),
        ("simpulTemplate", flow.template.as_str()),
    ]);
    if is_split_page {
        obj = obj.with_attribute(("simpulSplitPage", "1"));
    }

    let page_breaks_attr = encode_page_breaks(flow.page_breaks.as_deref());
    let spacing_h_attr = flow.spacing.horizontal.map(|h| h.to_string());
    let spacing_v_attr = flow.spacing.vertical.map(|v| v.to_string());
    let margin_l_attr = flow.spacing.left_margin.map(|m| m.to_string());
    let margin_r_attr = flow.spacing.right_margin.map(|m| m.to_string());
    let col_gaps_attr = flow.spacing.encode_col_gaps();
    let row_gaps_attr = flow.spacing.encode_row_gaps();
    let logo_scale_attr = flow.logo_scale_pct.map(|p| p.to_string());
    let mut extra_attrs: Vec<(String, &str)> = Vec::new();
    if let Some(ref encoded) = page_breaks_attr {
        extra_attrs.push(("simpulPageBreaks".to_owned(), encoded.as_str()));
    }
    if let Some(ref h) = spacing_h_attr {
        extra_attrs.push(("simpulSpacingH".to_owned(), h.as_str()));
    }
    if let Some(ref v) = spacing_v_attr {
        extra_attrs.push(("simpulSpacingV".to_owned(), v.as_str()));
    }
    if let Some(ref ml) = margin_l_attr {
        extra_attrs.push(("simpulMarginL".to_owned(), ml.as_str()));
    }
    if let Some(ref mr) = margin_r_attr {
        extra_attrs.push(("simpulMarginR".to_owned(), mr.as_str()));
    }
    if let Some(ref cg) = col_gaps_attr {
        extra_attrs.push(("simpulColGaps".to_owned(), cg.as_str()));
    }
    if let Some(ref rg) = row_gaps_attr {
        extra_attrs.push(("simpulRowGaps".to_owned(), rg.as_str()));
    }
    if let Some(ref ls) = logo_scale_attr {
        extra_attrs.push(("simpulLogoScale".to_owned(), ls.as_str()));
    }
    for (key, value) in &flow.fields {
        if key == title_field || key == code_field {
            continue;
        }
        if is_valid_xml_attr_suffix(key) {
            extra_attrs.push((format!("simpulField_{key}"), value.as_str()));
        }
    }
    for (attr_name, attr_val) in &extra_attrs {
        obj = obj.with_attribute((attr_name.as_str(), *attr_val));
    }

    obj.write_inner_content(|w| {
        w.create_element("mxCell")
            .with_attributes([("style", style), ("vertex", "1"), ("parent", "1")])
            .write_inner_content(|w| {
                w.create_element("mxGeometry")
                    .with_attributes([
                        ("x", "0"),
                        ("y", "0"),
                        ("width", w_s.as_str()),
                        ("height", h_s.as_str()),
                        ("as", "geometry"),
                    ])
                    .write_empty()?;
                Ok(())
            })?;
        Ok(())
    })?;
    Ok(())
}

fn is_valid_xml_attr_suffix(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

/// Serialize a multi-sheet [`Workbook`] as a multi-`<diagram>` native draw.io `<mxfile>`.
///
/// When a sheet has `page_breaks` enabled and splits into multiple pages, both the full editable
/// sheet and its split pages (`<Sheet> - Page X of Y`) are emitted with native off-page
/// connectors and `simpulSplitPage="1"` metadata so re-opening restores the original sheets.
pub fn write_workbook_drawio(workbook: &Workbook) -> String {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    if writer
        .create_element("mxfile")
        .with_attribute(("host", "simpul"))
        .write_inner_content(|w| {
            for sheet in &workbook.sheets {
                write_diagram_element(w, &sheet.flow, &sheet.id, &sheet.name, None)?;
                let split_pages = split_flow_pages(&sheet.flow, DEFAULT_MAX_COLS_PER_PAGE);
                if split_pages.len() > 1 {
                    for page in &split_pages {
                        let tab_id = format!("{}-page-{}", sheet.id, page.page_number);
                        let tab_name = format!(
                            "{} - Page {} of {}",
                            sheet.name, page.page_number, page.total_pages
                        );
                        let ctx = SplitPageContext {
                            page_number: page.page_number,
                            total_pages: page.total_pages,
                            connectors: &page.off_page_connectors,
                        };
                        write_diagram_element(w, &page.flow, &tab_id, &tab_name, Some(ctx))?;
                    }
                }
            }
            Ok(())
        })
        .is_err()
    {
        return String::new();
    }
    let mut xml = String::from_utf8(writer.into_inner().into_inner()).unwrap_or_default();
    xml.push('\n');
    xml
}

/// Serialize `flow` as native draw.io XML with swimlane containers, child step badges,
/// child document callouts, native shapes, and orthogonal connectors (plus split-page tabs
/// when `page_breaks` splits the diagram into multiple pages).
pub fn write_drawio(flow: &Flow) -> String {
    let template = &SOP_TEMPLATE;
    let title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    let diagram_name = if title.is_empty() { "Page-1" } else { title };
    let wb = Workbook {
        sheets: vec![Sheet {
            id: flow.id.clone(),
            name: diagram_name.to_owned(),
            flow: flow.clone(),
        }],
        active_sheet: 0,
    };
    write_workbook_drawio(&wb)
}

fn write_diagram_element(
    w: &mut Writer<Cursor<Vec<u8>>>,
    flow: &Flow,
    diagram_id: &str,
    diagram_name: &str,
    split_ctx: Option<SplitPageContext<'_>>,
) -> std::io::Result<()> {
    let layout = layout_flow(flow);
    let (left_gutter, right_gutter) = split_ctx
        .as_ref()
        .map_or((0.0, 0.0), |ctx| opc_gutters(ctx.connectors));
    let mut frame = layout.frame.clone();
    if left_gutter > 0.0 || right_gutter > 0.0 {
        frame.width += left_gutter + right_gutter;
        frame.title.width = frame.width;
        frame.code.x = frame.width - frame.code.width;
        for lane in &mut frame.lanes {
            lane.rect.width = frame.width;
        }
    }
    let frame = &frame;
    let template = &SOP_TEMPLATE;
    let steps = step_by_id(flow);
    let paths = &layout.line_paths;

    let base_title = flow
        .fields
        .get(template.title_field)
        .map_or("", String::as_str);
    let owned_split_title = split_ctx
        .as_ref()
        .map(|ctx| split_page_title(base_title, ctx.page_number, ctx.total_pages));
    let title = owned_split_title.as_deref().unwrap_or(base_title);
    let code = flow
        .fields
        .get(template.code_field)
        .map_or("", String::as_str);

    w.create_element("diagram")
        .with_attributes([("id", diagram_id), ("name", diagram_name)])
        .write_inner_content(|w| {
            w.create_element("mxGraphModel")
                .with_attributes([
                    ("grid", "1"),
                    ("gridSize", "10"),
                    ("guides", "1"),
                    ("connect", "1"),
                    ("arrows", "1"),
                    ("page", "0"),
                    ("math", "0"),
                    ("shadow", "0"),
                ])
                .write_inner_content(|w| {
                    w.create_element("root").write_inner_content(|w| {
                        w.create_element("mxCell")
                            .with_attribute(("id", "0"))
                            .write_empty()?;
                        w.create_element("mxCell")
                            .with_attributes([("id", "1"), ("parent", "0")])
                            .write_empty()?;

                        let title_font = safe_drawio_display_font(flow.effective_title_font());
                        let title_size = flow.effective_title_font_size();
                        let title_bold_flag = i32::from(flow.effective_title_bold());
                        let title_style = format!(
                            "whiteSpace=wrap;rounded=0;strokeColor={FRAME_LINE};dashed=0;strokeWidth={FRAME_STROKE};spacingLeft={};spacingRight={};fontFamily={title_font};fontStyle={title_bold_flag};fontSize={};align=center;verticalAlign=middle;simpulRole=title;{}",
                            num(frame.logo.width + 28.0),
                            num(frame.code.width + 28.0),
                            num(title_size),
                            simpul_text_style_attrs(&flow.title_style),
                        );
                        write_title_object(
                            w,
                            flow,
                            title,
                            template.title_field,
                            template.code_field,
                            &title_style,
                            frame.title.width,
                            frame.title.height,
                            split_ctx.is_some(),
                        )?;

                        let logo_box_style = format!(
                            "whiteSpace=wrap;rounded=0;fillColor=none;strokeColor={FRAME_LINE};dashed=0;strokeWidth={FRAME_STROKE};simpulRole=logo;"
                        );
                        write_vertex(
                            w,
                            "logo",
                            "1",
                            "",
                            &logo_box_style,
                            0.0,
                            0.0,
                            frame.logo.width,
                            frame.logo.height,
                        )?;

                        let logo_scale = flow.effective_logo_scale();
                        if let Some(FlowLogo::Png {
                            width,
                            height,
                            data_base64,
                        }) = &flow.logo
                        {
                            let mark = logo_fit_rect_scaled(
                                frame.logo,
                                f64::from(*width),
                                f64::from(*height),
                                logo_scale,
                            );
                            let logo_img_style = format!(
                                "shape=image;imageAspect=1;aspect=fixed;image=data:image/png,{data_base64};simpulRole=logo-image;"
                            );
                            write_vertex(
                                w,
                                "logo-image",
                                "1",
                                "",
                                &logo_img_style,
                                mark.x,
                                mark.y,
                                mark.width,
                                mark.height,
                            )?;
                        }

                        let code_font = safe_drawio_display_font(flow.effective_code_font());
                        let code_size = flow.effective_code_font_size();
                        let code_bold_flag = i32::from(flow.effective_code_bold());
                        let code_style = format!(
                            "whiteSpace=wrap;rounded=0;fillColor=none;strokeColor=none;dashed=0;spacingRight=16;fontFamily={code_font};fontStyle={code_bold_flag};fontSize={};align=right;verticalAlign=middle;simpulRole=code;{}",
                            num(code_size),
                            simpul_text_style_attrs(&flow.code_style),
                        );
                        write_vertex(
                            w,
                            "code",
                            "1",
                            code,
                            &code_style,
                            frame.code.x,
                            0.0,
                            frame.code.width,
                            frame.code.height,
                        )?;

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
                                    let (exit_x, exit_y) =
                                        step_fraction(from.kind, from_side, from_frac);
                                    let (entry_x, entry_y) =
                                        step_fraction(to.kind, to_side, to_frac);
                                    let from_override = line
                                        .from
                                        .side
                                        .map_or_else(String::new, |s| {
                                            format!("simpulFromSide={};", s.as_str())
                                        });
                                    let to_override = line
                                        .to
                                        .side
                                        .map_or_else(String::new, |s| {
                                            format!("simpulToSide={};", s.as_str())
                                        });
                                    let from_anchor_attr = line
                                        .from
                                        .anchor
                                        .map_or_else(String::new, |a| {
                                            format!("simpulFromAnchor={a};")
                                        });
                                    let to_anchor_attr = line
                                        .to
                                        .anchor
                                        .map_or_else(String::new, |a| {
                                            format!("simpulToAnchor={a};")
                                        });
                                    let via_override = Waypoint::encode_list(&line.via, '|')
                                        .map_or_else(String::new, |v| format!("simpulVia={v};"));
                                    let bold_part = if line.effective_bold() {
                                        "fontStyle=1;"
                                    } else {
                                        ""
                                    };
                                    let custom_text = simpul_text_style_attrs(&line.style);
                                    let edge_style = format!(
                                        "{edge_base}fontFamily={};fontSize={};{bold_part}exitX={};exitY={};exitDx=0;exitDy=0;entryX={};entryY={};entryDx=0;entryDy=0;{from_override}{to_override}{from_anchor_attr}{to_anchor_attr}{via_override}{custom_text}",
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
                                    let label_val = escape_xml_attr_multiline(
                                        line.label.as_deref().unwrap_or(""),
                                    );
                                    let label_x = line.label.as_ref().map(|_| num(label_offset(path)));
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
                                            if let Some(ref lx) = label_x {
                                                geom = geom.with_attribute(("x", lx.as_str()));
                                            }
                                            geom.with_attributes([
                                                ("relative", "1"),
                                                ("as", "geometry"),
                                            ])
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
                                                Ok(())
                                            })?;
                                            Ok(())
                                        })?;
                                }

                                let mut lane_top: HashMap<&str, f64> = HashMap::new();
                                let pool_top = frame.lanes.first().map_or(0.0, |l| l.rect.y);
                                let pool_height: f64 =
                                    frame.lanes.iter().map(|l| l.rect.height).sum();
                                if !frame.lanes.is_empty() {
                                    let pool_style = "swimlane;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontal=0;startSize=0;horizontalStack=0;collapsible=0;marginBottom=0;fillColor=none;strokeColor=none;simpulRole=pool;";
                                    write_vertex(
                                        w,
                                        "pool",
                                        "1",
                                        "",
                                        pool_style,
                                        0.0,
                                        pool_top,
                                        frame.width,
                                        pool_height,
                                    )?;
                                }
                                for (lane_idx, lane) in frame.lanes.iter().enumerate() {
                                    lane_top.insert(lane.id.as_str(), lane.rect.y);
                                    let lane_model = &flow.lanes[lane_idx];
                                    let bold_val = if lane_model.effective_bold() { "1" } else { "0" };
                                    let custom_text = simpul_text_style_attrs(&lane_model.style);
                                    let lane_style = format!(
                                        "swimlane;whiteSpace=wrap;rounded=0;strokeColor={FRAME_LINE};dashed=0;horizontal=0;startSize={};strokeWidth={FRAME_STROKE};spacingLeft=8;spacingRight=8;separatorColor={LANE_DIVIDER};collapsible=0;fontFamily={};fontStyle={bold_val};fontSize={};simpulRole=lane;{custom_text}",
                                        num(lane.header.width),
                                        safe_drawio_display_font(lane_model.effective_font()),
                                        num(lane_model.effective_font_size()),
                                    );
                                    write_vertex(
                                        w,
                                        &format!("lane-{}", lane.id),
                                        "pool",
                                        &lane.name,
                                        &lane_style,
                                        0.0,
                                        lane.rect.y - pool_top,
                                        lane.rect.width,
                                        lane.rect.height,
                                    )?;
                                }

                                let num_style = number_style();
                                let doc_style = document_style();
                                let doc_back_style = document_back_style();
                                for step in &flow.steps {
                                    let Some(raw_rect) = layout.step_rect(&step.id) else {
                                        continue;
                                    };
                                    let rect = Rect::new(
                                        raw_rect.x + left_gutter,
                                        raw_rect.y,
                                        raw_rect.width,
                                        raw_rect.height,
                                    );
                                    let (parent, dy) = if step.is_multi_lane() {
                                        ("1".to_owned(), 0.0)
                                    } else {
                                        match lane_top.get(step.lane.as_str()) {
                                            Some(&top) => (format!("lane-{}", step.lane), top),
                                            None => ("1".to_owned(), 0.0),
                                        }
                                    };
                                    let step_cell_id = format!("step-{}", step.id);
                                    write_vertex(
                                        w,
                                        &step_cell_id,
                                        &parent,
                                        &step.text,
                                        &step_style(step),
                                        rect.x,
                                        rect.y - dy,
                                        rect.width,
                                        rect.height,
                                    )?;
                                    if shows_number(step) {
                                        write_vertex(
                                            w,
                                            &format!("number-{}", step.id),
                                            &step_cell_id,
                                            &step.number,
                                            &num_style,
                                            0.0,
                                            0.0,
                                            16.0,
                                            14.0,
                                        )?;
                                    }
                                    if step.kind.allows_document()
                                        && let Some(ref document) = step.document
                                    {
                                        if step.document_style == DocumentStyle::Multiple {
                                            let back =
                                                document_stack_back_rect(rect, Some(document));
                                            write_vertex(
                                                w,
                                                &format!("document-back-{}", step.id),
                                                &step_cell_id,
                                                "",
                                                &doc_back_style,
                                                back.x - rect.x,
                                                back.y - rect.y,
                                                back.width,
                                                back.height,
                                            )?;
                                        }
                                        let doc = document_box_rect(rect, Some(document));
                                        write_vertex(
                                            w,
                                            &format!("document-{}", step.id),
                                            &step_cell_id,
                                            document,
                                            &doc_style,
                                            doc.x - rect.x,
                                            doc.y - rect.y,
                                            doc.width,
                                            doc.height,
                                        )?;
                                    }
                                }
                                if let Some(ref ctx) = split_ctx {
                                    write_drawio_off_page_connectors(
                                        w,
                                        flow,
                                        &layout,
                                        ctx.connectors,
                                        frame.width,
                                        left_gutter,
                                    )?;
                                }
                                Ok(())
                            })?;
                            Ok(())
                        })?;
                    Ok(())
                })?;
    Ok(())
}

fn label_offset(path: &[Point]) -> f64 {
    let lengths: Vec<f64> = path
        .windows(2)
        .map(|pair| (pair[1].x - pair[0].x).abs() + (pair[1].y - pair[0].y).abs())
        .collect();
    let total: f64 = lengths.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    let first = lengths.first().copied().unwrap_or(0.0);
    let along = 24.0_f64.min(first / 2.0);
    -1.0 + (2.0 * along) / total
}

pub(super) const fn fraction(side: Side, at: f64) -> (f64, f64) {
    match side {
        Side::Left => (0.0, at),
        Side::Right => (1.0, at),
        Side::Top => (at, 0.0),
        Side::Bottom => (at, 1.0),
    }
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

pub(super) fn num(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    let normalized = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{normalized}")
}
