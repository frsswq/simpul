//! `Next` outgoing connector chips (with loop badges, jump, label editor, add/remove)
//! and `Documents` inline editor / style toggle for outline sidebar rows.

use flow_core::{DocumentStyle, Flow, OutlineNext, OutlineRow, Step, shows_number};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};
use gpui_component::Sizable as _;
use gpui_component::input::{Input, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::row::{kind_one_word, wrap_outline_input};
use crate::editor::FlowchartEditor;
use crate::editor::icons::{ICON_CLOSE, ICON_DOCUMENT, ICON_EDIT, ICON_PLUS, svg_icon};
use crate::editor::state::OutlineInteraction;
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD, FOREGROUND,
    HOVER, LANE_INSERT, MUTED_FOREGROUND, RADIUS_XS, SIDEBAR, SPACE_0_5, SPACE_1, TYPE_CAPTION,
    TYPE_RIBBON_ITEM, font_features_tabular,
};

fn format_target_ref(flow: &Flow, step_id: &str) -> String {
    let Some(step) = flow.steps.iter().find(|s| s.id == step_id) else {
        return "?".to_owned();
    };
    if shows_number(step) {
        format!("#{}", step.number.trim())
    } else {
        let single_line = step.text.replace('\n', " ");
        let trimmed = single_line.trim();
        if trimmed.is_empty() {
            kind_one_word(step.kind).to_owned()
        } else if trimmed.chars().count() > 16 {
            let short: String = trimmed.chars().take(15).collect();
            format!("{short}...")
        } else {
            trimmed.to_owned()
        }
    }
}

fn format_step_option(step: &Step) -> String {
    let single_line = step.text.replace('\n', " ");
    let trimmed = single_line.trim();
    let snippet = if trimmed.chars().count() > 26 {
        let short: String = trimmed.chars().take(25).collect();
        format!("{short}...")
    } else if trimmed.is_empty() {
        kind_one_word(step.kind).to_owned()
    } else {
        trimmed.to_owned()
    };
    if shows_number(step) {
        format!("#{} {snippet}", step.number.trim())
    } else {
        format!("{}: {snippet}", kind_one_word(step.kind))
    }
}

pub(super) fn render_next_field(
    flow: &Flow,
    row: &OutlineRow,
    interaction: &OutlineInteraction,
    input_entity: Option<&gpui::Entity<InputState>>,
    cx: &mut Context<FlowchartEditor>,
) -> AnyElement {
    let step_id = row.step_id.clone();
    let adding_conn = matches!(
        interaction,
        OutlineInteraction::AddingConnection { from_step_id } if from_step_id == &step_id
    );
    let editing_line_id = match interaction {
        OutlineInteraction::EditingBranchLabel { line_id }
            if row.next.iter().any(|n| n.line_id == *line_id) =>
        {
            Some(line_id.clone())
        }
        _ => None,
    };

    let mut chips = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(SPACE_1));
    for edge in &row.next {
        chips = chips.child(render_next_chip(flow, edge, cx));
    }

    let sid_add = step_id.clone();
    chips = chips.child(
        h_flex()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-conn-add-{step_id}"
            ))))
            .h(px(20.0))
            .px(px(5.0))
            .gap(px(2.0))
            .rounded(px(RADIUS_XS))
            .border_1()
            .border_color(rgb(if adding_conn {
                ACCENT_BORDER
            } else {
                BORDER_SUBTLE
            }))
            .bg(rgb(if adding_conn { ACCENT } else { SIDEBAR }))
            .hover(move |s| s.bg(rgb(if adding_conn { ACCENT } else { HOVER })))
            .cursor_pointer()
            .items_center()
            .tooltip(|window, cx| Tooltip::new("Connect to another step").build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_outline_picker(
                    OutlineInteraction::AddingConnection {
                        from_step_id: sid_add.clone(),
                    },
                    cx,
                );
            }))
            .child(svg_icon(ICON_PLUS, 10.0, MUTED_FOREGROUND)),
    );

    let mut col = v_flex().w_full().gap(px(SPACE_1)).child(chips);

    if let Some(ref lid) = editing_line_id {
        let mut label_editor = v_flex()
            .w_full()
            .p(px(SPACE_1))
            .gap(px(SPACE_1))
            .rounded(px(RADIUS_XS))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(CARD));

        let presets = [("Yes", Some("Yes")), ("No", Some("No")), ("None", None)];
        let preset_row =
            h_flex()
                .w_full()
                .items_center()
                .gap(px(SPACE_1))
                .children(presets.into_iter().map(|(title, val)| {
                    let line_id_btn = lid.clone();
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "outline-lbl-preset-{lid}-{title}"
                        ))))
                        .px(px(6.0))
                        .py(px(1.5))
                        .rounded(px(RADIUS_XS))
                        .border_1()
                        .border_color(rgb(BORDER_SUBTLE))
                        .bg(rgb(BACKGROUND))
                        .hover(|s| s.bg(rgb(HOVER)))
                        .cursor_pointer()
                        .text_size(px(TYPE_CAPTION.size))
                        .text_color(rgb(FOREGROUND))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.outline_set_branch_label_preset(&line_id_btn, val, window, cx);
                        }))
                        .child(title)
                }));
        label_editor = label_editor.child(preset_row);
        if let Some(input) = input_entity {
            label_editor = label_editor.child(wrap_outline_input(
                format!("outline-lbl-in-{lid}"),
                None,
                Input::new(input).small(),
                cx,
            ));
        }
        col = col.child(label_editor);
    }

    if adding_conn {
        let existing_targets: Vec<&str> = row.next.iter().map(|n| n.to_step_id.as_str()).collect();
        let candidates: Vec<&Step> = flow
            .steps
            .iter()
            .filter(|s| s.id != step_id && !existing_targets.contains(&s.id.as_str()))
            .collect();
        let mut picker = v_flex()
            .w_full()
            .p(px(SPACE_1))
            .gap(px(SPACE_0_5))
            .rounded(px(RADIUS_XS))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(CARD));
        if candidates.is_empty() {
            picker = picker.child(
                div()
                    .px(px(4.0))
                    .py(px(2.0))
                    .text_size(px(TYPE_CAPTION.size))
                    .text_color(rgb(MUTED_FOREGROUND))
                    .child("No other steps to connect"),
            );
        } else {
            for cand in candidates {
                let from_id = step_id.clone();
                let to_id = cand.id.clone();
                let label = format_step_option(cand);
                picker = picker.child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "outline-conn-pick-{step_id}-{}",
                            cand.id
                        ))))
                        .w_full()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(RADIUS_XS))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(TYPE_RIBBON_ITEM.size))
                        .text_color(rgb(FOREGROUND))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.outline_add_connection(&from_id, &to_id, window, cx);
                        }))
                        .child(label),
                );
            }
        }
        col = col.child(picker);
    }

    col.into_any_element()
}

