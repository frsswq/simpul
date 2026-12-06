//! Collapsible Visio-style right `Properties` task pane: per-selection Font & Size formatting
//! (single-select, multi-select, connectors, and swimlanes) plus shape/connector properties.

mod typography;

use std::collections::HashSet;

use flow_core::{
    DocumentStyle, Side, StepKind, has_manual_routing, remove_items, remove_lane,
    reset_line_routing, reset_line_via, set_document_style, set_label, set_line_sides,
    shows_number, toggle_step_number, update_step_kind, update_steps_kind,
};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb, svg,
};
use gpui_component::input::{Input, Textarea};
use gpui_component::tooltip::Tooltip;
use gpui_component::{Sizable as _, h_flex, v_flex};

use self::typography::TextFormatTarget;
use super::icons::{ICON_CLOSE, ICON_ROTATE_CCW, ICON_TRASH, shape_icon_svg, svg_icon};
use super::state::PaneVisibility;
use super::{DeleteSelected, FlowchartEditor, SelectAll};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, BORDER_SUBTLE, CARD, CTRL_MD, CTRL_SM,
    DISABLED_FOREGROUND, FOREGROUND, HOVER, ICON_MD, ICON_SM, ICON_STENCIL, MUTED_FOREGROUND,
    PANE_HEADER_HEIGHT, PROPERTIES_PANE_WIDTH, RADIUS_XS, SIDEBAR, SIDEBAR_BORDER, SPACE_1,
    SPACE_2, SPACE_3, SPACE_3_5, TYPE_PANE_TITLE, field_label, section_heading, typeset,
};

impl FlowchartEditor {
    /// Render the collapsible Visio-style right `Properties` task pane.
    pub(super) fn render_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.properties_pane().is_expanded() {
            return div().into_any_element();
        }

        let flow = self.flow();
        let selected_step = self
            .single_selected_step_id()
            .and_then(|id| flow.steps.iter().find(|s| s.id == id).cloned());
        let selected_line = self
            .single_selected_line_id()
            .and_then(|id| flow.lines.iter().find(|l| l.id == id).cloned());
        let selected_lane = self
            .selected_lane
            .as_deref()
            .and_then(|id| flow.lanes.iter().find(|l| l.id == id).cloned());
        let multi_count = self.selection.len();
        let lane_count = flow.lanes.len();

        let mut body = v_flex()
            .id("inspector-scroll")
            .flex_1()
            .p(px(SPACE_3))
            .gap(px(SPACE_3_5))
            .overflow_y_scroll();

