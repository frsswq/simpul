//! Soft Visio `ShapeSheet` formula helpers and callout emission for multi-lane (cross-lane) steps.
//!
//! Cross-lane steps live at `Swimlane List` level (not inside any single `Swimlane` container)
//! and bind their `PinY` and `Height` with soft (non-`GUARD`) formulas referencing their top and
//! bottom spanned `Swimlane` shapes. Resizing those swimlanes in Visio stretches or shrinks the
//! box and keeps its attached number badge and document callout anchored, while still allowing
//! manual user overrides in Visio.

use std::collections::HashMap;

use crate::anchors::{
    anchor_permille_to_frac, end_point_step_at, frac_to_anchor_permille, step_connection_ports,
};
use crate::geometry::{
    ComputedLayout, DOC_STACK_DX, DOC_STACK_DY, document_box_rect, document_stack_back_rect,
    end_point_rect, number_box_rect,
};
use crate::model::{DEFAULT_ANCHOR_PERMILLE, Flow, Point, Rect, Side};
use crate::style::{
    DOCUMENT_FONT_SIZE, FONT, INK, NUMBER_FONT_SIZE, PAPER, PX_PER_INCH, STROKE, TEXT_SPACING,
};

use super::VsdxError;
use super::package::{MasterInfo, num};
use super::page::{Margins, PageWriter, ShapeStyle};

/// Per-step Visio local connection points (rows `0..4` are always canonical `[Left, Right, Top, Bottom]`
/// midpoints matching `connection_row`; additional rows `4..` hold per-row and custom anchored ports).
pub(super) struct StepConnectionTable {
    entries: HashMap<String, Vec<(Side, u16, Point)>>,
}

impl StepConnectionTable {
    pub(super) fn build(flow: &Flow, layout: &ComputedLayout) -> Self {
        let mut entries: HashMap<String, Vec<(Side, u16, Point)>> =
            HashMap::with_capacity(flow.steps.len());

        for step in &flow.steps {
            let Some(rect) = layout.step_rect(&step.id) else {
                continue;
            };
            let local_rect = Rect::new(0.0, 0.0, rect.width, rect.height);
            let mut rows: Vec<(Side, u16, Point)> =
                [Side::Left, Side::Right, Side::Top, Side::Bottom]
                    .into_iter()
                    .map(|side| {
                        (
                            side,
                            DEFAULT_ANCHOR_PERMILLE,
                            end_point_rect(local_rect, side),
                        )
                    })
                    .collect();

            if step.is_multi_row() {
                for port in step_connection_ports(flow, layout, step) {
                    if let Some(p) = port.anchor
                        && !rows
                            .iter()
                            .any(|&(s, ep, _)| s == port.side && ep.abs_diff(p) <= 2)
                    {
                        let local_pt = Point::new(port.point.x - rect.x, port.point.y - rect.y);
                        rows.push((port.side, p, local_pt));
                    }
                }
            }
            entries.insert(step.id.clone(), rows);
        }

        // Ensure every connector's resolved non-midpoint anchor has a matching connection row.
        for (idx, line) in flow.lines.iter().enumerate() {
            let (from_side, to_side) = layout
                .resolved_ends
                .get(idx)
                .copied()
                .unwrap_or((Side::Right, Side::Left));
            let (from_frac, to_frac) = layout
                .resolved_anchors
                .get(idx)
                .copied()
                .unwrap_or((0.5, 0.5));
            for (step_id, side, frac) in [
                (line.from.step.as_str(), from_side, from_frac),
                (line.to.step.as_str(), to_side, to_frac),
            ] {
                let p = frac_to_anchor_permille(frac);
                if p == DEFAULT_ANCHOR_PERMILLE {
                    continue;
                }
                let Some(step) = flow.steps.iter().find(|s| s.id == step_id) else {
                    continue;
                };
                let Some(rect) = layout.step_rect(step_id) else {
                    continue;
                };
                let rows = entries.entry(step_id.to_owned()).or_default();
                if !rows
                    .iter()
                    .any(|&(s, ep, _)| s == side && ep.abs_diff(p) <= 2)
                {
                    let local_rect = Rect::new(0.0, 0.0, rect.width, rect.height);
                    let pt = end_point_step_at(
                        step.kind,
                        local_rect,
                        side,
                        anchor_permille_to_frac(Some(p)),
                    );
                    rows.push((side, p, pt));
                }
            }
        }

        Self { entries }
    }

