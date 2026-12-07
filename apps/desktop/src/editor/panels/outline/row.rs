//! Compact stacked step card header (`#`, `Type`, `+`, delete) and `Activity` / `Role` fields
//! for the right outline sidebar.

use flow_core::{Flow, OutlineRow, Step, StepKind};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    div, px, rgb,
};
use gpui_component::Sizable as _;
use gpui_component::input::{Input, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::OUTLINE_UI_SLOT;
use super::fields::{render_documents_field, render_next_field};
use crate::editor::FlowchartEditor;
use crate::editor::icons::{ICON_CHEVRON_DOWN, ICON_PLUS, ICON_TRASH, shape_icon_svg, svg_icon};
use crate::editor::state::OutlineInteraction;
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    DISABLED_FOREGROUND, FOREGROUND, HOVER, MUTED_FOREGROUND, RADIUS_SM, RADIUS_XS, SIDEBAR,
    SPACE_0_5, SPACE_1, SPACE_1_5, SPACE_2, TYPE_CAPTION, TYPE_CONTROL, TYPE_NUMERIC,
    TYPE_RIBBON_ITEM, font_features_tabular,
};

const FIELD_LABEL_W: f32 = 66.0;

const ALL_TYPES: [StepKind; 5] = [
    StepKind::Start,
    StepKind::Process,
    StepKind::Decision,
    StepKind::Subprocess,
    StepKind::End,
];

pub(super) fn kind_one_word(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Start => "Start",
        StepKind::Process => "Process",
        StepKind::Decision => "Decision",
        StepKind::Subprocess => "Subprocess",
        StepKind::End => "End",
    }
}

fn format_role_label(flow: &Flow, step: &Step) -> String {
    if let Some((start_idx, end_idx)) = step.spanned_lane_range(&flow.lanes)
        && end_idx > start_idx
    {
        let start_name = flow.lanes.get(start_idx).map_or("", |l| l.name.as_str());
        let end_name = flow.lanes.get(end_idx).map_or("", |l| l.name.as_str());
        return format!("{start_name} -> {end_name}");
    }
    flow.lanes
        .iter()
        .find(|l| l.id == step.lane)
        .map_or_else(|| "Unassigned".to_owned(), |l| l.name.clone())
}

fn field_row(label: &'static str, value: impl IntoElement) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_start()
        .gap(px(SPACE_1_5))
        .child(
            div()
                .w(px(FIELD_LABEL_W))
                .flex_shrink_0()
                .pt(px(2.0))
                .text_size(px(TYPE_CAPTION.size))
                .line_height(px(TYPE_CAPTION.line_height))
                .text_color(rgb(MUTED_FOREGROUND))
                .child(label),
        )
        .child(div().flex_1().min_w(px(0.0)).child(value))
}

pub(super) fn wrap_outline_input(
    id: String,
    width: Option<f32>,
    input: impl IntoElement,
    cx: &mut Context<FlowchartEditor>,
) -> AnyElement {
    let base = div().id(ElementId::Name(SharedString::from(id)));
    let sized = match width {
        Some(w) => base.w(px(w)),
        None => base.w_full(),
    };
    sized
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                this.cancel_outline_interaction(window, cx);
                cx.stop_propagation();
            }
        }))
        .child(input)
        .into_any_element()
}

impl FlowchartEditor {
    pub(super) fn render_outline_row(
        &self,
        row: &OutlineRow,
        interaction: &OutlineInteraction,
        disconnected: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let flow = self.flow();
        let step = flow.steps.iter().find(|s| s.id == row.step_id)?.clone();
        let step_id = step.id.clone();
        let is_selected = self.selection.contains(&step_id)
            || self.selected_document().as_deref() == Some(step_id.as_str());
        let input_entity = self.slots.get(&OUTLINE_UI_SLOT).map(|ui| ui.input.clone());

        let header = render_row_header(&step, interaction, input_entity.as_ref(), cx);
        let activity = render_activity_field(&step, interaction, input_entity.as_ref(), cx);
        let role = render_role_field(flow, &step, interaction, cx);
        let next = render_next_field(flow, row, interaction, input_entity.as_ref(), cx);

        let sid_select = step_id.clone();
        let mut card = v_flex()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-row-{step_id}"
            ))))
            .w_full()
            .p(px(SPACE_2))
            .gap(px(SPACE_1))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(rgb(if is_selected {
                ACCENT_BORDER
            } else {
                BORDER_SUBTLE
            }))
            .bg(rgb(if is_selected {
                ACCENT
            } else if disconnected {
                BACKGROUND
            } else {
                CARD
            }))
            .hover(move |s| s.border_color(rgb(if is_selected { ACCENT_BORDER } else { BORDER })))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.outline_select_step(&sid_select, false, window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(header)
            .child(field_row("Activity", activity))
            .child(field_row("Role", role))
            .child(field_row("Next", next));

        if step.kind.allows_document() {
            let docs = render_documents_field(&step, interaction, input_entity.as_ref(), cx);
            card = card.child(field_row("Documents", docs));
        }

        Some(card.into_any_element())
    }
}

