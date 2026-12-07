//! Compact 2-line hairline list rows (`#`, `Activity`, `Type`, `+`, delete on Line 1;
//! `Role`, `Next`, `Documents` chips on Line 2) for the right outline sidebar.

use flow_core::{Flow, OutlineRow, Step, StepKind};
use gpui::{
    AnyElement, Context, CursorStyle, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};
use gpui_component::Sizable as _;
use gpui_component::input::{Input, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::OUTLINE_UI_SLOT;
use super::fields::{
    render_documents_chip, render_documents_inline_editor, render_next_chips,
    render_next_inline_panels,
};
use crate::editor::FlowchartEditor;
use crate::editor::icons::{ICON_CHEVRON_DOWN, ICON_PLUS, ICON_TRASH, shape_icon_svg, svg_icon};
use crate::editor::state::{EditorMode, OutlineInteraction};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    DISABLED_FOREGROUND, FOREGROUND, HOVER, LANE_SELECTED, MUTED_FOREGROUND, RADIUS_XS, SIDEBAR,
    SPACE_0_5, SPACE_1, SPACE_2, TYPE_CAPTION, TYPE_CONTROL, TYPE_NUMERIC, TYPE_RIBBON_ITEM,
    font_features_tabular,
};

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

        let picking_type = matches!(
            interaction,
            OutlineInteraction::PickingType { step_id: id } if id == &step_id
        );
        let picking_role = matches!(
            interaction,
            OutlineInteraction::PickingRole { step_id: id } if id == &step_id
        );

        let (dragging_source, is_swap_target) = match &self.mode {
            EditorMode::DraggingOutlineRow {
                step_id: drag_id,
                target_step,
                moved: true,
                ..
            } => (
                drag_id == &step_id,
                target_step.as_deref() == Some(step_id.as_str()),
            ),
            _ => (false, false),
        };

        let line1 = render_primary_line(
            &step,
            interaction,
            is_swap_target,
            input_entity.as_ref(),
            cx,
        );

        let mut line2 = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap(px(SPACE_1))
            .child(render_role_chip(flow, &step, picking_role, cx));
        for chip in render_next_chips(flow, row, interaction, cx) {
            line2 = line2.child(chip);
        }
        if step.kind.allows_document() {
            line2 = line2.child(render_documents_chip(&step, cx));
        }

        // Calm neutral row surfaces (no blue fill on sidebar rows).
        let base_bg = if is_swap_target {
            HOVER
        } else if dragging_source {
            SIDEBAR
        } else if is_selected || disconnected {
            BACKGROUND
        } else {
            CARD
        };
        let left_bar = if is_swap_target || is_selected {
            LANE_SELECTED
        } else {
            base_bg
        };
        let border_col = if is_swap_target {
            LANE_SELECTED
        } else {
            BORDER_SUBTLE
        };
        let sid_select = step_id.clone();

        let mut item = v_flex()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-row-{step_id}"
            ))))
            .w_full()
            .px(px(SPACE_2))
            .py(px(5.0))
            .gap(px(3.0))
            .bg(rgb(base_bg))
            .border_b_1()
            .border_color(rgb(border_col))
            .cursor(CursorStyle::OpenHand)
            .relative()
            .hover(move |s| {
                s.bg(rgb(if is_swap_target {
                    HOVER
                } else if is_selected {
                    BACKGROUND
                } else {
                    SIDEBAR
                }))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.outline_select_step(&sid_select, false, window, cx);
                    if !this.outline_is_editing_text() {
                        this.mode = EditorMode::DraggingOutlineRow {
                            step_id: sid_select.clone(),
                            start_screen_y: f64::from(event.position.y),
                            target_step: None,
                            moved: false,
                        };
                    }
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .left(px(0.0))
                    .w(px(2.0))
                    .bg(rgb(left_bar)),
            )
            .child(line1)
            .child(line2);

        if picking_type {
            item = item.child(render_type_picker(&step, cx));
        }
        if picking_role {
            item = item.child(render_role_picker(flow, &step, cx));
        }
        if let Some(next_panel) =
            render_next_inline_panels(flow, row, interaction, input_entity.as_ref(), cx)
        {
            item = item.child(next_panel);
        }
        if let Some(doc_editor) =
            render_documents_inline_editor(&step, interaction, input_entity.as_ref(), cx)
        {
            item = item.child(doc_editor);
        }

        Some(item.into_any_element())
    }
}

