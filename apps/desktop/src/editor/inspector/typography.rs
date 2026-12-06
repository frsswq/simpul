//! Visio-style `Font & Size` formatting section for single-selected, multi-selected,
//! connector, and swimlane targets inside the right `Properties` pane.

use std::collections::HashSet;

use flow_core::{
    FONT_PRESETS, FONT_SIZE_PRESETS, Flow, TextStylePatch, apply_text_style_to_items,
    apply_text_style_to_lane,
};
use gpui::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rgb,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::{chip_btn, icon_action_btn};
use crate::editor::FlowchartEditor;
use crate::editor::icons::ICON_ROTATE_CCW;
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, BORDER_SUBTLE, CARD, FOREGROUND, HOVER,
    MUTED_FOREGROUND, RADIUS_XS, SPACE_1, SPACE_2, SPACE_3, field_label, font_features_tabular,
};

#[derive(Debug, Clone)]
pub(super) enum TextFormatTarget {
    Items(HashSet<String>),
    Lane(String),
}

struct TextFormatSummary {
    font: Option<String>,
    size: Option<u16>,
    bold: Option<bool>,
    has_override: bool,
}

fn summarize_text_format(flow: &Flow, target: &TextFormatTarget) -> TextFormatSummary {
    let mut entries: Vec<(&str, u16, bool, bool)> = Vec::new();
    match target {
        TextFormatTarget::Items(ids) => {
            for step in &flow.steps {
                if ids.contains(&step.id) {
                    entries.push((
                        step.effective_font(),
                        step.effective_font_size().round() as u16,
                        step.effective_bold(),
                        !step.style.is_default(),
                    ));
                }
            }
            for line in &flow.lines {
                if ids.contains(&line.id) {
                    entries.push((
                        line.effective_font(),
                        line.effective_font_size().round() as u16,
                        line.effective_bold(),
                        !line.style.is_default(),
                    ));
                }
            }
        }
        TextFormatTarget::Lane(lane_id) => {
            if let Some(lane) = flow.lanes.iter().find(|l| l.id == *lane_id) {
                entries.push((
                    lane.effective_font(),
                    lane.effective_font_size().round() as u16,
                    lane.effective_bold(),
                    !lane.style.is_default(),
                ));
            }
        }
    }

    let Some(&(first_font, first_size, first_bold, _)) = entries.first() else {
        return TextFormatSummary {
            font: None,
            size: None,
            bold: None,
            has_override: false,
        };
    };
    let same_font = entries.iter().all(|(f, _, _, _)| *f == first_font);
    let same_size = entries.iter().all(|(_, s, _, _)| *s == first_size);
    let same_bold = entries.iter().all(|(_, _, b, _)| *b == first_bold);
    let has_override = entries.iter().any(|(_, _, _, ov)| *ov);
    TextFormatSummary {
        font: same_font.then(|| first_font.to_owned()),
        size: same_size.then_some(first_size),
        bold: same_bold.then_some(first_bold),
        has_override,
    }
}