fn render_next_chip(
    flow: &Flow,
    edge: &OutlineNext,
    cx: &mut Context<FlowchartEditor>,
) -> impl IntoElement {
    let target_ref = format_target_ref(flow, &edge.to_step_id);
    let single_line_lbl = edge
        .label
        .as_deref()
        .map(|s| s.replace('\n', " "))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let text = match single_line_lbl {
        Some(lbl) => format!("{lbl} -> {target_ref}"),
        None => format!("-> {target_ref}"),
    };
    let target_jump = edge.to_step_id.clone();
    let line_edit = edge.line_id.clone();
    let line_del = edge.line_id.clone();
    let initial_lbl = edge.label.clone().unwrap_or_default();

    let mut chip = h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "outline-edge-{}",
            edge.line_id
        ))))
        .max_w_full()
        .h(px(20.0))
        .pl(px(5.0))
        .pr(px(3.0))
        .gap(px(3.0))
        .rounded(px(RADIUS_XS))
        .border_1()
        .border_color(rgb(BORDER_SUBTLE))
        .bg(rgb(BACKGROUND))
        .items_center()
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "outline-edge-jump-{}",
                    edge.line_id
                ))))
                .min_w(px(0.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(ACCENT_FOREGROUND)))
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .font_features(font_features_tabular())
                .text_color(rgb(FOREGROUND))
                .tooltip(|window, cx| Tooltip::new("Jump to target step").build(window, cx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.outline_select_step(&target_jump, true, window, cx);
                }))
                .child(text),
        );

    if edge.is_loop {
        chip = chip.child(
            div()
                .px(px(3.0))
                .rounded(px(2.0))
                .bg(rgb(CARD))
                .border_1()
                .border_color(rgb(BORDER))
                .text_size(px(9.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(LANE_INSERT))
                .child("Loop"),
        );
    }

    chip.child(
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-edge-edit-{}",
                edge.line_id
            ))))
            .w(px(14.0))
            .h(px(14.0))
            .rounded(px(2.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .tooltip(|window, cx| Tooltip::new("Edit branch label").build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.begin_outline_text_edit(
                    OutlineInteraction::EditingBranchLabel {
                        line_id: line_edit.clone(),
                    },
                    initial_lbl.clone(),
                    window,
                    cx,
                );
            }))
            .child(svg_icon(ICON_EDIT, 9.5, MUTED_FOREGROUND)),
    )
    .child(
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-edge-del-{}",
                edge.line_id
            ))))
            .w(px(14.0))
            .h(px(14.0))
            .rounded(px(2.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .tooltip(|window, cx| Tooltip::new("Remove connection").build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.outline_remove_line(&line_del, window, cx);
            }))
            .child(svg_icon(ICON_CLOSE, 9.0, MUTED_FOREGROUND)),
    )
}

