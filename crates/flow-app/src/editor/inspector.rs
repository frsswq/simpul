//! Collapsible Visio-style right `Properties` task pane (selected step/line, document, swimlanes).

use std::collections::HashSet;

use flow_core::{
    StepKind, add_lane, move_lane, remove_items, remove_lane, unpin, update_step_kind,
};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, Textarea};
use gpui_component::{Disableable as _, Sizable as _, h_flex, v_flex};

use super::state::PaneVisibility;
use super::{DeleteSelected, FlowchartEditor};

const VISIO_BLUE: u32 = 0x2B579A;
const PANE_BG: u32 = 0xFAFAFA;
const CARD_BG: u32 = 0xFFFFFF;
const BORDER_SUBTLE: u32 = 0xE1DFDD;
const BORDER_STRONG: u32 = 0xD2D0CE;
const TEXT_PRIMARY: u32 = 0x201F1E;
const TEXT_MUTED: u32 = 0x605E5C;
const HOVER_BG: u32 = 0xEDEBE9;
const ACTIVE_BG: u32 = 0xDEECF9;

impl FlowchartEditor {
    /// Render the collapsible Visio-style right `Properties` task pane.
    pub(super) fn render_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.properties_pane.is_expanded() {
            return div().into_any_element();
        }

        let flow = self.flow();
        let selected_step = self
            .single_selected_step_id()
            .and_then(|id| flow.steps.iter().find(|s| s.id == id).cloned());
        let selected_line = self
            .single_selected_line_id()
            .and_then(|id| flow.lines.iter().find(|l| l.id == id).cloned());
        let multi_count = self.selection.len();
        let lane_count = flow.lanes.len();

        let mut body = v_flex()
            .id("inspector-scroll")
            .flex_1()
            .p(px(12.0))
            .gap(px(14.0))
            .overflow_y_scroll();

