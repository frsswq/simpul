//! Contextual formatting controls for the selected shape, connector, or multi-selection.

use flow_core::{
    StepKind, has_manual_routing, reset_line_routing, set_label, shows_number, toggle_step_number,
    update_step_kind, update_step_number, update_steps_kind,
};
use rune::{Cursor, El, Tx, el, row, text_input};

use super::{RIBBON_CTRL_H, ribbon_chip_btn};
use crate::editor::FlowchartEditor;
use crate::editor::icons::{ICON_CHEVRON_DOWN, ICON_ROTATE_CCW, shape_icon_svg, svg_icon};
use crate::editor::state::ToolbarMenu;
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, CARD, FOREGROUND, HOVER, ICON_SM,
    MUTED_FOREGROUND, RADIUS_SM, RADIUS_XS, SPACE_0_5, SPACE_1, SPACE_1_5, TYPE_NUMERIC,
    TYPE_RIBBON_ITEM, WEIGHT_MEDIUM, rgb, toolbar_divider, typeset_with,
};

impl FlowchartEditor {
    pub(super) fn commit_step_number_input(&mut self, tx: &mut Tx) {
        if let Some(step_id) = self.single_selected_step_id() {
            let val = self.step_number_input.text.trim().to_owned();
            self.apply_coalesced_edit(
                format!("step:number:{step_id}"),
                |flow| update_step_number(flow, &step_id, val.clone()),
                Some(tx),
            );
            self.sync_inspector_inputs();
        }
        tx.blur();
    }

