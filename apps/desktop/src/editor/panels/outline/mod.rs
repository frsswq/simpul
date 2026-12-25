//! Collapsible, resizable right outline sidebar listing the active sheet's flowchart steps
//! from start to finish in logical execution order, with live two-way sync against the canvas.

mod actions;

use std::collections::HashMap;

use flow_core::{
    AuditSeverity, Flow, FlowAudit, FlowDiagnostic, OutlineNext, OutlineRow, Step, StepKind,
    audit_flow, step_by_id,
};
use rune::{Cursor, Drag, El, Phase, ScrollSpec, Tx, col, el, row, text_input};

use super::super::FlowchartEditor;
use super::super::icons::{
    ICON_CLOSE, ICON_OUTLINE, ICON_PLUS, ICON_TRASH, shape_icon_svg, svg_icon,
};
use super::super::state::{EditorMode, OUTLINE_SIDEBAR_SLOT, OutlineInteraction};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD, DESTRUCTIVE,
    DESTRUCTIVE_BG, FOREGROUND, HOVER, ICON_SM, MUTED_FOREGROUND, RADIUS_SM, RADIUS_XS, RING,
    SIDEBAR, SIDEBAR_BORDER, SPACE_1, SPACE_1_5, SPACE_2, SPACE_3, SUCCESS, SUCCESS_BG,
    TYPE_CAPTION, TYPE_CONTROL, TYPE_LABEL, TYPE_NUMERIC, WARNING, WARNING_BG, WEIGHT_MEDIUM,
    WEIGHT_NORMAL, WEIGHT_SEMIBOLD, rgb, typeset, typeset_with,
};

impl FlowchartEditor {
    /// Render the collapsible, resizable right outline sidebar when expanded.
    pub(in crate::editor) fn render_outline_sidebar(&self) -> Option<El> {
        let state = self.slots.get(&OUTLINE_SIDEBAR_SLOT)?;
        if !state.is_open() {
            return None;
        }
        let sidebar_width = state.width;
        let interaction = state.interaction.clone();
        let resizing = matches!(self.mode, EditorMode::ResizingOutlineSidebar { .. });
        let outline = self.cached_outline();
        let flow = self.flow();
        let audit = audit_flow(flow);
        let steps_by_id = step_by_id(flow);
        let total_steps = flow.steps.len();

        let mut rows_col = col().w_full().padding(SPACE_1_5).gap(SPACE_1);
        if total_steps > 0 {
            rows_col = rows_col.child(render_audit_summary(&audit));
        }
        for item in &outline.steps {
            rows_col = rows_col.child(self.render_outline_row(item, &interaction, &steps_by_id));
        }
        if !outline.disconnected.is_empty() {
            rows_col = rows_col.child(el().w_full().px(SPACE_1).pt(SPACE_2).pb(2.0).child(
                typeset_with(
                    TYPE_CAPTION,
                    WEIGHT_SEMIBOLD,
                    MUTED_FOREGROUND,
                    format!("DISCONNECTED ({})", outline.disconnected.len()),
                ),
            ));
            for item in &outline.disconnected {
                rows_col =
                    rows_col.child(self.render_outline_row(item, &interaction, &steps_by_id));
            }
        }
        if total_steps == 0 {
            rows_col = rows_col.child(
                el().w_full()
                    .py(28.0)
                    .center()
                    .child(typeset(TYPE_LABEL, "No steps in this sheet yet.")),
            );
        }

        let resize_handle = el()
            .key("outline-resize-handle")
            .w(5.0)
            .h_full()
            .fill(rgb(if resizing {
                ACCENT_BORDER
            } else {
                SIDEBAR_BORDER
            }))
            .cursor(Cursor::ResizeEw)
            .on_drag(
                move |s: &mut FlowchartEditor, drag: &mut Drag, tx: &mut Tx| match drag.phase {
                    Phase::Down => {
                        s.mode = EditorMode::ResizingOutlineSidebar {
                            start_screen_x: f64::from(drag.window[0]),
                            initial_width: sidebar_width,
                        };
                    }
                    Phase::Move => s.on_drag_move(drag.window, tx),
                    Phase::Up => s.mode = EditorMode::Idle,
                },
            );

        let header = row()
            .w_full()
            .h(34.0)
            .px(SPACE_3)
            .items_center()
            .justify_between()
            .fill(rgb(BACKGROUND))
            .border_sides([0.0, 0.0, 1.0, 0.0], rgb(BORDER_SUBTLE))
            .child(
                row()
                    .items_center()
                    .gap(SPACE_1_5)
                    .child(svg_icon(ICON_OUTLINE, ICON_SM, MUTED_FOREGROUND))
                    .child(typeset_with(
                        TYPE_CONTROL,
                        WEIGHT_SEMIBOLD,
                        FOREGROUND,
                        format!("Outline ({total_steps})"),
                    )),
            )
            .child(
                el().key("outline-close")
                    .size(22.0, 22.0)
                    .center()
                    .radius(RADIUS_SM)
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help("Close Outline Sidebar")
                    .on_press(|s: &mut FlowchartEditor| s.close_outline_sidebar())
                    .child(svg_icon(ICON_CLOSE, ICON_SM, MUTED_FOREGROUND)),
            );

        let body = col()
            .key("outline-sidebar-body")
            .w(sidebar_width)
            .h_full()
            .fill(rgb(SIDEBAR))
            .child(header)
            .child(
                col()
                    .key("outline-list-scroll")
                    .grow(1.0)
                    .min_h(0.0)
                    .w_full()
                    .scroll(ScrollSpec::default())
                    .child(rows_col),
            );

        Some(
            row()
                .key("outline-sidebar")
                .h_full()
                .child(resize_handle)
                .child(body),
        )
    }