fn render_row_header(
    step: &Step,
    interaction: &OutlineInteraction,
    input_entity: Option<&gpui::Entity<InputState>>,
    cx: &mut Context<FlowchartEditor>,
) -> AnyElement {
    let step_id = step.id.clone();
    let editing_num = matches!(
        interaction,
        OutlineInteraction::EditingNumber { step_id: id } if id == &step_id
    );
    let picking_type = matches!(
        interaction,
        OutlineInteraction::PickingType { step_id: id } if id == &step_id
    );

    let num_el: AnyElement = if editing_num && let Some(input) = input_entity {
        wrap_outline_input(
            format!("outline-num-in-{step_id}"),
            Some(46.0),
            Input::new(input).small(),
            cx,
        )
    } else if step.kind.allows_document() {
        let num_text = if step.number.trim().is_empty() {
            "#".to_owned()
        } else {
            format!("#{}", step.number.trim())
        };
        let has_num = !step.number.trim().is_empty();
        let sid = step_id.clone();
        let init_val = step.number.clone();
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-num-{step_id}"
            ))))
            .h(px(20.0))
            .min_w(px(28.0))
            .px(px(5.0))
            .rounded(px(RADIUS_XS))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .bg(rgb(BACKGROUND))
            .hover(|s| s.bg(rgb(HOVER)))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(TYPE_NUMERIC.size))
            .font_weight(FontWeight::SEMIBOLD)
            .font_features(font_features_tabular())
            .text_color(rgb(if has_num {
                FOREGROUND
            } else {
                DISABLED_FOREGROUND
            }))
            .tooltip(|window, cx| Tooltip::new("Edit step number (#)").build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.begin_outline_text_edit(
                    OutlineInteraction::EditingNumber {
                        step_id: sid.clone(),
                    },
                    init_val.clone(),
                    window,
                    cx,
                );
            }))
            .child(num_text)
            .into_any_element()
    } else {
        div()
            .h(px(20.0))
            .min_w(px(24.0))
            .px(px(4.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(TYPE_CAPTION.size))
            .text_color(rgb(DISABLED_FOREGROUND))
            .child("-")
            .into_any_element()
    };

    let sid_type = step_id.clone();
    let type_btn = h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "outline-type-{step_id}"
        ))))
        .h(px(20.0))
        .px(px(5.0))
        .gap(px(SPACE_1))
        .rounded(px(RADIUS_XS))
        .border_1()
        .border_color(rgb(if picking_type {
            ACCENT_BORDER
        } else {
            BORDER_SUBTLE
        }))
        .bg(rgb(if picking_type { ACCENT } else { BACKGROUND }))
        .hover(move |s| s.bg(rgb(if picking_type { ACCENT } else { HOVER })))
        .cursor_pointer()
        .items_center()
        .tooltip(|window, cx| Tooltip::new("Change Type").build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_outline_picker(
                OutlineInteraction::PickingType {
                    step_id: sid_type.clone(),
                },
                cx,
            );
        }))
        .child(svg_icon(
            shape_icon_svg(step.kind),
            12.0,
            if picking_type {
                ACCENT_FOREGROUND
            } else {
                MUTED_FOREGROUND
            },
        ))
        .child(
            div()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .text_color(rgb(if picking_type {
                    ACCENT_FOREGROUND
                } else {
                    FOREGROUND
                }))
                .child(kind_one_word(step.kind)),
        )
        .child(svg_icon(ICON_CHEVRON_DOWN, 10.0, MUTED_FOREGROUND));

    let sid_add = step_id.clone();
    let sid_del = step_id.clone();
    let top_bar = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(SPACE_1))
        .child(
            h_flex()
                .items_center()
                .gap(px(SPACE_1))
                .child(num_el)
                .child(type_btn),
        )
        .child(
            h_flex()
                .items_center()
                .gap(px(SPACE_0_5))
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "outline-add-next-{step_id}"
                        ))))
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded(px(RADIUS_XS))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .tooltip(|window, cx| {
                            Tooltip::new("Insert connected next step").build(window, cx)
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.outline_insert_next_step(&sid_add, window, cx);
                        }))
                        .child(svg_icon(ICON_PLUS, 12.0, MUTED_FOREGROUND)),
                )
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "outline-del-{step_id}"
                        ))))
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded(px(RADIUS_XS))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .tooltip(|window, cx| Tooltip::new("Delete step").build(window, cx))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.outline_delete_step(&sid_del, window, cx);
                        }))
                        .child(svg_icon(ICON_TRASH, 11.5, MUTED_FOREGROUND)),
                ),
        );

    if !picking_type {
        return top_bar.into_any_element();
    }

    let type_picker = h_flex()
        .w_full()
        .flex_wrap()
        .gap(px(SPACE_1))
        .pt(px(SPACE_0_5))
        .children(ALL_TYPES.into_iter().map(|kind| {
            let active = step.kind == kind;
            let sid = step_id.clone();
            h_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "outline-pick-type-{step_id}-{kind:?}"
                ))))
                .h(px(22.0))
                .px(px(6.0))
                .gap(px(SPACE_1))
                .rounded(px(RADIUS_XS))
                .border_1()
                .border_color(rgb(if active { ACCENT_BORDER } else { BORDER }))
                .bg(rgb(if active { ACCENT } else { CARD }))
                .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                .cursor_pointer()
                .items_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.outline_set_kind(&sid, kind, window, cx);
                }))
                .child(svg_icon(
                    shape_icon_svg(kind),
                    11.0,
                    if active {
                        ACCENT_FOREGROUND
                    } else {
                        MUTED_FOREGROUND
                    },
                ))
                .child(
                    div()
                        .text_size(px(TYPE_RIBBON_ITEM.size))
                        .text_color(rgb(if active {
                            ACCENT_FOREGROUND
                        } else {
                            FOREGROUND
                        }))
                        .child(kind_one_word(kind)),
                )
        }));

    v_flex()
        .w_full()
        .gap(px(SPACE_1))
        .child(top_bar)
        .child(type_picker)
        .into_any_element()
}

