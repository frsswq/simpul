//! Contextual formatting controls for the selected shape, connector, or multi-selection.

use flow_core::{
    Side, StepKind, expand_step_row_span, has_manual_routing, ordered_flow_rows,
    reset_line_routing, set_label, shows_number, toggle_step_number, update_step_kind,
    update_steps_kind,
};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb, svg,
};
use gpui_component::input::Input;
use gpui_component::tooltip::Tooltip;
use gpui_component::{Sizable as _, h_flex};

use super::{RIBBON_CTRL_H, ribbon_chip_btn};
use crate::editor::FlowchartEditor;
use crate::editor::icons::{
    ICON_CHEVRON_DOWN, ICON_DOCUMENT, ICON_ROTATE_CCW, shape_icon_svg, svg_icon,
};
use crate::editor::state::ToolbarMenu;
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, CARD, FOREGROUND, HOVER, ICON_SM,
    MUTED_FOREGROUND, RADIUS_SM, RADIUS_XS, SPACE_0_5, SPACE_1, SPACE_1_5, SPACE_2,
    TYPE_RIBBON_ITEM, font_features_tabular, toolbar_divider,
};

impl FlowchartEditor {
    pub(super) fn render_step_ribbon_controls(
        &self,
        step: &flow_core::Step,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let step_id = step.id.clone();
        let current_kind = step.kind;
        let mut row = h_flex().items_center().gap(px(SPACE_1)).child(
            h_flex()
                .gap(px(SPACE_0_5))
                .items_center()
                .children(StepKind::STENCIL.into_iter().map(|kind| {
                    let sid = step_id.clone();
                    let active = current_kind.is_same_shape(kind);
                    let tooltip = kind.label();
                    let fg = if active {
                        ACCENT_FOREGROUND
                    } else {
                        FOREGROUND
                    };
                    div()
                        .id(SharedString::from(format!("rb-kind-{kind:?}")))
                        .w(px(RIBBON_CTRL_H))
                        .h(px(RIBBON_CTRL_H))
                        .rounded(px(RADIUS_XS))
                        .border_1()
                        .border_color(rgb(if active { ACCENT_BORDER } else { BORDER }))
                        .bg(rgb(if active { ACCENT } else { CARD }))
                        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .tooltip(move |window, cx| {
                            Tooltip::new(format!("Change Shape: {tooltip}")).build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if !current_kind.is_same_shape(kind) {
                                this.apply_edit_and_sync(
                                    |f| update_step_kind(f, &sid, kind),
                                    window,
                                    cx,
                                );
                            }
                        }))
                        .child(
                            svg()
                                .data(shape_icon_svg(kind).as_bytes())
                                .size(px(16.0))
                                .text_color(rgb(fg)),
                        )
                })),
        );

        if step.kind.allows_document() {
            let has_number = shows_number(step);
            let toggle_sid = step_id.clone();
            row = row.child(toolbar_divider()).child(
                div()
                    .id("rb-toggle-num")
                    .h(px(RIBBON_CTRL_H))
                    .px(px(SPACE_1_5))
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(rgb(if has_number { ACCENT_BORDER } else { BORDER }))
                    .bg(rgb(if has_number { ACCENT } else { CARD }))
                    .hover(move |s| s.bg(rgb(if has_number { ACCENT } else { HOVER })))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(|window, cx| Tooltip::new("Toggle Shape Number").build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_edit_and_sync(
                            |f| toggle_step_number(f, &toggle_sid),
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .text_size(px(TYPE_RIBBON_ITEM.size))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if has_number {
                                ACCENT_FOREGROUND
                            } else {
                                MUTED_FOREGROUND
                            }))
                            .child("#"),
                    ),
            );
            if has_number {
                row = row.child(
                    div()
                        .id("rb-step-number-box")
                        .w(px(44.0))
                        .h(px(RIBBON_CTRL_H))
                        .px(px(SPACE_1))
                        .rounded(px(RADIUS_SM))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .bg(rgb(CARD))
                        .flex()
                        .items_center()
                        .font_features(font_features_tabular())
                        .tooltip(|window, cx| Tooltip::new("Shape Number").build(window, cx))
                        .child(
                            Input::new(&self.step_number_input)
                                .appearance(false)
                                .xsmall(),
                        ),
                );
            }