        if let Some(step) = selected_step {
            let step_id = step.id.clone();
            let current_kind = step.kind;
            let header = if step.number.is_empty() {
                step.kind.label().to_owned()
            } else {
                format!("{} (#{})", step.kind.label(), step.number)
            };
            let slot_caption = format!("Col {} · Row {}", step.col + 1, step.track + 1);

            let del_id = step_id.clone();
            let header_actions = h_flex()
                .gap(px(SPACE_1))
                .items_center()
                .child(icon_action_btn(
                    "btn-del-step",
                    ICON_TRASH,
                    "Delete Shape",
                    true,
                    cx.listener(move |this, _, window, cx| {
                        let ids = HashSet::from([del_id.clone()]);
                        this.selection.clear();
                        this.apply_edit_and_sync(|f| remove_items(f, &ids), window, cx);
                    }),
                ));

            let mut step_section = v_flex()
                .gap(px(SPACE_2))
                .pb(px(SPACE_3))
                .border_b_1()
                .border_color(rgb(BORDER_SUBTLE))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(section_heading(&header))
                        .child(header_actions),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(MUTED_FOREGROUND))
                        .child(slot_caption),
                )
                .child(field_label("Change Shape"))
                .child(h_flex().w_full().gap(px(SPACE_1)).children(
                    StepKind::STENCIL.into_iter().map(|kind| {
                        let sid = step_id.clone();
                        let active = current_kind.is_same_shape(kind);
                        let tooltip = kind.label();
                        let icon_color = if active {
                            ACCENT_FOREGROUND
                        } else {
                            FOREGROUND
                        };
                        div()
                            .id(SharedString::from(format!("kind-{kind:?}")))
                            .flex_1()
                            .h(px(CTRL_MD))
                            .rounded(px(RADIUS_XS))
                            .border_1()
                            .border_color(rgb(if active { ACCENT_BORDER } else { BORDER }))
                            .bg(rgb(if active { ACCENT } else { CARD }))
                            .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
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
                                    .size(px(ICON_STENCIL))
                                    .text_color(rgb(icon_color)),
                            )
                    }),
                ))
                .child(field_label("Shape Text"))
                .child(Textarea::new(&self.step_text_input).small());

            if step.kind.allows_document() {
                let has_number = shows_number(&step);
                let toggle_sid = step_id.clone();
                step_section = step_section.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(field_label("Shape Number"))
                        .child(
                            div()
                                .id("btn-toggle-step-number")
                                .h(px(20.0))
                                .px(px(SPACE_2))
                                .rounded(px(RADIUS_XS))
                                .border_1()
                                .border_color(rgb(if has_number { ACCENT_BORDER } else { BORDER }))
                                .bg(rgb(if has_number { ACCENT } else { CARD }))
                                .hover(move |s| s.bg(rgb(if has_number { ACCENT } else { HOVER })))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| toggle_step_number(f, &toggle_sid),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(if has_number {
                                            ACCENT_FOREGROUND
                                        } else {
                                            MUTED_FOREGROUND
                                        }))
                                        .child(if has_number { "On" } else { "Off" }),
                                ),
                        ),
                );
                if has_number {
                    step_section = step_section.child(Input::new(&self.step_number_input).small());
                }
                step_section = step_section
                    .child(field_label("Document Callout"))
                    .child(Input::new(&self.step_doc_input).small());
                if step.document.is_some() {
                    let cur_style = step.document_style;
                    let sid_single = step_id.clone();
                    let sid_multi = step_id.clone();
                    step_section = step_section.child(
                        h_flex()
                            .w_full()
                            .gap(px(SPACE_1))
                            .child(chip_btn(
                                "doc-style-single",
                                "Single",
                                cur_style == DocumentStyle::Single,
                                cx.listener(move |this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| {
                                            set_document_style(
                                                f,
                                                &sid_single,
                                                DocumentStyle::Single,
                                            )
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(chip_btn(
                                "doc-style-multi",
                                "Multiple",
                                cur_style == DocumentStyle::Multiple,
                                cx.listener(move |this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| {
                                            set_document_style(
                                                f,
                                                &sid_multi,
                                                DocumentStyle::Multiple,
                                            )
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    );
                }
            }

            let font_section =
                self.render_font_controls(TextFormatTarget::Items(HashSet::from([step_id])), cx);
            body = body.child(step_section).child(font_section);
        } else if let Some(line) = selected_line {
            let line_id = line.id.clone();
            let from_side = line.from.side;
            let to_side = line.to.side;
            let cur_label = line.label.as_deref().unwrap_or("");
            let mut header_actions = h_flex().gap(px(SPACE_1)).items_center();
            if has_manual_routing(&line) {
                let lid = line_id.clone();
                header_actions = header_actions.child(icon_action_btn(
                    "btn-reset-line-routing",
                    ICON_ROTATE_CCW,
                    "Reset Connector Routing & Sides",
                    true,
                    cx.listener(move |this, _, window, cx| {
                        this.apply_edit_and_sync(|f| reset_line_routing(f, &lid), window, cx);
                    }),
                ));
            }
            let del_lid = line_id.clone();
            header_actions = header_actions.child(icon_action_btn(
                "btn-del-line",
                ICON_TRASH,
                "Delete Connector",
                true,
                cx.listener(move |this, _, window, cx| {
                    let ids = HashSet::from([del_lid.clone()]);
                    this.selection.clear();
                    this.apply_edit_and_sync(|f| remove_items(f, &ids), window, cx);
                }),
            ));

            let lid_yes = line_id.clone();
            let lid_no = line_id.clone();
            let lid_clr = line_id.clone();
            let side_choices: [(Option<Side>, &'static str); 5] = [
                (None, "Auto"),
                (Some(Side::Top), "T"),
                (Some(Side::Right), "R"),
                (Some(Side::Bottom), "B"),
                (Some(Side::Left), "L"),
            ];

            let mut line_section =
                v_flex()
                    .gap(px(SPACE_2))
                    .pb(px(SPACE_3))
                    .border_b_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(section_heading("Connector"))
                            .child(header_actions),
                    )
                    .child(field_label("Connector Text"))
                    .child(Input::new(&self.line_label_input).small())
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(SPACE_1))
                            .child(chip_btn(
                                "line-lbl-yes",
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
                            .child(chip_btn(
                                "line-lbl-no",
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
                            .child(chip_btn(
                                "line-lbl-clear",
                                "None",
                                cur_label.is_empty(),
                                cx.listener(move |this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| set_label(f, &lid_clr, None),
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    )
                    .child(field_label("Start Side"))
                    .child(h_flex().w_full().gap(px(SPACE_1)).children(
                        side_choices.into_iter().map(|(choice, text)| {
                            let lid = line_id.clone();
                            chip_btn(
                                SharedString::from(format!("from-side-{text}")),
                                text,
                                from_side == choice,
                                cx.listener(move |this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| set_line_sides(f, &lid, choice, to_side),
                                        window,
                                        cx,
                                    );
                                }),
                            )
                        }),
                    ))
                    .child(field_label("End Side"))
                    .child(h_flex().w_full().gap(px(SPACE_1)).children(
                        side_choices.into_iter().map(|(choice, text)| {
                            let lid = line_id.clone();
                            chip_btn(
                                SharedString::from(format!("to-side-{text}")),
                                text,
                                to_side == choice,
                                cx.listener(move |this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| set_line_sides(f, &lid, from_side, choice),
                                        window,
                                        cx,
                                    );
                                }),
                            )
                        }),
                    ));
            if !line.via.is_empty() {
                let lid_via = line_id.clone();
                line_section = line_section.child(chip_btn(
                    "btn-reset-line-via",
                    "Reset Routing",
                    false,
                    cx.listener(move |this, _, window, cx| {
                        this.apply_edit_and_sync(|f| reset_line_via(f, &lid_via), window, cx);
                    }),
                ));
            }

            let font_section =
                self.render_font_controls(TextFormatTarget::Items(HashSet::from([line_id])), cx);
            body = body.child(line_section).child(font_section);
        } else if multi_count > 1 {
            let selected_ids = self.selection.clone();
            let selected_steps = self.selected_step_ids();
            let mut multi_section = v_flex()
                .gap(px(SPACE_2))
                .pb(px(SPACE_3))
                .border_b_1()
                .border_color(rgb(BORDER_SUBTLE))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(section_heading(&format!("{multi_count} Selected")))
                        .child(icon_action_btn(
                            "btn-del-multi",
                            ICON_TRASH,
                            "Delete Selected",
                            true,
                            cx.listener(|this, _, window, cx| {
                                this.action_delete(&DeleteSelected, window, cx);
                            }),
                        )),
                );
            if !selected_steps.is_empty() {
                let step_ids_for_kind = selected_steps;
                multi_section = multi_section
                    .child(field_label("Change Selected Shapes"))
                    .child(h_flex().w_full().gap(px(SPACE_1)).children(
                        StepKind::STENCIL.into_iter().map(|kind| {
                            let sids = step_ids_for_kind.clone();
                            let tooltip = kind.label();
                            div()
                                .id(SharedString::from(format!("multi-kind-{kind:?}")))
                                .flex_1()
                                .h(px(CTRL_MD))
                                .rounded(px(RADIUS_XS))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .bg(rgb(CARD))
                                .hover(|s| s.bg(rgb(HOVER)))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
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
                                        .size(px(ICON_STENCIL))
                                        .text_color(rgb(FOREGROUND)),
                                )
                        }),
                    ));
            }
            let font_section = self.render_font_controls(TextFormatTarget::Items(selected_ids), cx);
            body = body.child(multi_section).child(font_section);
        } else if let Some(lane) = selected_lane {
            let lane_id = lane.id.clone();
            let del_lid = lane_id.clone();
            let lane_section = v_flex()
                .gap(px(SPACE_2))
                .pb(px(SPACE_3))
                .border_b_1()
                .border_color(rgb(BORDER_SUBTLE))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(section_heading("Swimlane"))
                        .child(icon_action_btn(
                            "btn-del-selected-lane",
                            ICON_TRASH,
                            "Delete Swimlane",
                            lane_count > 1,
                            cx.listener(move |this, _, window, cx| {
                                this.selected_lane = None;
                                this.apply_edit_and_sync(|f| remove_lane(f, &del_lid), window, cx);
                            }),
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(FOREGROUND))
                        .child(lane.name),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(rgb(MUTED_FOREGROUND))
                        .child("Double-click header to rename, or drag to reorder."),
                );
            let font_section = self.render_font_controls(TextFormatTarget::Lane(lane_id), cx);
            body = body.child(lane_section).child(font_section);
        } else {
            body = body.child(
                v_flex()
                    .gap(px(SPACE_2))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child("Select one or more shapes, connectors, or a swimlane to change font, size, and properties."),
                    )
                    .child(chip_btn(
                        "btn-props-select-all",
                        "Select All (Ctrl+A)",
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_select_all(&SelectAll, window, cx);
                        }),
                    )),
            );
        }

        v_flex()
            .id("inspector-panel")
            .w(px(PROPERTIES_PANE_WIDTH))
            .h_full()
            .bg(rgb(SIDEBAR))
            .border_l_1()
            .border_color(rgb(SIDEBAR_BORDER))
            .child(
                h_flex()
                    .w_full()
                    .h(px(PANE_HEADER_HEIGHT))
                    .px(px(SPACE_3))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(typeset(TYPE_PANE_TITLE, "Properties"))
                    .child(icon_action_btn(
                        "props-close-btn",
                        ICON_CLOSE,
                        "Close",
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.update_chrome(|chrome| {
                                chrome.properties_pane = PaneVisibility::Collapsed;
                            });
                            cx.notify();
                        }),
                    )),
            )
            .child(body)
            .into_any_element()
    }
}

pub(super) fn chip_btn(
    id: impl Into<ElementId>,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .h(px(22.0))
        .rounded(px(RADIUS_XS))
        .border_1()
        .border_color(rgb(if active { ACCENT_BORDER } else { BORDER }))
        .bg(rgb(if active { ACCENT } else { CARD }))
        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .on_click(on_click)
        .child(
            div()
                .text_size(px(10.5))
                .text_color(rgb(if active {
                    ACCENT_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                }))
                .child(label),
        )
}

pub(super) fn icon_action_btn(
    id: impl Into<ElementId>,
    icon_data: &'static str,
    tooltip: &'static str,
    enabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let fg = if enabled {
        MUTED_FOREGROUND
    } else {
        DISABLED_FOREGROUND
    };
    let size = if icon_data == ICON_CLOSE {
        ICON_SM
    } else {
        ICON_MD
    };
    let base = div()
        .id(id)
        .w(px(CTRL_SM))
        .h(px(CTRL_SM))
        .rounded(px(RADIUS_XS))
        .flex()
        .items_center()
        .justify_center()
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .child(svg_icon(icon_data, size, fg));

    if enabled {
        base.cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(on_click)
    } else {
        base
    }
}