    fn render_outline_row(
        &self,
        item: &OutlineRow,
        interaction: &OutlineInteraction,
        steps_by_id: &HashMap<&str, &Step>,
    ) -> El {
        let flow = self.flow();
        let Some(&step) = steps_by_id.get(item.step_id.as_str()) else {
            return el();
        };
        let step_id = step.id.clone();
        let is_selected = self.selection.contains(&step.id)
            || self.selected_document().as_deref() == Some(step.id.as_str());
        let is_swap_target = matches!(
            &self.mode,
            EditorMode::DraggingOutlineRow {
                target_step: Some(tid),
                moved: true,
                ..
            } if tid == &step.id
        );
        let lane_name = flow
            .lanes
            .iter()
            .find(|l| l.id == step.lane)
            .map_or("Role", |l| l.name.as_str());

        let editing_activity = matches!(
            interaction,
            OutlineInteraction::EditingActivity { step_id: id } if id == &step.id
        );
        let editing_doc = matches!(
            interaction,
            OutlineInteraction::EditingDocument { step_id: id } if id == &step.id
        );
        let picking_kind = matches!(
            interaction,
            OutlineInteraction::PickingType { step_id: id } if id == &step.id
        );
        let picking_lane = matches!(
            interaction,
            OutlineInteraction::PickingRole { step_id: id } if id == &step.id
        );

        let sid_sel = step_id.clone();
        let sid_edit = step_id.clone();
        let sid_kind = step_id.clone();
        let sid_lane = step_id.clone();
        let sid_doc = step_id.clone();
        let sid_del = step_id.clone();
        let sid_add = step_id.clone();

        let activity_el = if editing_activity {
            el().grow(1.0)
                .min_w(0.0)
                .px(SPACE_1)
                .py(2.0)
                .radius(RADIUS_XS)
                .fill(rgb(CARD))
                .border(1.0, rgb(RING))
                .child(
                    text_input(&self.outline_input, TYPE_CONTROL.to_rune())
                        .key("outline-inline-input")
                        .label("Outline step text")
                        .single_line()
                        .w_full()
                        .color(rgb(FOREGROUND))
                        .on_edit(|s: &mut FlowchartEditor| &mut s.outline_input)
                        .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| {
                            let val = s.outline_input.text.clone();
                            s.commit_outline_text_edit(val, tx);
                        }),
                )
        } else {
            el().key(format!("ol-act-{step_id}"))
                .grow(1.0)
                .min_w(0.0)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                    s.outline_select_step(&sid_sel);
                    let _ = tx;
                })
                .on_double_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                    s.outline_begin_edit_activity(&sid_edit, tx);
                })
                .child(
                    typeset_with(
                        TYPE_CONTROL,
                        if is_selected {
                            WEIGHT_MEDIUM
                        } else {
                            WEIGHT_NORMAL
                        },
                        FOREGROUND,
                        if step.text.trim().is_empty() {
                            step.kind.default_text()
                        } else {
                            step.text.as_str()
                        },
                    )
                    .wrap(),
                )
        };

        let top_line = row()
            .w_full()
            .gap(SPACE_1_5)
            .items_center()
            .child(
                el().key(format!("ol-kind-{step_id}"))
                    .size(22.0, 22.0)
                    .center()
                    .radius(RADIUS_XS)
                    .fill(rgb(if picking_kind { ACCENT } else { BACKGROUND }))
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help(format!("Type: {} (click to change)", step.kind.label()))
                    .on_press(move |s: &mut FlowchartEditor| {
                        s.outline_toggle_kind_picker(&sid_kind);
                    })
                    .child(svg_icon(shape_icon_svg(step.kind), 14.0, FOREGROUND)),
            )
            .child(el().w(22.0).center().child(typeset(
                TYPE_NUMERIC,
                if step.number.is_empty() {
                    "-"
                } else {
                    step.number.as_str()
                },
            )))
            .child(activity_el)
            .child(
                el().key(format!("ol-add-{step_id}"))
                    .size(20.0, 20.0)
                    .center()
                    .radius(RADIUS_XS)
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help("Add next step")
                    .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                        s.outline_add_next_step(&sid_add, tx);
                    })
                    .child(svg_icon(ICON_PLUS, 11.0, MUTED_FOREGROUND)),
            )
            .child(
                el().key(format!("ol-del-{step_id}"))
                    .size(20.0, 20.0)
                    .center()
                    .radius(RADIUS_XS)
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help("Delete step")
                    .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                        s.outline_delete_step(&sid_del, tx);
                    })
                    .child(svg_icon(ICON_TRASH, 11.0, DESTRUCTIVE)),
            );

        let mut meta_line = row().w_full().gap(SPACE_1).items_center().child(
            el().key(format!("ol-lane-{step_id}"))
                .px(6.0)
                .py(1.0)
                .radius(RADIUS_XS)
                .fill(rgb(if picking_lane { ACCENT } else { BACKGROUND }))
                .border(1.0, rgb(BORDER_SUBTLE))
                .hover(rgb(HOVER))
                .cursor(Cursor::Pointer)
                .help("Click to move to another swimlane")
                .on_press(move |s: &mut FlowchartEditor| s.outline_toggle_lane_picker(&sid_lane))
                .child(typeset(TYPE_CAPTION, lane_name)),
        );

        if step.kind.allows_document() {
            if editing_doc {
                meta_line = meta_line.child(
                    el().grow(1.0)
                        .min_w(60.0)
                        .px(SPACE_1)
                        .py(1.0)
                        .radius(RADIUS_XS)
                        .fill(rgb(CARD))
                        .border(1.0, rgb(RING))
                        .child(
                            text_input(&self.outline_input, TYPE_CAPTION.to_rune())
                                .key("outline-inline-input")
                                .label("Outline document label")
                                .single_line()
                                .w_full()
                                .color(rgb(FOREGROUND))
                                .on_edit(|s: &mut FlowchartEditor| &mut s.outline_input)
                                .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| {
                                    let val = s.outline_input.text.clone();
                                    s.commit_outline_text_edit(val, tx);
                                }),
                        ),
                );
            } else {
                let doc_label = step
                    .document
                    .as_deref()
                    .map_or("+ Doc".to_owned(), |d| format!("Doc: {d}"));
                meta_line = meta_line.child(
                    el().key(format!("ol-doc-{step_id}"))
                        .px(6.0)
                        .py(1.0)
                        .radius(RADIUS_XS)
                        .fill(rgb(BACKGROUND))
                        .hover(rgb(HOVER))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                            s.outline_begin_edit_document(&sid_doc, tx);
                        })
                        .child(typeset(TYPE_CAPTION, doc_label).truncate()),
                );
            }
        }

        let mut card = col()
            .key(format!("outline-row-{step_id}"))
            .w_full()
            .px(SPACE_2)
            .py(SPACE_1_5)
            .gap(SPACE_1)
            .radius(RADIUS_SM)
            .fill(rgb(if is_selected { ACCENT } else { CARD }))
            .border(
                1.0,
                rgb(if is_swap_target {
                    RING
                } else if is_selected {
                    ACCENT_BORDER
                } else {
                    BORDER
                }),
            )
            .child(top_line)
            .child(meta_line);

        if picking_kind {
            let mut picker = row().w_full().gap(SPACE_1).pt(2.0);
            for k in StepKind::STENCIL {
                let sid = step_id.clone();
                let active = step.kind.is_same_shape(k);
                picker = picker.child(
                    el().key(format!("ol-pick-k-{step_id}-{k:?}"))
                        .px(6.0)
                        .py(2.0)
                        .radius(RADIUS_XS)
                        .fill(rgb(if active { ACCENT } else { BACKGROUND }))
                        .hover(rgb(HOVER))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                            s.outline_set_step_kind(&sid, k, tx);
                        })
                        .child(typeset_with(
                            TYPE_CAPTION,
                            WEIGHT_MEDIUM,
                            if active {
                                ACCENT_FOREGROUND
                            } else {
                                FOREGROUND
                            },
                            k.label(),
                        )),
                );
            }
            card = card.child(picker);
        }

        if picking_lane {
            let mut picker = row().w_full().gap(SPACE_1).pt(2.0);
            for lane in &flow.lanes {
                let sid = step_id.clone();
                let lid = lane.id.clone();
                let active = step.lane == lane.id;
                picker = picker.child(
                    el().key(format!("ol-pick-l-{step_id}-{}", lane.id))
                        .px(6.0)
                        .py(2.0)
                        .radius(RADIUS_XS)
                        .fill(rgb(if active { ACCENT } else { BACKGROUND }))
                        .hover(rgb(HOVER))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                            s.outline_set_step_lane(&sid, &lid, tx);
                        })
                        .child(typeset_with(
                            TYPE_CAPTION,
                            WEIGHT_MEDIUM,
                            if active {
                                ACCENT_FOREGROUND
                            } else {
                                FOREGROUND
                            },
                            lane.name.as_str(),
                        )),
                );
            }
            card = card.child(picker);
        }

        if !item.next.is_empty() {
            let mut next_row = row().w_full().gap(SPACE_1).items_center();
            next_row = next_row.child(typeset(TYPE_CAPTION, "->"));
            for edge in &item.next {
                next_row = next_row.child(render_outline_next_chip(flow, &step_id, edge));
            }
            card = card.child(next_row);
        }

        card
    }
}