            let doc_open = self.toolbar_menu() == ToolbarMenu::DocumentCallout;
            let has_doc = step.document.is_some();
            let doc_label: SharedString = step
                .document
                .as_deref()
                .map_or_else(|| "Document".into(), |d| SharedString::from(d.to_owned()));
            row = row.child(
                h_flex()
                    .id("rb-doc-trigger")
                    .h(px(RIBBON_CTRL_H))
                    .max_w(px(150.0))
                    .px(px(SPACE_2))
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(rgb(if doc_open || has_doc {
                        ACCENT_BORDER
                    } else {
                        BORDER
                    }))
                    .bg(rgb(if doc_open || has_doc { ACCENT } else { CARD }))
                    .hover(move |s| s.bg(rgb(if doc_open || has_doc { ACCENT } else { HOVER })))
                    .cursor_pointer()
                    .items_center()
                    .gap(px(SPACE_1))
                    .tooltip(|window, cx| {
                        Tooltip::new("Edit Document Callout & Single/Multiple Style")
                            .build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        let opening = this.toolbar_menu() != ToolbarMenu::DocumentCallout;
                        if opening {
                            this.update_chrome(|chrome| {
                                chrome.toolbar_menu = ToolbarMenu::DocumentCallout;
                            });
                            this.step_doc_input.update(cx, |state, cx| {
                                state.focus(window, cx);
                            });
                            cx.notify();
                        } else {
                            this.close_ribbon_menu(window, cx);
                        }
                    }))
                    .child(svg_icon(
                        ICON_DOCUMENT,
                        ICON_SM,
                        if doc_open || has_doc {
                            ACCENT_FOREGROUND
                        } else {
                            MUTED_FOREGROUND
                        },
                    ))
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(TYPE_RIBBON_ITEM.size))
                            .text_color(rgb(if doc_open || has_doc {
                                ACCENT_FOREGROUND
                            } else {
                                FOREGROUND
                            }))
                            .child(doc_label),
                    )
                    .child(svg_icon(
                        ICON_CHEVRON_DOWN,
                        11.0,
                        if doc_open || has_doc {
                            ACCENT_FOREGROUND
                        } else {
                            MUTED_FOREGROUND
                        },
                    )),
            );

            let flow = self.flow();
            let rows = ordered_flow_rows(flow);
            if rows.len() >= 2
                && let Some(start_pos) = rows
                    .iter()
                    .position(|(l, t)| l == &step.lane && *t == step.track)
                && let Some(end_pos) = rows.iter().position(|(l, t)| {
                    l == step.effective_end_lane() && *t == step.effective_end_track()
                })
            {
                let span_count = end_pos.saturating_sub(start_pos) + 1;
                let can_shrink = span_count > 1;
                let can_expand = end_pos + 1 < rows.len();
                let sid_minus = step_id.clone();
                let sid_plus = step_id;
                row = row.child(toolbar_divider()).child(
                    h_flex()
                        .items_center()
                        .gap(px(SPACE_0_5))
                        .child(
                            div()
                                .id("rb-span-minus")
                                .h(px(RIBBON_CTRL_H))
                                .px(px(SPACE_1_5))
                                .rounded(px(RADIUS_SM))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .bg(rgb(CARD))
                                .when(can_shrink, |s| s.cursor_pointer().hover(|h| h.bg(rgb(HOVER))))
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(|window, cx| {
                                    Tooltip::new("Shrink Vertical Row Span").build(window, cx)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if can_shrink {
                                        this.apply_edit_and_sync(
                                            |f| expand_step_row_span(f, &sid_minus, -1),
                                            window,
                                            cx,
                                        );
                                    }
                                }))
                                .child(
                                    div()
                                        .text_size(px(TYPE_RIBBON_ITEM.size))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(if can_shrink {
                                            FOREGROUND
                                        } else {
                                            MUTED_FOREGROUND
                                        }))
                                        .child("-"),
                                ),
                        )
                        .child(
                            div()
                                .h(px(RIBBON_CTRL_H))
                                .px(px(SPACE_1_5))
                                .flex()
                                .items_center()
                                .text_size(px(TYPE_RIBBON_ITEM.size))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(if span_count > 1 {
                                    ACCENT_FOREGROUND
                                } else {
                                    MUTED_FOREGROUND
                                }))
                                .child(if span_count == 1 {
                                    "1 row".to_owned()
                                } else {
                                    format!("{span_count} rows")
                                }),
                        )
                        .child(
                            div()
                                .id("rb-span-plus")
                                .h(px(RIBBON_CTRL_H))
                                .px(px(SPACE_1_5))
                                .rounded(px(RADIUS_SM))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .bg(rgb(CARD))
                                .when(can_expand, |s| s.cursor_pointer().hover(|h| h.bg(rgb(HOVER))))
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(|window, cx| {
                                    Tooltip::new("Extend Down 1 Grid Row").build(window, cx)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if can_expand {
                                        let before = this.flow().clone();
                                        this.apply_edit_and_sync(
                                            |f| expand_step_row_span(f, &sid_plus, 1),
                                            window,
                                            cx,
                                        );
                                        if this.flow() == &before {
                                            this.set_status(
                                                "Cannot extend span: another shape occupies the next lane in this column.",
                                                false,
                                                cx,
                                            );
                                        }
                                    }
                                }))
                                .child(
                                    div()
                                        .text_size(px(TYPE_RIBBON_ITEM.size))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(if can_expand {
                                            FOREGROUND
                                        } else {
                                            MUTED_FOREGROUND
                                        }))
                                        .child("+"),
                                ),
                        ),
                );
            }
        }
        row.into_any_element()
    }

    pub(super) fn render_line_ribbon_controls(
        &self,
        line: &flow_core::Line,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let line_id = line.id.clone();
        let cur_label = line.label.as_deref().unwrap_or("");
        let lid_yes = line_id.clone();
        let lid_no = line_id.clone();
        let lid_clr = line_id.clone();
        let ports_open = self.toolbar_menu() == ToolbarMenu::ConnectorPorts;
        let ports_summary = format!(
            "Ports: {} -> {}",
            side_short(line.from.side),
            side_short(line.to.side)
        );
        let mut row = h_flex()
            .items_center()
            .gap(px(SPACE_1))
            .child(ribbon_chip_btn(
                "rb-line-yes",
                "Yes",
                cur_label.eq_ignore_ascii_case("yes"),
                cx.listener(move |this, _, window, cx| {
                    this.apply_edit_and_sync(
                        |f| set_label(f, &lid_yes, Some("Yes".to_owned())),
                        window,
                        cx,
                    );
                }),
            ))
            .child(ribbon_chip_btn(
                "rb-line-no",
                "No",
                cur_label.eq_ignore_ascii_case("no"),
                cx.listener(move |this, _, window, cx| {
                    this.apply_edit_and_sync(
                        |f| set_label(f, &lid_no, Some("No".to_owned())),
                        window,
                        cx,
                    );
                }),
            ))
            .child(ribbon_chip_btn(
                "rb-line-none",
                "None",
                cur_label.is_empty(),
                cx.listener(move |this, _, window, cx| {
                    this.apply_edit_and_sync(|f| set_label(f, &lid_clr, None), window, cx);
                }),
            ))
            .child(toolbar_divider())
            .child(
                h_flex()
                    .id("rb-ports-trigger")
                    .h(px(RIBBON_CTRL_H))
                    .px(px(SPACE_2))
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(rgb(if ports_open { ACCENT_BORDER } else { BORDER }))
                    .bg(rgb(if ports_open { ACCENT } else { CARD }))
                    .hover(move |s| s.bg(rgb(if ports_open { ACCENT } else { HOVER })))
                    .cursor_pointer()
                    .items_center()
                    .gap(px(SPACE_1))
                    .tooltip(|window, cx| {
                        Tooltip::new("Connector Start & End Port Sides").build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.update_chrome(|chrome| {
                            chrome.toolbar_menu.toggle(ToolbarMenu::ConnectorPorts);
                        });
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(TYPE_RIBBON_ITEM.size))
                            .text_color(rgb(if ports_open {
                                ACCENT_FOREGROUND
                            } else {
                                FOREGROUND
                            }))
                            .child(ports_summary),
                    )
                    .child(svg_icon(ICON_CHEVRON_DOWN, 11.0, MUTED_FOREGROUND)),
            );
        if has_manual_routing(line) {
            let lid_rst = line_id;
            row = row.child(
                div()
                    .id("rb-line-reset-routing")
                    .w(px(RIBBON_CTRL_H))
                    .h(px(RIBBON_CTRL_H))
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(CARD))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(|window, cx| {
                        Tooltip::new("Reset Connector Routing & Sides").build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_edit_and_sync(|f| reset_line_routing(f, &lid_rst), window, cx);
                    }))
                    .child(svg_icon(ICON_ROTATE_CCW, ICON_SM, FOREGROUND)),
            );
        }
        row.into_any_element()
    }

    pub(super) fn render_multi_ribbon_controls(
        &self,
        multi_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_steps = self.selected_step_ids();
        let mut row = h_flex().items_center().gap(px(SPACE_1_5)).child(
            div()
                .h(px(RIBBON_CTRL_H))
                .px(px(SPACE_2))
                .rounded(px(RADIUS_SM))
                .bg(rgb(ACCENT))
                .border_1()
                .border_color(rgb(ACCENT_BORDER))
                .flex()
                .items_center()
                .font_features(font_features_tabular())
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(ACCENT_FOREGROUND))
                .child(format!("{multi_count} selected")),
        );
        if !selected_steps.is_empty() {
            row = row.child(h_flex().gap(px(SPACE_0_5)).items_center().children(
                StepKind::STENCIL.into_iter().map(|kind| {
                    let sids = selected_steps.clone();
                    let tooltip = kind.label();
                    div()
                        .id(SharedString::from(format!("rb-multi-kind-{kind:?}")))
                        .w(px(RIBBON_CTRL_H))
                        .h(px(RIBBON_CTRL_H))
                        .rounded(px(RADIUS_XS))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .bg(rgb(CARD))
                        .hover(|s| s.bg(rgb(HOVER)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .tooltip(move |window, cx| {
                            Tooltip::new(format!("Change Selected Shapes to {tooltip}"))
                                .build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_edit_and_sync(
                                |f| update_steps_kind(f, &sids, kind),
                                window,
                                cx,
                            );
                        }))
                        .child(
                            svg()
                                .data(shape_icon_svg(kind).as_bytes())
                                .size(px(16.0))
                                .text_color(rgb(FOREGROUND)),
                        )
                }),
            ));
        }
        row.into_any_element()
    }
}

fn side_short(side: Option<Side>) -> &'static str {
    match side {
        None => "Auto",
        Some(Side::Top) => "T",
        Some(Side::Right) => "R",
        Some(Side::Bottom) => "B",
        Some(Side::Left) => "L",
    }
}