    pub(super) fn points_for(&self, step_id: &str) -> Vec<Point> {
        self.entries
            .get(step_id)
            .map_or_default(|rows| rows.iter().map(|&(_, _, pt)| pt).collect())
    }

    pub(super) fn row_for(&self, step_id: &str, side: Side, permille: u16) -> usize {
        if let Some(rows) = self.entries.get(step_id)
            && let Some(idx) = rows
                .iter()
                .position(|&(s, ep, _)| s == side && ep.abs_diff(permille) <= 2)
        {
            return idx;
        }
        match side {
            Side::Left => 0,
            Side::Right => 1,
            Side::Top => 2,
            Side::Bottom => 3,
        }
    }
}

/// Owned soft `ShapeSheet` formulas for `PinX`, `PinY`, and `Height` (no `GUARD`).
#[derive(Debug, Default)]
pub(super) struct SoftPosFormulas {
    pub pin_x: Option<String>,
    pub pin_y: Option<String>,
    pub height: Option<String>,
}

/// Soft (non-`GUARD`) `PinY` and `Height` formulas tying a multi-lane step's top and bottom edges
/// to `top_lane_sheet`'s top edge (`- top_inset_in`) and `bot_lane_sheet`'s bottom edge (`+ bot_inset_in`).
pub(super) fn multi_lane_step_formulas(
    top_lane_sheet: usize,
    bot_lane_sheet: usize,
    top_inset_in: f64,
    bot_inset_in: f64,
) -> SoftPosFormulas {
    let top_expr = format!(
        "(Sheet.{top_lane_sheet}!PinY+Sheet.{top_lane_sheet}!Height*0.5-{})",
        num(top_inset_in)
    );
    let bot_expr = format!(
        "(Sheet.{bot_lane_sheet}!PinY-Sheet.{bot_lane_sheet}!Height*0.5+{})",
        num(bot_inset_in)
    );
    SoftPosFormulas {
        pin_x: None,
        pin_y: Some(format!("({top_expr}+{bot_expr})*0.5")),
        height: Some(format!("MAX(0.5,{top_expr}-{bot_expr})")),
    }
}

/// Soft formulas anchoring a top-left step number badge to its parent step `step_sheet`.
pub(super) fn badge_anchor_formulas(step_sheet: usize) -> SoftPosFormulas {
    SoftPosFormulas {
        pin_x: Some(format!(
            "Sheet.{step_sheet}!PinX-Sheet.{step_sheet}!Width*0.5+Width*0.5"
        )),
        pin_y: Some(format!(
            "Sheet.{step_sheet}!PinY+Sheet.{step_sheet}!Height*0.5-Height*0.5"
        )),
        height: None,
    }
}

/// Soft formulas anchoring a bottom-right document callout (or its stacked back sheet) to `step_sheet`.
pub(super) fn doc_anchor_formulas(step_sheet: usize, stack_back: bool) -> SoftPosFormulas {
    // Front sheet: x = step.right - DOC_W/3 -> PinX = step.right + DOC_W/6 = step.PinX + step.Width/2 + Width/6
    //              y = step.bottom - DOC_H/2 -> center_y = step.bottom -> PinY = step.PinY - step.Height/2
    if stack_back {
        let dx_in = DOC_STACK_DX / PX_PER_INCH;
        // Screen Y-down DOC_STACK_DY (-4px) maps to +4/96 in in Visio Y-up coordinates.
        let dy_in = -DOC_STACK_DY / PX_PER_INCH;
        SoftPosFormulas {
            pin_x: Some(format!(
                "Sheet.{step_sheet}!PinX+Sheet.{step_sheet}!Width*0.5+Width/6+{}",
                num(dx_in)
            )),
            pin_y: Some(format!(
                "Sheet.{step_sheet}!PinY-Sheet.{step_sheet}!Height*0.5+{}",
                num(dy_in)
            )),
            height: None,
        }
    } else {
        SoftPosFormulas {
            pin_x: Some(format!(
                "Sheet.{step_sheet}!PinX+Sheet.{step_sheet}!Width*0.5+Width/6"
            )),
            pin_y: Some(format!(
                "Sheet.{step_sheet}!PinY-Sheet.{step_sheet}!Height*0.5"
            )),
            height: None,
        }
    }
}