fn render_primary_line(
    step: &Step,
    interaction: &OutlineInteraction,
    is_swap_target: bool,
    input_entity: Option<&gpui::Entity<InputState>>,
    cx: &mut Context<FlowchartEditor>,
) -> AnyElement {
    let step_id = step.id.clone();
    let editing_num = matches!(
        interaction,
        OutlineInteraction::EditingNumber { step_id: id } if id == &step_id
    );
    let editing_act = matches!(
        interaction,
        OutlineInteraction::EditingActivity { step_id: id } if id == &step_id
    );
    let picking_type = matches!(
        interaction,
        OutlineInteraction::PickingType { step_id: id } if id == &step_id
    );

    let num_el: AnyElement = if editing_num && let Some(input) = input_entity {
        wrap_outline_input(
            format!("outline-num-in-{step_id}"),
            Some(44.0),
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
            .flex_shrink_0()
            .h(px(18.0))
            .min_w(px(24.0))
            .px(px(4.0))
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
            .tooltip(|window, cx| Tooltip::new("Step # (click to edit)").build(window, cx))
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
            .flex_shrink_0()
            .w(px(24.0))
            .h(px(18.0))
            .flex()
            .items_center()
            .justify_center()
            .child(svg_icon(shape_icon_svg(step.kind), 12.0, MUTED_FOREGROUND))
            .into_any_element()
    };

    let activity_el: AnyElement = if editing_act && let Some(input) = input_entity {
        div()
            .flex_1()
            .min_w(px(0.0))
            .child(wrap_outline_input(
                format!("outline-act-in-{step_id}"),
                None,
                Input::new(input).small(),
                cx,
            ))
            .into_any_element()
    } else {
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
            .flex_1()
            .min_w(px(0.0))
            .px(px(3.0))
            .py(px(1.0))
            .rounded(px(RADIUS_XS))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(BACKGROUND)))
            .text_size(px(TYPE_CONTROL.size))
            .line_height(px(15.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(FOREGROUND))
            .tooltip(|window, cx| Tooltip::new("Activity (click to edit)").build(window, cx))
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
    };

    let sid_type = step_id.clone();
    let type_label = kind_one_word(step.kind);
    let type_tip = format!("Type: {type_label} (click to change)");
    let type_pill = h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "outline-type-{step_id}"
        ))))
        .flex_shrink_0()
        .h(px(18.0))
        .px(px(4.0))
        .gap(px(3.0))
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
        .tooltip(move |window, cx| Tooltip::new(type_tip.clone()).build(window, cx))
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
            10.5,
            if picking_type {
                ACCENT_FOREGROUND
            } else {
                MUTED_FOREGROUND
            },
        ))
        .child(
            div()
                .text_size(px(TYPE_CAPTION.size))
                .text_color(rgb(if picking_type {
                    ACCENT_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                }))
                .child(type_label),
        );

    let sid_add = step_id.clone();
    let sid_del = step_id.clone();
    let mut right_actions = h_flex().flex_shrink_0().items_center().gap(px(SPACE_0_5));
    if is_swap_target {
        right_actions = right_actions.child(
            div()
                .px(px(4.0))
                .py(px(1.0))
                .rounded(px(RADIUS_XS))
                .bg(rgb(CARD))
                .border_1()
                .border_color(rgb(LANE_SELECTED))
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(FOREGROUND))
                .child("Swap"),
        );
    }
    right_actions = right_actions
        .child(type_pill)
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "outline-add-next-{step_id}"
                ))))
                .w(px(18.0))
                .h(px(18.0))
                .rounded(px(RADIUS_XS))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(BACKGROUND)))
                .tooltip(|window, cx| Tooltip::new("Insert connected next step").build(window, cx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.outline_insert_next_step(&sid_add, window, cx);
                }))
                .child(svg_icon(ICON_PLUS, 11.0, MUTED_FOREGROUND)),
        )
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "outline-del-{step_id}"
                ))))
                .w(px(18.0))
                .h(px(18.0))
                .rounded(px(RADIUS_XS))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(BACKGROUND)))
                .tooltip(|window, cx| Tooltip::new("Delete step").build(window, cx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.outline_delete_step(&sid_del, window, cx);
                }))
                .child(svg_icon(ICON_TRASH, 10.5, MUTED_FOREGROUND)),
        );

    h_flex()
        .w_full()
        .items_start()
        .gap(px(SPACE_1))
        .child(num_el)
        .child(activity_el)
        .child(right_actions)
        .into_any_element()
}

fn render_role_chip(
    flow: &Flow,
    step: &Step,
    picking: bool,
    cx: &mut Context<FlowchartEditor>,
) -> AnyElement {
    let step_id = step.id.clone();
    let role_label = format_role_label(flow, step);
    let role_tip = format!("Role: {role_label} (click to change)");
    h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "outline-role-{step_id}"
        ))))
        .max_w(px(140.0))
        .h(px(18.0))
        .px(px(5.0))
        .gap(px(3.0))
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
                    step_id: step_id.clone(),
                },
                cx,
            );
        }))
        .child(
            div()
                .min_w(px(0.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(TYPE_CAPTION.size))
                .text_color(rgb(if picking {
                    ACCENT_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                }))
                .child(role_label),
        )
        .child(svg_icon(ICON_CHEVRON_DOWN, 9.0, MUTED_FOREGROUND))
        .into_any_element()
}

fn render_type_picker(step: &Step, cx: &mut Context<FlowchartEditor>) -> AnyElement {
    let step_id = step.id.clone();
    h_flex()
        .w_full()
        .flex_wrap()
        .gap(px(SPACE_1))
        .pt(px(2.0))
        .children(ALL_TYPES.into_iter().map(|kind| {
            let active = step.kind == kind;
            let sid = step_id.clone();
            h_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "outline-pick-type-{step_id}-{kind:?}"
                ))))
                .h(px(20.0))
                .px(px(5.0))
                .gap(px(3.0))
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
                    10.5,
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
        }))
        .into_any_element()
}

fn render_role_picker(flow: &Flow, step: &Step, cx: &mut Context<FlowchartEditor>) -> AnyElement {
    let step_id = step.id.clone();
    h_flex()
        .w_full()
        .flex_wrap()
        .gap(px(SPACE_1))
        .pt(px(2.0))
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
                .py(px(1.5))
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
        }))
        .into_any_element()
}