fn render_activity_field(
    step: &Step,
    interaction: &OutlineInteraction,
    input_entity: Option<&gpui::Entity<InputState>>,
    cx: &mut Context<FlowchartEditor>,
) -> AnyElement {
    let step_id = step.id.clone();
    let editing = matches!(
        interaction,
        OutlineInteraction::EditingActivity { step_id: id } if id == &step_id
    );
    if editing && let Some(input) = input_entity {
        return wrap_outline_input(
            format!("outline-act-in-{step_id}"),
            None,
            Input::new(input).small(),
            cx,
        );
    }
    let sid = step_id.clone();
    let initial = step.text.clone();
    let display = if step.text.trim().is_empty() {
        kind_one_word(step.kind).to_owned()
    } else {
        step.text.replace('\n', " ")
    };
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "outline-act-{step_id}"
        ))))
        .w_full()
        .px(px(4.0))
        .py(px(1.5))
        .rounded(px(RADIUS_XS))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)))
        .text_size(px(TYPE_CONTROL.size))
        .line_height(px(TYPE_CONTROL.line_height))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(FOREGROUND))
        .tooltip(|window, cx| Tooltip::new("Click to edit Activity").build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| {
            this.begin_outline_text_edit(
                OutlineInteraction::EditingActivity {
                    step_id: sid.clone(),
                },
                initial.clone(),
                window,
                cx,
            );
        }))
        .child(display)
        .into_any_element()
}

fn render_role_field(
    flow: &Flow,
    step: &Step,
    interaction: &OutlineInteraction,
    cx: &mut Context<FlowchartEditor>,
) -> AnyElement {
    let step_id = step.id.clone();
    let picking = matches!(
        interaction,
        OutlineInteraction::PickingRole { step_id: id } if id == &step_id
    );
    let role_label = format_role_label(flow, step);
    let role_tip = format!("Role: {role_label} (click to change)");
    let sid = step_id.clone();
    let trigger = h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "outline-role-{step_id}"
        ))))
        .px(px(5.0))
        .py(px(1.5))
        .gap(px(SPACE_1))
        .rounded(px(RADIUS_XS))
        .border_1()
        .border_color(rgb(if picking {
            ACCENT_BORDER
        } else {
            BORDER_SUBTLE
        }))
        .bg(rgb(if picking { ACCENT } else { SIDEBAR }))
        .hover(move |s| s.bg(rgb(if picking { ACCENT } else { HOVER })))
        .cursor_pointer()
        .items_center()
        .tooltip(move |window, cx| Tooltip::new(role_tip.clone()).build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_outline_picker(
                OutlineInteraction::PickingRole {
                    step_id: sid.clone(),
                },
                cx,
            );
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .text_color(rgb(if picking {
                    ACCENT_FOREGROUND
                } else {
                    FOREGROUND
                }))
                .child(role_label),
        )
        .child(svg_icon(ICON_CHEVRON_DOWN, 10.0, MUTED_FOREGROUND));

    if !picking {
        return trigger.into_any_element();
    }

    let lane_picker = h_flex()
        .w_full()
        .flex_wrap()
        .gap(px(SPACE_1))
        .pt(px(SPACE_0_5))
        .children(flow.lanes.iter().map(|lane| {
            let active = step.lane == lane.id && step.end_lane.is_none();
            let sid_l = step_id.clone();
            let lid = lane.id.clone();
            let lname = lane.name.clone();
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "outline-pick-role-{step_id}-{}",
                    lane.id
                ))))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(RADIUS_XS))
                .border_1()
                .border_color(rgb(if active { ACCENT_BORDER } else { BORDER }))
                .bg(rgb(if active { ACCENT } else { CARD }))
                .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                .cursor_pointer()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .text_color(rgb(if active {
                    ACCENT_FOREGROUND
                } else {
                    FOREGROUND
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.outline_set_role(&sid_l, &lid, window, cx);
                }))
                .child(lname)
        }));

    v_flex()
        .w_full()
        .gap(px(SPACE_1))
        .child(trigger)
        .child(lane_picker)
        .into_any_element()
}
