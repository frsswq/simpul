//! Row 2 of the top ribbon: Figma-style Font Family/Size/Bold controls, Horizontal & Vertical
//! Margin/Spacing inputs, and contextual Shape, Connector, Multi-select, and Swimlane actions.

use flow_core::{TextStylePatch, set_column_gap, set_left_margin, set_right_margin, set_row_gap};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};
use gpui_component::input::Input;
use gpui_component::tooltip::Tooltip;
use gpui_component::{Sizable as _, h_flex};

use super::{
    BOLD_BTN_W, FONT_TRIGGER_W, RIBBON_CTRL_H, SIZE_BOX_W, SPACING_BOX_W, ribbon_chip_btn,
    summarize_text_format,
};
use crate::editor::FlowchartEditor;
use crate::editor::icons::{
    ICON_CHEVRON_DOWN, ICON_ROTATE_CCW, ICON_SPACING_H, ICON_SPACING_V, svg_icon,
};
use crate::editor::state::{HeaderSelection, ToolbarMenu};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    DISABLED_FOREGROUND, FOREGROUND, FORMAT_BAR_HEIGHT, HOVER, ICON_SM, MUTED_FOREGROUND,
    RADIUS_SM, SPACE_0_5, SPACE_1, SPACE_1_5, SPACE_2, SPACE_3, TYPE_LABEL, TYPE_RIBBON_ITEM,
    font_features_tabular, toolbar_divider,
};

impl FlowchartEditor {
    pub(super) fn render_format_ribbon_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self.current_text_target();
        let has_target = target.is_some();
        let summary = target
            .as_ref()
            .map(|t| summarize_text_format(self.flow(), t));
        let active_menu = self.toolbar_menu();

        let font_label: SharedString = match &summary {
            Some(s) => s
                .font
                .clone()
                .map_or_else(|| "Mixed".into(), SharedString::from),
            None => "Font".into(),
        };
        let font_is_muted = summary.as_ref().is_none_or(|s| s.font.is_none());
        let bold_active = summary.as_ref().is_some_and(|s| s.bold == Some(true));
        let next_bold = !bold_active;

        let font_menu_open = active_menu == ToolbarMenu::FontFamily;
        let size_menu_open = active_menu == ToolbarMenu::FontSize;