    pub(super) fn render_step_ribbon_controls(&self, step: &flow_core::Step) -> El {
        let step_id = step.id.clone();
        let current_kind = step.kind;
        let mut kind_strip = row().gap(SPACE_0_5).items_center();
        for kind in StepKind::STENCIL {
            let sid = step_id.clone();
            let active = current_kind.is_same_shape(kind);
            let fg = if active {
                ACCENT_FOREGROUND
            } else {
                FOREGROUND
            };
            let btn = el()
                .key(format!("rb-kind-{kind:?}"))
                .size(RIBBON_CTRL_H, RIBBON_CTRL_H)
                .center()
                .radius(RADIUS_XS)
                .fill(rgb(if active { ACCENT } else { CARD }))
                .border(1.0, rgb(if active { ACCENT_BORDER } else { BORDER }))
                .hover(rgb(if active { ACCENT } else { HOVER }))
                .cursor(Cursor::Pointer)
                .help(format!("Change Shape: {}", kind.label()))
                .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                    if !current_kind.is_same_shape(kind) {
                        s.apply_edit_and_sync(|f| update_step_kind(f, &sid, kind), Some(tx));
                    }
                })
                .child(svg_icon(shape_icon_svg(kind), 16.0, fg));
            kind_strip = kind_strip.child(btn);
        }

        let mut group = row().items_center().gap(SPACE_1).child(kind_strip);
        if step.kind.allows_document() {
            let has_number = shows_number(step);
            let toggle_sid = step_id;
            let num_toggle = el()
                .key("rb-toggle-num")
                .h(RIBBON_CTRL_H)
                .px(SPACE_1_5)
                .center()
                .radius(RADIUS_SM)
                .fill(rgb(if has_number { ACCENT } else { CARD }))
                .border(1.0, rgb(if has_number { ACCENT_BORDER } else { BORDER }))
                .hover(rgb(if has_number { ACCENT } else { HOVER }))
                .cursor(Cursor::Pointer)
                .help("Toggle Shape Number")
                .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                    s.apply_edit_and_sync(|f| toggle_step_number(f, &toggle_sid), Some(tx));
                })
                .child(typeset_with(
                    TYPE_RIBBON_ITEM,
                    WEIGHT_MEDIUM,
                    if has_number {
                        ACCENT_FOREGROUND
                    } else {
                        MUTED_FOREGROUND
                    },
                    "#",
                ));
            group = group.child(toolbar_divider()).child(num_toggle);

            if has_number {
                let num_input = text_input(&self.step_number_input, TYPE_NUMERIC.to_rune())
                    .key("rb-step-number-input")
                    .label("Step number")
                    .single_line()
                    .grow(1.0)
                    .min_w(0.0)
                    .color(rgb(FOREGROUND))
                    .on_edit(|s: &mut FlowchartEditor| &mut s.step_number_input)
                    .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| {
                        s.commit_step_number_input(tx);
                    });
                group = group.child(
                    row()
                        .key("rb-step-number-box")
                        .w(44.0)
                        .h(RIBBON_CTRL_H)
                        .px(SPACE_1)
                        .items_center()
                        .radius(RADIUS_SM)
                        .fill(rgb(CARD))
                        .border(1.0, rgb(BORDER))
                        .help("Shape Number")
                        .child(num_input),
                );
            }
        }
        group
    }

    #[allow(clippy::unused_self)]
    pub(super) fn render_multi_step_ribbon_controls(&self) -> El {
        let mut strip = row().gap(SPACE_0_5).items_center();
        for kind in StepKind::STENCIL {
            let btn = el()
                .key(format!("rb-multi-kind-{kind:?}"))
                .size(RIBBON_CTRL_H, RIBBON_CTRL_H)
                .center()
                .radius(RADIUS_XS)
                .fill(rgb(CARD))
                .border(1.0, rgb(BORDER))
                .hover(rgb(HOVER))
                .cursor(Cursor::Pointer)
                .help(format!("Change Selected Shapes to {}", kind.label()))
                .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                    let ids = s.selection.clone();
                    s.apply_edit_and_sync(|f| update_steps_kind(f, &ids, kind), Some(tx));
                })
                .child(svg_icon(shape_icon_svg(kind), 16.0, FOREGROUND));
            strip = strip.child(btn);
        }
        strip
    }

    pub(super) fn render_line_ribbon_controls(&self, line: &flow_core::Line) -> El {
        let line_id = line.id.clone();
        let cur_label = line.label.as_deref().unwrap_or("");
        let lid_yes = line_id.clone();
        let lid_no = line_id.clone();
        let lid_none = line_id.clone();
        let lid_custom = line_id.clone();
        let ports_open = self.toolbar_menu() == ToolbarMenu::ConnectorPorts;
        let manual = has_manual_routing(line);
        let lid_reset = line_id;

        let ports_btn = row()
            .key("rb-line-ports")
            .h(RIBBON_CTRL_H)
            .px(SPACE_1_5)
            .gap(SPACE_1)
            .items_center()
            .radius(RADIUS_SM)
            .fill(rgb(if ports_open { ACCENT } else { CARD }))
            .border(1.0, rgb(if ports_open { ACCENT_BORDER } else { BORDER }))
            .hover(rgb(if ports_open { ACCENT } else { HOVER }))
            .cursor(Cursor::Pointer)
            .help("Connector Start & End Port Sides")
            .on_press(|s: &mut FlowchartEditor| {
                s.update_chrome(|c| c.toolbar_menu.toggle(ToolbarMenu::ConnectorPorts));
            })
            .child(typeset_with(
                TYPE_RIBBON_ITEM,
                WEIGHT_MEDIUM,
                if ports_open {
                    ACCENT_FOREGROUND
                } else {
                    FOREGROUND
                },
                "Ports",
            ))
            .child(svg_icon(ICON_CHEVRON_DOWN, 10.0, MUTED_FOREGROUND));

        let mut controls = row()
            .items_center()
            .gap(SPACE_1)
            .child(ribbon_chip_btn(
                "rb-lbl-yes",
                "Yes",
                cur_label.eq_ignore_ascii_case("yes"),
                "Label connector Yes",
                move |s, tx| {
                    s.apply_edit_and_sync(
                        |f| set_label(f, &lid_yes, Some("Yes".to_owned())),
                        Some(tx),
                    );
                },
            ))
            .child(ribbon_chip_btn(
                "rb-lbl-no",
                "No",
                cur_label.eq_ignore_ascii_case("no"),
                "Label connector No",
                move |s, tx| {
                    s.apply_edit_and_sync(
                        |f| set_label(f, &lid_no, Some("No".to_owned())),
                        Some(tx),
                    );
                },
            ))
            .child(ribbon_chip_btn(
                "rb-lbl-none",
                "None",
                cur_label.is_empty(),
                "Clear connector label",
                move |s, tx| {
                    s.apply_edit_and_sync(|f| set_label(f, &lid_none, None), Some(tx));
                },
            ))
            .child(ribbon_chip_btn(
                "rb-lbl-custom",
                "Custom...",
                !cur_label.is_empty()
                    && !cur_label.eq_ignore_ascii_case("yes")
                    && !cur_label.eq_ignore_ascii_case("no"),
                "Edit custom connector label (F2)",
                move |s, tx| s.begin_inline_line_edit(&lid_custom, tx),
            ))
            .child(toolbar_divider())
            .child(ports_btn);

        if manual {
            controls = controls.child(
                row()
                    .key("rb-reset-route")
                    .h(RIBBON_CTRL_H)
                    .px(SPACE_1_5)
                    .gap(SPACE_1)
                    .items_center()
                    .radius(RADIUS_SM)
                    .fill(rgb(CARD))
                    .border(1.0, rgb(BORDER))
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help("Reset connector ports and bends to automatic routing")
                    .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                        s.apply_edit_and_sync(|f| reset_line_routing(f, &lid_reset), Some(tx));
                    })
                    .child(svg_icon(ICON_ROTATE_CCW, ICON_SM, FOREGROUND))
                    .child(typeset_with(
                        TYPE_RIBBON_ITEM,
                        WEIGHT_MEDIUM,
                        FOREGROUND,
                        "Reset",
                    )),
            );
        }

        controls
    }
}