        if let Some(step) = selected_step {
            let step_id = step.id.clone();
            let current_kind = step.kind;
            let is_pinned = step.pinned;
            let header = if step.number.is_empty() {
                format!("Shape ({})", step.kind.label())
            } else {
                format!("Step {}", step.number)
            };

            let mut step_section =
                v_flex()
                    .gap(px(8.0))
                    .pb(px(12.0))
                    .border_b_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(section_heading(&header))
                    .child(field_label("Text"))
                    .child(Textarea::new(&self.step_text_input).small())
                    .child(field_label("Shape kind"))
                    .child(h_flex().flex_wrap().gap(px(4.0)).children(
                        StepKind::ALL.into_iter().map(|kind| {
                            let sid = step_id.clone();
                            let active = kind == current_kind;
                            div()
                                .id(SharedString::from(format!("kind-{kind:?}")))
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(if active {
                                    rgb(VISIO_BLUE)
                                } else {
                                    rgb(BORDER_STRONG)
                                })
                                .bg(if active { rgb(ACTIVE_BG) } else { rgb(CARD_BG) })
                                .hover(move |s| {
                                    s.bg(rgb(if active { ACTIVE_BG } else { HOVER_BG }))
                                })
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .text_color(rgb(if active { VISIO_BLUE } else { TEXT_PRIMARY }))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| update_step_kind(f, &sid, kind),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(kind.label())
                        }),
                    ))
                    .child(field_label("Step number"))
                    .child(Input::new(&self.step_number_input).small())
                    .child(field_label("Document callout"))
                    .child(Input::new(&self.step_doc_input).small());

            if is_pinned {
                let sid = step_id.clone();
                step_section = step_section.child(
                    Button::new("btn-unpin-step")
                        .outline()
                        .small()
                        .label("Unpin position")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_edit_and_sync(|f| unpin(f, &sid), window, cx);
                        })),
                );
            }

            let del_id = step_id;
            step_section = step_section.child(
                Button::new("btn-del-step")
                    .outline()
                    .small()
                    .label("Delete step")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let ids = HashSet::from([del_id.clone()]);
                        this.selection.clear();
                        this.apply_edit_and_sync(|f| remove_items(f, &ids), window, cx);
                    })),
            );
            body = body.child(step_section);
        } else if let Some(line) = selected_line {
            let line_id = line.id.clone();
            let mut line_section = v_flex()
                .gap(px(8.0))
                .pb(px(12.0))
                .border_b_1()
                .border_color(rgb(BORDER_SUBTLE))
                .child(section_heading("Connector"))
                .child(field_label("Label"))
                .child(Input::new(&self.line_label_input).small());

            if line.pinned {
                let lid = line_id.clone();
                line_section = line_section.child(
                    Button::new("btn-unpin-line")
                        .outline()
                        .small()
                        .label("Reset route")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_edit_and_sync(|f| unpin(f, &lid), window, cx);
                        })),
                );
            }

            line_section = line_section.child(
                Button::new("btn-del-line")
                    .outline()
                    .small()
                    .label("Delete connector")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let ids = HashSet::from([line_id.clone()]);
                        this.selection.clear();
                        this.apply_edit_and_sync(|f| remove_items(f, &ids), window, cx);
                    })),
            );
            body = body.child(line_section);
        } else if multi_count > 1 {
            body = body.child(
                v_flex()
                    .gap(px(8.0))
                    .pb(px(12.0))
                    .border_b_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(section_heading(&format!("{multi_count} items selected")))
                    .child(
                        Button::new("btn-del-multi")
                            .outline()
                            .small()
                            .label("Delete selected")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.action_delete(&DeleteSelected, window, cx);
                            })),
                    ),
            );
        }

        body = body.child(
            v_flex()
                .gap(px(8.0))
                .pb(px(12.0))
                .border_b_1()
                .border_color(rgb(BORDER_SUBTLE))
                .child(section_heading("Document"))
                .child(field_label("Title"))
                .child(Input::new(&self.title_input).small())
                .child(field_label("Code"))
                .child(Input::new(&self.code_input).small())
                .child(field_label("Version"))
                .child(Input::new(&self.version_input).small()),
        );

        let mut lanes_section = v_flex().gap(px(6.0)).child(section_heading("Swimlanes"));
        for (index, (lane_id, input_state, _)) in self.lane_inputs.iter().enumerate() {
            let lid = lane_id.clone();
            lanes_section = lanes_section.child(
                h_flex()
                    .w_full()
                    .gap(px(3.0))
                    .items_center()
                    .child(div().flex_1().child(Input::new(input_state).small()))
                    .child(
                        Button::new(SharedString::from(format!("lane-up-{index}")))
                            .ghost()
                            .xsmall()
                            .label("Up")
                            .disabled(index == 0)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| move_lane(f, index, -1), window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("lane-dn-{index}")))
                            .ghost()
                            .xsmall()
                            .label("Dn")
                            .disabled(index + 1 >= lane_count)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| move_lane(f, index, 1), window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("lane-rm-{index}")))
                            .ghost()
                            .xsmall()
                            .label("×")
                            .disabled(lane_count <= 1)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| remove_lane(f, &lid), window, cx);
                            })),
                    ),
            );
        }

        lanes_section = lanes_section.child(
            Button::new("btn-add-lane")
                .outline()
                .small()
                .label("+ Add swimlane")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_edit_and_sync(|f| add_lane(f, "New lane"), window, cx);
                })),
        );

        v_flex()
            .id("inspector-panel")
            .w(px(272.0))
            .h_full()
            .bg(rgb(PANE_BG))
            .border_l_1()
            .border_color(rgb(BORDER_STRONG))
            .child(
                h_flex()
                    .w_full()
                    .h(px(36.0))
                    .px(px(12.0))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(VISIO_BLUE))
                            .child("Properties"),
                    )
                    .child(
                        div()
                            .id("props-close-btn")
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(3.0))
                            .hover(|s| s.bg(rgb(HOVER_BG)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(rgb(TEXT_MUTED))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.properties_pane = PaneVisibility::Collapsed;
                                cx.notify();
                            }))
                            .child("×"),
                    ),
            )
            .child(body.child(lanes_section))
            .into_any_element()
    }
}

fn section_heading(title: &str) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(TEXT_PRIMARY))
        .child(title.to_owned())
}

fn field_label(label: &str) -> impl IntoElement {
    div()
        .text_size(px(11.0))
        .text_color(rgb(TEXT_MUTED))
        .child(label.to_owned())
}