        // 1. Figma-style Font Family dropdown trigger
        let font_tooltip = if has_target {
            format!("Font Family: {font_label}")
        } else {
            "Select shapes, connectors, or a swimlane to change font".to_owned()
        };
        let mut font_trigger = h_flex()
            .id("rb-font-family")
            .flex_shrink_0()
            .w(px(FONT_TRIGGER_W))
            .h(px(RIBBON_CTRL_H))
            .px(px(SPACE_2))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(rgb(if font_menu_open {
                ACCENT_BORDER
            } else {
                BORDER
            }))
            .bg(rgb(if font_menu_open {
                ACCENT
            } else if has_target {
                CARD
            } else {
                BACKGROUND
            }))
            .items_center()
            .justify_between()
            .gap(px(SPACE_1))
            // No tooltip while the dropdown is open, so it never covers the search box.
            .when(!font_menu_open, |el| {
                el.tooltip(move |window, cx| Tooltip::new(font_tooltip.clone()).build(window, cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(TYPE_RIBBON_ITEM.size))
                    .text_color(rgb(if !has_target {
                        DISABLED_FOREGROUND
                    } else if font_is_muted {
                        MUTED_FOREGROUND
                    } else {
                        FOREGROUND
                    }))
                    .child(font_label),
            )
            .child(svg_icon(
                ICON_CHEVRON_DOWN,
                ICON_SM,
                if has_target {
                    MUTED_FOREGROUND
                } else {
                    DISABLED_FOREGROUND
                },
            ));
        if has_target {
            font_trigger = font_trigger
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(if font_menu_open { ACCENT } else { HOVER })))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_font_family_menu(window, cx);
                }));
        }

        // 2. Bold toggle button
        let mut bold_btn = div()
            .id("rb-font-bold")
            .w(px(BOLD_BTN_W))
            .h(px(RIBBON_CTRL_H))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(rgb(if bold_active { ACCENT_BORDER } else { BORDER }))
            .bg(rgb(if bold_active {
                ACCENT
            } else if has_target {
                CARD
            } else {
                BACKGROUND
            }))
            .flex()
            .items_center()
            .justify_center()
            .tooltip(|window, cx| Tooltip::new("Bold").build(window, cx))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(if !has_target {
                        DISABLED_FOREGROUND
                    } else if bold_active {
                        ACCENT_FOREGROUND
                    } else {
                        FOREGROUND
                    }))
                    .child("B"),
            );
        if let Some(t_bold) = target {
            bold_btn = bold_btn
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(if bold_active { ACCENT } else { HOVER })))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_text_patch(
                        &t_bold,
                        TextStylePatch::Bold(Some(next_bold)),
                        window,
                        cx,
                    );
                }));
        }

        // 3. Compact Font Size editable combobox + dropdown chevron
        let mut size_chevron = div()
            .id("rb-font-size-menu")
            .w(px(16.0))
            .h_full()
            .border_l_1()
            .border_color(rgb(BORDER_SUBTLE))
            .flex()
            .items_center()
            .justify_center()
            .when(!size_menu_open, |el| {
                el.tooltip(|window, cx| Tooltip::new("Font Size Presets").build(window, cx))
            })
            .child(svg_icon(
                ICON_CHEVRON_DOWN,
                10.0,
                if has_target {
                    MUTED_FOREGROUND
                } else {
                    DISABLED_FOREGROUND
                },
            ));
        if has_target {
            size_chevron = size_chevron
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(if size_menu_open { ACCENT } else { HOVER })))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.update_chrome(|chrome| {
                        chrome.toolbar_menu.toggle(ToolbarMenu::FontSize);
                    });
                    cx.notify();
                }));
        }

        let size_field: AnyElement = if has_target {
            div()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .pl(px(SPACE_0_5))
                .flex()
                .items_center()
                .font_features(font_features_tabular())
                .child(Input::new(&self.font_size_input).appearance(false).xsmall())
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .pl(px(SPACE_1_5))
                .flex()
                .items_center()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .text_color(rgb(DISABLED_FOREGROUND))
                .child("-")
                .into_any_element()
        };

        let size_combo = h_flex()
            .id("rb-font-size-combo")
            .w(px(SIZE_BOX_W))
            .h(px(RIBBON_CTRL_H))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(rgb(if size_menu_open {
                ACCENT_BORDER
            } else {
                BORDER
            }))
            .bg(rgb(if has_target { CARD } else { BACKGROUND }))
            .items_center()
            .overflow_hidden()
            .tooltip(move |window, cx| {
                Tooltip::new(if has_target {
                    "Font Size (px) - Type a value or pick from menu"
                } else {
                    "Select items to change font size"
                })
                .build(window, cx)
            })
            .child(size_field)
            .child(size_chevron);

        // 4. Context-aware Horizontal & Vertical Margin Spacing controls (per-column/row or global)
        let scoped_col = self.selected_spacing_column();
        let scoped_row = self.selected_spacing_row();
        let spacing = &self.flow().spacing;
        let col_override = scoped_col.is_some_and(|c| spacing.has_col_gap_override(c));
        let outer_margin_override = scoped_col.is_none() && spacing.has_outer_margin_override();
        let h_highlighted = col_override || outer_margin_override;
        let row_override = scoped_row
            .as_ref()
            .is_some_and(|(lid, t)| spacing.has_row_gap_override(lid, *t));
        let h_tooltip = match scoped_col {
            Some(c) => format!(
                "Column {} Gap (px, 32-200) · Drag gap on canvas or type",
                c + 1
            ),
            None if outer_margin_override => format!(
                "Global Column Spacing (px, 32-200) · Left margin {} px, Right margin {} px",
                spacing.effective_left_margin_px(),
                spacing.effective_right_margin_px(),
            ),
            None => "Global Column Spacing & Margin (px, 32-200) · Drag margins or gaps on canvas"
                .to_owned(),
        };
        let v_tooltip = match &scoped_row {
            Some(_) => {
                "Selected Row / Lane Spacing (px, 24-160) · Drag gap on canvas or type".to_owned()
            }
            None => "Global Row Spacing & Margin (px, 24-160)".to_owned(),
        };

        let spacing_h = h_flex()
            .id("rb-spacing-h")
            .w(px(SPACING_BOX_W))
            .h(px(RIBBON_CTRL_H))
            .pl(px(SPACE_1_5))
            .pr(px(SPACE_0_5))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(rgb(if h_highlighted { ACCENT_BORDER } else { BORDER }))
            .bg(rgb(if h_highlighted { ACCENT } else { CARD }))
            .items_center()
            .gap(px(SPACE_0_5))
            .tooltip(move |window, cx| Tooltip::new(h_tooltip.clone()).build(window, cx))
            .child(svg_icon(
                ICON_SPACING_H,
                ICON_SM,
                if h_highlighted {
                    ACCENT_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .font_features(font_features_tabular())
                    .child(Input::new(&self.spacing_h_input).appearance(false).xsmall()),
            );

        let spacing_v = h_flex()
            .id("rb-spacing-v")
            .w(px(SPACING_BOX_W))
            .h(px(RIBBON_CTRL_H))
            .pl(px(SPACE_1_5))
            .pr(px(SPACE_0_5))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(rgb(if row_override { ACCENT_BORDER } else { BORDER }))
            .bg(rgb(if row_override { ACCENT } else { CARD }))
            .items_center()
            .gap(px(SPACE_0_5))
            .tooltip(move |window, cx| Tooltip::new(v_tooltip.clone()).build(window, cx))
            .child(svg_icon(
                ICON_SPACING_V,
                ICON_SM,
                if row_override {
                    ACCENT_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .font_features(font_features_tabular())
                    .child(Input::new(&self.spacing_v_input).appearance(false).xsmall()),
            );

        let reset_gap_btn = (col_override || row_override || outer_margin_override).then(|| {
            let col_to_clear = scoped_col;
            let row_to_clear = scoped_row.clone();
            let clear_outer = outer_margin_override;
            let reset_tip = if clear_outer && !col_override && !row_override {
                "Reset left/right margins to global spacing"
            } else {
                "Reset selected column/row spacing to global"
            };
            div()
                .id("rb-spacing-reset-local")
                .w(px(24.0))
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
                .tooltip(move |window, cx| Tooltip::new(reset_tip).build(window, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let c = col_to_clear;
                    let r = row_to_clear.clone();
                    this.apply_edit_and_sync(
                        |f| {
                            let mut next = f.clone();
                            if let Some(col) = c {
                                next = set_column_gap(&next, col, None);
                            } else if clear_outer {
                                next = set_left_margin(&next, None);
                                next = set_right_margin(&next, None);
                            }
                            if let Some((ref lid, track)) = r {
                                next = set_row_gap(&next, lid, track, None);
                            }
                            next
                        },
                        window,
                        cx,
                    );
                }))
                .child(svg_icon(ICON_ROTATE_CCW, ICON_SM, MUTED_FOREGROUND))
        });

        let contextual = self.render_contextual_ribbon_group(cx);

        let mut bar = h_flex()
            .w_full()
            .h(px(FORMAT_BAR_HEIGHT))
            .px(px(SPACE_3))
            .items_center()
            .gap(px(SPACE_1))
            .bg(rgb(CARD))
            .border_b_1()
            .border_color(rgb(BORDER))
            // Text format controls show only when there is text to format.
            .when(has_target, |bar| {
                bar.child(font_trigger)
                    .child(bold_btn)
                    .child(size_combo)
                    .child(toolbar_divider())
            })
            .child(spacing_h)
            .child(spacing_v)
            .children(reset_gap_btn);
        if let Some(ctx_group) = contextual {
            bar = bar.child(toolbar_divider()).child(ctx_group);
        }
        bar
    }

    fn render_contextual_ribbon_group(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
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

        if let Some(step) = selected_step {
            return Some(self.render_step_ribbon_controls(&step, cx));
        }
        if let Some(line) = selected_line {
            return Some(self.render_line_ribbon_controls(&line, cx));
        }
        if multi_count > 1 {
            return Some(self.render_multi_ribbon_controls(multi_count, cx));
        }
        if let Some(lane) = selected_lane {
            let lid = lane.id;
            return Some(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1_5))
                    .child(
                        div()
                            .text_size(px(TYPE_LABEL.size))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child(format!("Swimlane: {}", lane.name)),
                    )
                    .child(ribbon_chip_btn(
                        "rb-rename-lane",
                        "Rename",
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.begin_inline_lane_edit(&lid, window, cx);
                        }),
                    ))
                    .into_any_element(),
            );
        }

        if let Some(hdr) = self.selected_header() {
            let (label, field_key) = match hdr {
                HeaderSelection::Title => ("Header: Title", "title"),
                HeaderSelection::Code => ("Header: Code", "code"),
            };
            return Some(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1_5))
                    .child(
                        div()
                            .text_size(px(TYPE_LABEL.size))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child(label),
                    )
                    .child(ribbon_chip_btn(
                        "rb-edit-header",
                        "Edit Text",
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.begin_inline_header_edit(field_key, window, cx);
                        }),
                    ))
                    .into_any_element(),
            );
        }

        None
    }
}