pub(super) fn render_documents_field(
    step: &Step,
    interaction: &OutlineInteraction,
    input_entity: Option<&gpui::Entity<InputState>>,
    cx: &mut Context<FlowchartEditor>,
) -> AnyElement {
    let step_id = step.id.clone();
    let editing = matches!(
        interaction,
        OutlineInteraction::EditingDocument { step_id: id } if id == &step_id
    );
    if editing && let Some(input) = input_entity {
        return wrap_outline_input(
            format!("outline-doc-in-{step_id}"),
            None,
            Input::new(input).small(),
            cx,
        );
    }

    if let Some(ref doc_text) = step.document {
        let sid_edit = step_id.clone();
        let init_doc = doc_text.clone();
        let sid_style = step_id.clone();
        let cur_style = step.document_style;
        let sid_del = step_id.clone();
        let display = doc_text.replace('\n', " ");
        let style_badge = match cur_style {
            DocumentStyle::Single => "Single",
            DocumentStyle::Multiple => "Multi",
        };
        return h_flex()
            .w_full()
            .items_center()
            .gap(px(SPACE_1))
            .child(
                h_flex()
                    .id(ElementId::Name(SharedString::from(format!(
                        "outline-doc-edit-{step_id}"
                    ))))
                    .flex_1()
                    .min_w(px(0.0))
                    .h(px(20.0))
                    .px(px(5.0))
                    .gap(px(SPACE_1))
                    .rounded(px(RADIUS_XS))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .bg(rgb(BACKGROUND))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .items_center()
                    .tooltip(|window, cx| Tooltip::new("Click to edit document").build(window, cx))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.begin_outline_text_edit(
                            OutlineInteraction::EditingDocument {
                                step_id: sid_edit.clone(),
                            },
                            init_doc.clone(),
                            window,
                            cx,
                        );
                    }))
                    .child(svg_icon(ICON_DOCUMENT, 11.0, MUTED_FOREGROUND))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(TYPE_RIBBON_ITEM.size))
                            .text_color(rgb(FOREGROUND))
                            .child(display),
                    ),
            )
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "outline-doc-style-{step_id}"
                    ))))
                    .h(px(20.0))
                    .px(px(4.0))
                    .rounded(px(RADIUS_XS))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .bg(rgb(SIDEBAR))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(TYPE_CAPTION.size))
                    .text_color(rgb(MUTED_FOREGROUND))
                    .tooltip(|window, cx| {
                        Tooltip::new("Toggle Single / Multiple document stack").build(window, cx)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.outline_toggle_document_style(&sid_style, cur_style, window, cx);
                    }))
                    .child(style_badge),
            )
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "outline-doc-del-{step_id}"
                    ))))
                    .w(px(18.0))
                    .h(px(18.0))
                    .rounded(px(RADIUS_XS))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .tooltip(|window, cx| Tooltip::new("Remove document").build(window, cx))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.outline_remove_document(&sid_del, window, cx);
                    }))
                    .child(svg_icon(ICON_CLOSE, 9.5, MUTED_FOREGROUND)),
            )
            .into_any_element();
    }

    let sid_add = step_id.clone();
    h_flex()
        .w_full()
        .items_center()
        .child(
            h_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "outline-doc-add-{step_id}"
                ))))
                .h(px(20.0))
                .px(px(6.0))
                .gap(px(3.0))
                .rounded(px(RADIUS_XS))
                .border_1()
                .border_color(rgb(BORDER_SUBTLE))
                .bg(rgb(SIDEBAR))
                .hover(|s| s.bg(rgb(HOVER)))
                .cursor_pointer()
                .items_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin_outline_text_edit(
                        OutlineInteraction::EditingDocument {
                            step_id: sid_add.clone(),
                        },
                        String::new(),
                        window,
                        cx,
                    );
                }))
                .child(svg_icon(ICON_PLUS, 10.0, MUTED_FOREGROUND))
                .child(
                    div()
                        .text_size(px(TYPE_CAPTION.size))
                        .text_color(rgb(MUTED_FOREGROUND))
                        .child("Add"),
                ),
        )
        .into_any_element()
}