impl FlowchartEditor {
    fn apply_text_patch(
        &mut self,
        target: &TextFormatTarget,
        patch: TextStylePatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            TextFormatTarget::Items(ids) => {
                let ids = ids.clone();
                self.apply_edit_and_sync(
                    |f| apply_text_style_to_items(f, &ids, &patch),
                    window,
                    cx,
                );
            }
            TextFormatTarget::Lane(lane_id) => {
                let lane_id = lane_id.clone();
                self.apply_edit_and_sync(
                    |f| apply_text_style_to_lane(f, &lane_id, &patch),
                    window,
                    cx,
                );
            }
        }
    }

    pub(super) fn render_font_controls(
        &self,
        target: TextFormatTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let summary = summarize_text_format(self.flow(), &target);
        let size_readout = summary
            .size
            .map_or_else(|| "Mixed".to_owned(), |s| format!("{s} px"));
        let bold_active = summary.bold == Some(true);
        let next_bold = !bold_active;

        let mut header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(field_label("Font & Size"));
        if summary.has_override {
            let t_reset = target.clone();
            header = header.child(icon_action_btn(
                "btn-reset-font",
                ICON_ROTATE_CCW,
                "Reset Font & Size to Default",
                true,
                cx.listener(move |this, _, window, cx| {
                    this.apply_text_patch(&t_reset, TextStylePatch::Reset, window, cx);
                }),
            ));
        }

        let t_dec = target.clone();
        let t_inc = target.clone();
        let t_bold = target.clone();

        let size_bar = h_flex()
            .w_full()
            .gap(px(SPACE_1))
            .items_center()
            .child(chip_btn(
                "font-size-dec",
                "A-",
                false,
                cx.listener(move |this, _, window, cx| {
                    this.apply_text_patch(&t_dec, TextStylePatch::StepSize(-1), window, cx);
                }),
            ))
            .child(
                div()
                    .w(px(58.0))
                    .h(px(22.0))
                    .rounded(px(RADIUS_XS))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(CARD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_features(font_features_tabular())
                    .text_size(px(10.5))
                    .text_color(rgb(FOREGROUND))
                    .child(size_readout),
            )
            .child(chip_btn(
                "font-size-inc",
                "A+",
                false,
                cx.listener(move |this, _, window, cx| {
                    this.apply_text_patch(&t_inc, TextStylePatch::StepSize(1), window, cx);
                }),
            ))
            .child(
                div()
                    .id("font-bold-toggle")
                    .w(px(28.0))
                    .h(px(22.0))
                    .rounded(px(RADIUS_XS))
                    .border_1()
                    .border_color(rgb(if bold_active { ACCENT_BORDER } else { BORDER }))
                    .bg(rgb(if bold_active { ACCENT } else { CARD }))
                    .hover(move |s| s.bg(rgb(if bold_active { ACCENT } else { HOVER })))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(|window, cx| Tooltip::new("Bold").build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_text_patch(
                            &t_bold,
                            TextStylePatch::Bold(Some(next_bold)),
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(if bold_active {
                                ACCENT_FOREGROUND
                            } else {
                                FOREGROUND
                            }))
                            .child("B"),
                    ),
            );

        let size_chips =
            h_flex()
                .w_full()
                .gap(px(SPACE_1))
                .children(FONT_SIZE_PRESETS.into_iter().map(|sz| {
                    let t = target.clone();
                    let active = summary.size == Some(sz);
                    let label: SharedString = sz.to_string().into();
                    div()
                        .id(SharedString::from(format!("font-sz-{sz}")))
                        .flex_1()
                        .h(px(20.0))
                        .rounded(px(RADIUS_XS))
                        .border_1()
                        .border_color(rgb(if active { ACCENT_BORDER } else { BORDER }))
                        .bg(rgb(if active { ACCENT } else { CARD }))
                        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_features(font_features_tabular())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_text_patch(&t, TextStylePatch::Size(Some(sz)), window, cx);
                        }))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(rgb(if active {
                                    ACCENT_FOREGROUND
                                } else {
                                    MUTED_FOREGROUND
                                }))
                                .child(label),
                        )
                }));

        let mut font_rows = v_flex().gap(px(SPACE_1));
        for pair in FONT_PRESETS.chunks(2) {
            let mut row = h_flex().w_full().gap(px(SPACE_1));
            for &preset in pair {
                let t = target.clone();
                let active = summary.font.as_deref() == Some(preset);
                row = row.child(chip_btn(
                    SharedString::from(format!("font-fam-{preset}")),
                    preset,
                    active,
                    cx.listener(move |this, _, window, cx| {
                        this.apply_text_patch(
                            &t,
                            TextStylePatch::Font(Some(preset.to_owned())),
                            window,
                            cx,
                        );
                    }),
                ));
            }
            font_rows = font_rows.child(row);
        }

        let mut section = v_flex()
            .gap(px(SPACE_2))
            .pb(px(SPACE_3))
            .border_b_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(header)
            .child(font_rows);
        if summary.font.is_none() {
            section = section.child(
                div()
                    .text_size(px(10.0))
                    .text_color(rgb(MUTED_FOREGROUND))
                    .child("Font family: Mixed"),
            );
        }
        section.child(size_bar).child(size_chips)
    }
}
