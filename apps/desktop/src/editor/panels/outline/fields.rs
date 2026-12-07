//! Compact inline `Next` connector chips (with loop badges, jump, label editor, add/remove)
//! and `Documents` chips/editors for the 2-line outline sidebar rows.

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
        } else if trimmed.chars().count() > 14 {
            let short: String = trimmed.chars().take(13).collect();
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

pub(super) fn render_next_chips(
    flow: &Flow,
    row: &OutlineRow,
    interaction: &OutlineInteraction,
    cx: &mut Context<FlowchartEditor>,
) -> Vec<AnyElement> {
    let step_id = row.step_id.clone();
    let adding_conn = matches!(
        interaction,
        OutlineInteraction::AddingConnection { from_step_id } if from_step_id == &step_id
    );
    let mut out: Vec<AnyElement> = row
        .next
        .iter()
        .map(|edge| render_next_chip(flow, edge, cx).into_any_element())
        .collect();

    let sid_add = step_id.clone();
    out.push(
        h_flex()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-conn-add-{step_id}"
            ))))
            .h(px(18.0))
            .px(px(4.0))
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
            .tooltip(|window, cx| Tooltip::new("Next: connect to another step").build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_outline_picker(
                    OutlineInteraction::AddingConnection {
                        from_step_id: sid_add.clone(),
                    },
                    cx,
                );
            }))
            .child(svg_icon(ICON_PLUS, 9.5, MUTED_FOREGROUND))
            .into_any_element(),
    );
    out
}

pub(super) fn render_next_inline_panels(
    flow: &Flow,
    row: &OutlineRow,
    interaction: &OutlineInteraction,
    input_entity: Option<&gpui::Entity<InputState>>,
    cx: &mut Context<FlowchartEditor>,
) -> Option<AnyElement> {
    let step_id = row.step_id.clone();
    if let OutlineInteraction::EditingBranchLabel { line_id } = interaction
        && row.next.iter().any(|n| n.line_id == *line_id)
    {
        let lid = line_id.clone();
        let mut label_editor = v_flex()
            .w_full()
            .p(px(SPACE_1))
            .gap(px(SPACE_1))
            .rounded(px(RADIUS_XS))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(CARD));
        let presets = [("Yes", Some("Yes")), ("No", Some("No")), ("None", None)];
        label_editor =
            label_editor.child(h_flex().w_full().items_center().gap(px(SPACE_1)).children(
                presets.into_iter().map(|(title, val)| {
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
                }),
            ));
        if let Some(input) = input_entity {
            label_editor = label_editor.child(wrap_outline_input(
                format!("outline-lbl-in-{lid}"),
                None,
                Input::new(input).small(),
                cx,
            ));
        }
        return Some(label_editor.into_any_element());
    }

    if let OutlineInteraction::AddingConnection { from_step_id } = interaction
        && from_step_id == &step_id
    {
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
        return Some(picker.into_any_element());
    }

    None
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
    let tip = format!("Next: {text} (click to jump)");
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
        .h(px(18.0))
        .pl(px(5.0))
        .pr(px(2.0))
        .gap(px(2.0))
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
                .text_size(px(TYPE_CAPTION.size))
                .font_features(font_features_tabular())
                .text_color(rgb(FOREGROUND))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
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
                .text_size(px(9.0))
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
            .w(px(13.0))
            .h(px(13.0))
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
            .child(svg_icon(ICON_EDIT, 9.0, MUTED_FOREGROUND)),
    )
    .child(
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-edge-del-{}",
                edge.line_id
            ))))
            .w(px(13.0))
            .h(px(13.0))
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
            .child(svg_icon(ICON_CLOSE, 8.5, MUTED_FOREGROUND)),
    )
}

pub(super) fn render_documents_chip(step: &Step, cx: &mut Context<FlowchartEditor>) -> AnyElement {
    let step_id = step.id.clone();
    if let Some(ref doc_text) = step.document {
        let sid_edit = step_id.clone();
        let init_doc = doc_text.clone();
        let sid_style = step_id.clone();
        let cur_style = step.document_style;
        let sid_del = step_id.clone();
        let display = doc_text.replace('\n', " ");
        let doc_tip = format!("Documents: {display} (click to edit)");
        let style_badge = match cur_style {
            DocumentStyle::Single => "1",
            DocumentStyle::Multiple => "Multi",
        };
        return h_flex()
            .id(ElementId::Name(SharedString::from(format!(
                "outline-doc-chip-{step_id}"
            ))))
            .max_w(px(180.0))
            .h(px(18.0))
            .pl(px(5.0))
            .pr(px(2.0))
            .gap(px(3.0))
            .rounded(px(RADIUS_XS))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .bg(rgb(BACKGROUND))
            .items_center()
            .child(
                h_flex()
                    .id(ElementId::Name(SharedString::from(format!(
                        "outline-doc-edit-{step_id}"
                    ))))
                    .min_w(px(0.0))
                    .gap(px(3.0))
                    .cursor_pointer()
                    .items_center()
                    .hover(|s| s.text_color(rgb(ACCENT_FOREGROUND)))
                    .tooltip(move |window, cx| Tooltip::new(doc_tip.clone()).build(window, cx))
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
                    .child(svg_icon(ICON_DOCUMENT, 10.0, MUTED_FOREGROUND))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(TYPE_CAPTION.size))
                            .text_color(rgb(FOREGROUND))
                            .child(display),
                    ),
            )
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "outline-doc-style-{step_id}"
                    ))))
                    .px(px(3.0))
                    .rounded(px(2.0))
                    .bg(rgb(CARD))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .text_size(px(9.0))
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
                    .w(px(13.0))
                    .h(px(13.0))
                    .rounded(px(2.0))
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
                    .child(svg_icon(ICON_CLOSE, 8.5, MUTED_FOREGROUND)),
            )
            .into_any_element();
    }

    let sid_add = step_id.clone();
    h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "outline-doc-add-{step_id}"
        ))))
        .h(px(18.0))
        .px(px(4.0))
        .gap(px(2.0))
        .rounded(px(RADIUS_XS))
        .border_1()
        .border_color(rgb(BORDER_SUBTLE))
        .bg(rgb(SIDEBAR))
        .hover(|s| s.bg(rgb(HOVER)))
        .cursor_pointer()
        .items_center()
        .tooltip(|window, cx| Tooltip::new("Add Document").build(window, cx))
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
        .child(svg_icon(ICON_PLUS, 8.5, MUTED_FOREGROUND))
        .child(svg_icon(ICON_DOCUMENT, 10.0, MUTED_FOREGROUND))
        .into_any_element()
}

pub(super) fn render_documents_inline_editor(
    step: &Step,
    interaction: &OutlineInteraction,
    input_entity: Option<&gpui::Entity<InputState>>,
    cx: &mut Context<FlowchartEditor>,
) -> Option<AnyElement> {
    let step_id = step.id.clone();
    let editing = matches!(
        interaction,
        OutlineInteraction::EditingDocument { step_id: id } if id == &step_id
    );
    if !editing {
        return None;
    }
    let input = input_entity?;
    Some(wrap_outline_input(
        format!("outline-doc-in-{step_id}"),
        None,
        Input::new(input).small(),
        cx,
    ))
}
