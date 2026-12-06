//! Row 2 of the top ribbon: Figma-style Font Family/Size/Bold controls, Horizontal & Vertical
//! Margin/Spacing inputs, and contextual Shape, Connector, Multi-select, and Swimlane actions.

use flow_core::{
    Side, StepKind, TextStylePatch, has_manual_routing, reset_line_routing, set_label,
    shows_number, toggle_step_number, update_step_kind, update_steps_kind,
};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb, svg,
};
use gpui_component::input::Input;
use gpui_component::tooltip::Tooltip;
use gpui_component::{Sizable as _, h_flex};

use super::{
    BOLD_BTN_W, FONT_TRIGGER_W, RIBBON_CTRL_H, SIZE_BOX_W, SPACING_BOX_W, ribbon_chip_btn,
    summarize_text_format,
};
use crate::editor::icons::{
    ICON_CHEVRON_DOWN, ICON_DOCUMENT, ICON_ROTATE_CCW, ICON_SPACING_H, ICON_SPACING_V,
    shape_icon_svg, svg_icon,
};
use crate::editor::state::ToolbarMenu;
use crate::editor::{FlowchartEditor, SelectAll};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    DISABLED_FOREGROUND, FOREGROUND, FORMAT_BAR_HEIGHT, HOVER, ICON_SM, MUTED_FOREGROUND,
    RADIUS_SM, RADIUS_XS, SPACE_0_5, SPACE_1, SPACE_1_5, SPACE_2, SPACE_3, TYPE_LABEL,
    TYPE_RIBBON_ITEM, font_features_tabular, toolbar_divider,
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
        let spacing_menu_open = active_menu == ToolbarMenu::SpacingPresets;

        // 1. Figma-style Font Family dropdown trigger
        let mut font_trigger = h_flex()
            .id("rb-font-family")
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
            .tooltip(move |window, cx| {
                Tooltip::new(if has_target {
                    "Font Family"
                } else {
                    "Select shapes, connectors, or a swimlane to change font"
                })
                .build(window, cx)
            })
            .child(
                div()
                    .flex_1()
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.update_chrome(|chrome| {
                        chrome.toolbar_menu.toggle(ToolbarMenu::FontFamily);
                    });
                    cx.notify();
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

        // 3. Figma-style Font Size editable combobox + dropdown chevron
        let mut size_chevron = div()
            .id("rb-font-size-menu")
            .w(px(18.0))
            .h_full()
            .border_l_1()
            .border_color(rgb(BORDER_SUBTLE))
            .flex()
            .items_center()
            .justify_center()
            .tooltip(|window, cx| Tooltip::new("Font Size Presets").build(window, cx))
            .child(svg_icon(
                ICON_CHEVRON_DOWN,
                11.0,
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
                .pl(px(SPACE_1))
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
                .pl(px(SPACE_2))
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

        // 4. Figma Auto Layout-style Horizontal & Vertical Margin Spacing controls
        let spacing_h = h_flex()
            .id("rb-spacing-h")
            .w(px(SPACING_BOX_W))
            .h(px(RIBBON_CTRL_H))
            .pl(px(SPACE_1_5))
            .pr(px(SPACE_0_5))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(CARD))
            .items_center()
            .gap(px(SPACE_0_5))
            .tooltip(|window, cx| {
                Tooltip::new("Horizontal Spacing & Margin (px, 32-200)").build(window, cx)
            })
            .child(svg_icon(ICON_SPACING_H, ICON_SM, MUTED_FOREGROUND))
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
            .border_color(rgb(BORDER))
            .bg(rgb(CARD))
            .items_center()
            .gap(px(SPACE_0_5))
            .tooltip(|window, cx| {
                Tooltip::new("Vertical Spacing & Margin (px, 24-160)").build(window, cx)
            })
            .child(svg_icon(ICON_SPACING_V, ICON_SM, MUTED_FOREGROUND))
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

        let spacing_presets_btn = div()
            .id("rb-spacing-presets")
            .w(px(22.0))
            .h(px(RIBBON_CTRL_H))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(rgb(if spacing_menu_open {
                ACCENT_BORDER
            } else {
                BORDER
            }))
            .bg(rgb(if spacing_menu_open { ACCENT } else { CARD }))
            .hover(move |s| s.bg(rgb(if spacing_menu_open { ACCENT } else { HOVER })))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .tooltip(|window, cx| Tooltip::new("Spacing Presets & Reset").build(window, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                this.update_chrome(|chrome| {
                    chrome.toolbar_menu.toggle(ToolbarMenu::SpacingPresets);
                });
                cx.notify();
            }))
            .child(svg_icon(ICON_CHEVRON_DOWN, 11.0, MUTED_FOREGROUND));

        let contextual = self.render_contextual_ribbon_group(cx);

        h_flex()
            .w_full()
            .h(px(FORMAT_BAR_HEIGHT))
            .px(px(SPACE_3))
            .items_center()
            .gap(px(SPACE_1))
            .bg(rgb(CARD))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(font_trigger)
            .child(bold_btn)
            .child(size_combo)
            .child(toolbar_divider())
            .child(spacing_h)
            .child(spacing_v)
            .child(spacing_presets_btn)
            .child(toolbar_divider())
            .child(contextual)
    }

    fn render_contextual_ribbon_group(&self, cx: &mut Context<Self>) -> AnyElement {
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
            return self.render_step_ribbon_controls(&step, cx);
        }
        if let Some(line) = selected_line {
            return self.render_line_ribbon_controls(&line, cx);
        }
        if multi_count > 1 {
            return self.render_multi_ribbon_controls(multi_count, cx);
        }
        if let Some(lane) = selected_lane {
            let lid = lane.id;
            return h_flex()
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
                .into_any_element();
        }

        h_flex()
            .items_center()
            .child(ribbon_chip_btn(
                "rb-select-all",
                "Select All",
                false,
                cx.listener(|this, _, window, cx| {
                    this.action_select_all(&SelectAll, window, cx);
                }),
            ))
            .into_any_element()
    }

    fn render_step_ribbon_controls(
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
            let toggle_sid = step_id;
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
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.update_chrome(|chrome| {
                            chrome.toolbar_menu.toggle(ToolbarMenu::DocumentCallout);
                        });
                        cx.notify();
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
        }
        row.into_any_element()
    }

    fn render_line_ribbon_controls(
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

    fn render_multi_ribbon_controls(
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
