//! Collapsible Visio-style right `Properties` task pane (selected step/line, document, swimlanes).

use std::collections::HashSet;

use flow_core::{
    StepKind, add_lane, move_lane, remove_items, remove_lane, unpin, update_step_kind,
};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, Textarea};
use gpui_component::{Disableable as _, Sizable as _, h_flex, v_flex};

use super::state::PaneVisibility;
use super::{DeleteSelected, FlowchartEditor};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, BORDER_SUBTLE, CARD, CTRL_SM, FOREGROUND,
    HOVER, MUTED_FOREGROUND, PANE_HEADER_HEIGHT, PROPERTIES_PANE_WIDTH, RADIUS_XS, SIDEBAR,
    SIDEBAR_BORDER, SPACE_1, SPACE_1_5, SPACE_2, SPACE_3, SPACE_3_5, TYPE_PANE_TITLE,
    TYPE_RIBBON_ITEM, field_label, section_heading, typeset,
};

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
            .p(px(SPACE_3))
            .gap(px(SPACE_3_5))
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

            let mut step_section = v_flex()
                .gap(px(SPACE_2))
                .pb(px(SPACE_3))
                .border_b_1()
                .border_color(rgb(BORDER_SUBTLE))
                .child(section_heading(&header))
                .child(field_label("Text"))
                .child(Textarea::new(&self.step_text_input).small())
                .child(field_label("Shape kind"))
                .child(h_flex().flex_wrap().gap(px(SPACE_1)).children(
                    StepKind::ALL.into_iter().map(|kind| {
                        let sid = step_id.clone();
                        let active = kind == current_kind;
                        div()
                            .id(SharedString::from(format!("kind-{kind:?}")))
                            .px(px(SPACE_2))
                            .py(px(3.0))
                            .rounded(px(RADIUS_XS))
                            .border_1()
                            .border_color(rgb(if active { ACCENT_BORDER } else { BORDER }))
                            .bg(rgb(if active { ACCENT } else { CARD }))
                            .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                            .cursor_pointer()
                            .text_size(px(TYPE_RIBBON_ITEM.size))
                            .line_height(px(TYPE_RIBBON_ITEM.line_height))
                            .text_color(rgb(if active {
                                ACCENT_FOREGROUND
                            } else {
                                FOREGROUND
                            }))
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
                .gap(px(SPACE_2))
                .pb(px(SPACE_3))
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
                    .gap(px(SPACE_2))
                    .pb(px(SPACE_3))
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
                .gap(px(SPACE_2))
                .pb(px(SPACE_3))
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

        let mut lanes_section = v_flex()
            .gap(px(SPACE_1_5))
            .child(section_heading("Swimlanes"));
        for (index, (lane_id, input_state, _)) in self.lane_inputs.iter().enumerate() {
            let lid = lane_id.clone();
            lanes_section = lanes_section.child(
                h_flex()
                    .w_full()
                    .gap(px(SPACE_1))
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
                    .child(
                        div()
                            .id("props-close-btn")
                            .w(px(CTRL_SM))
                            .h(px(CTRL_SM))
                            .rounded(px(RADIUS_XS))
                            .hover(|s| s.bg(rgb(HOVER)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(rgb(MUTED_FOREGROUND))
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