fn render_outline_next_chip(flow: &Flow, step_id: &str, edge: &OutlineNext) -> El {
    let target_title = flow
        .steps
        .iter()
        .find(|s| s.id == edge.to_step_id)
        .map_or(edge.to_step_id.as_str(), |s| s.text.as_str());
    let chip_text = match &edge.label {
        Some(lbl) if !lbl.trim().is_empty() => format!("{lbl}: {target_title}"),
        _ => target_title.to_owned(),
    };
    let tid = edge.to_step_id.clone();
    el().key(format!("ol-next-{step_id}-{}", edge.line_id))
        .px(5.0)
        .py(1.0)
        .radius(RADIUS_XS)
        .fill(rgb(BACKGROUND))
        .hover(rgb(HOVER))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut FlowchartEditor| s.outline_select_step(&tid))
        .child(typeset(TYPE_CAPTION, chip_text).truncate())
}

fn render_audit_summary(audit: &FlowAudit) -> El {
    if audit.is_clean() {
        return row()
            .key("outline-audit-clean")
            .w_full()
            .px(SPACE_2)
            .py(5.0)
            .items_center()
            .justify_between()
            .radius(RADIUS_SM)
            .fill(rgb(SUCCESS_BG))
            .child(typeset_with(
                TYPE_CAPTION,
                WEIGHT_SEMIBOLD,
                SUCCESS,
                "ISO 5807: OK",
            ))
            .child(typeset_with(
                TYPE_CAPTION,
                WEIGHT_NORMAL,
                SUCCESS,
                "All checks passed",
            ));
    }

    let errors = audit.error_count();
    let warnings = audit.warning_count();
    let summary = match (errors, warnings) {
        (e, 0) => format!("ISO 5807: {e} error{}", if e == 1 { "" } else { "s" }),
        (0, w) => format!("ISO 5807: {w} warning{}", if w == 1 { "" } else { "s" }),
        (e, w) => format!("ISO 5807: {e} err · {w} warn"),
    };
    let (hdr_fg, hdr_bg) = if errors > 0 {
        (DESTRUCTIVE, DESTRUCTIVE_BG)
    } else {
        (WARNING, WARNING_BG)
    };

    let mut box_el = col()
        .key("outline-audit-panel")
        .w_full()
        .padding(SPACE_1_5)
        .gap(SPACE_1)
        .radius(RADIUS_SM)
        .fill(rgb(hdr_bg))
        .child(typeset_with(TYPE_CAPTION, WEIGHT_SEMIBOLD, hdr_fg, summary));

    for (idx, diag) in audit.diagnostics.iter().take(6).enumerate() {
        box_el = box_el.child(render_audit_item(idx, diag));
    }
    if audit.diagnostics.len() > 6 {
        let extra = audit.diagnostics.len() - 6;
        box_el = box_el.child(typeset_with(
            TYPE_CAPTION,
            WEIGHT_NORMAL,
            MUTED_FOREGROUND,
            format!("+{extra} more issue{}", if extra == 1 { "" } else { "s" }),
        ));
    }
    box_el
}

fn render_audit_item(idx: usize, diag: &FlowDiagnostic) -> El {
    let fg = match diag.severity {
        AuditSeverity::Error => DESTRUCTIVE,
        AuditSeverity::Warning => WARNING,
    };
    let step_id = diag.step_id.clone();
    let line_id = diag.line_id.clone();
    let clickable = step_id.is_some() || line_id.is_some();

    let mut item = el()
        .key(format!("ol-audit-{idx}"))
        .w_full()
        .px(SPACE_1_5)
        .py(3.0)
        .radius(RADIUS_XS)
        .fill(rgb(CARD))
        .child(typeset_with(TYPE_CAPTION, WEIGHT_NORMAL, fg, diag.message.as_str()).wrap());
    if clickable {
        item = item.hover(rgb(HOVER)).cursor(Cursor::Pointer).on_press(
            move |s: &mut FlowchartEditor| {
                s.outline_select_diagnostic(step_id.as_deref(), line_id.as_deref());
            },
        );
    }
    item
}