/// Emit callout-linked step number badges and native `Document` master callouts for all steps.
pub(super) fn emit_step_callouts(
    page: &mut PageWriter,
    flow: &Flow,
    layout: &ComputedLayout,
    list_id: usize,
    doc_master: &MasterInfo,
    lane_sheet_by_id: &HashMap<&str, usize>,
    step_sheet_ids: &[usize],
    badge_sheet_ids: &[Option<usize>],
    doc_back_sheet_ids: &[Option<usize>],
    doc_sheet_ids: &[Option<usize>],
) -> Result<(), VsdxError> {
    for (idx, step) in flow.steps.iter().enumerate() {
        let Some(rect) = layout.step_rect(&step.id) else {
            continue;
        };
        let sid = step_sheet_ids[idx];
        let is_multi = step.is_multi_lane();
        let lane_clause = if is_multi {
            Some(format!("DEPENDSON(4,Sheet.{list_id}!SheetRef())"))
        } else {
            lane_sheet_by_id.get(step.lane.as_str()).map(|lsheet| {
                format!("DEPENDSON(4,Sheet.{list_id}!SheetRef(),Sheet.{lsheet}!SheetRef())")
            })
        };
        let callout_rel = match lane_clause {
            Some(lc) => format!("SUM(DEPENDSON(6,Sheet.{sid}!SheetRef()),{lc})"),
            None => format!("SUM(DEPENDSON(6,Sheet.{sid}!SheetRef()))"),
        };

        if let Some(bid) = badge_sheet_ids[idx] {
            let props = [("SimpulRole", "number"), ("ParentStepId", step.id.as_str())];
            let anchor = is_multi.then(|| badge_anchor_formulas(sid));
            page.box_shape(
                bid,
                number_box_rect(rect),
                &ShapeStyle {
                    fill: Some(PAPER),
                    line: Some(INK),
                    weight: STROKE,
                    text: Some(&step.number),
                    font: FONT,
                    size: NUMBER_FONT_SIZE,
                    bold: true,
                    margins: Margins {
                        left: Some(0.0),
                        right: Some(0.0),
                        top: Some(0.0),
                        bottom: Some(0.0),
                    },
                    relationships: Some(&callout_rel),
                    props: &props,
                    pin_x_formula: anchor.as_ref().and_then(|a| a.pin_x.as_deref()),
                    pin_y_formula: anchor.as_ref().and_then(|a| a.pin_y.as_deref()),
                    ..ShapeStyle::default()
                },
            )?;
        }

        if let Some(dbid) = doc_back_sheet_ids[idx] {
            let props = [
                ("SimpulRole", "document-back"),
                ("ParentStepId", step.id.as_str()),
            ];
            let anchor = is_multi.then(|| doc_anchor_formulas(sid, true));
            page.master_shape(
                dbid,
                doc_master,
                document_stack_back_rect(rect, step.document.as_deref()),
                &ShapeStyle {
                    fill: Some(PAPER),
                    line: Some(INK),
                    weight: STROKE,
                    text: None,
                    font: FONT,
                    size: DOCUMENT_FONT_SIZE,
                    relationships: Some(&callout_rel),
                    props: &props,
                    pin_x_formula: anchor.as_ref().and_then(|a| a.pin_x.as_deref()),
                    pin_y_formula: anchor.as_ref().and_then(|a| a.pin_y.as_deref()),
                    ..ShapeStyle::default()
                },
            )?;
        }

        if let (Some(did), Some(document)) = (doc_sheet_ids[idx], step.document.as_deref()) {
            let props = [
                ("SimpulRole", "document"),
                ("ParentStepId", step.id.as_str()),
            ];
            let anchor = is_multi.then(|| doc_anchor_formulas(sid, false));
            page.master_shape(
                did,
                doc_master,
                document_box_rect(rect, Some(document)),
                &ShapeStyle {
                    fill: Some(PAPER),
                    line: Some(INK),
                    weight: STROKE,
                    text: Some(document),
                    font: FONT,
                    size: DOCUMENT_FONT_SIZE,
                    margins: Margins {
                        left: Some(TEXT_SPACING),
                        right: Some(TEXT_SPACING),
                        bottom: Some(8.0),
                        ..Margins::default()
                    },
                    relationships: Some(&callout_rel),
                    props: &props,
                    pin_x_formula: anchor.as_ref().and_then(|a| a.pin_x.as_deref()),
                    pin_y_formula: anchor.as_ref().and_then(|a| a.pin_y.as_deref()),
                    ..ShapeStyle::default()
                },
            )?;
        }
    }
    Ok(())
}
