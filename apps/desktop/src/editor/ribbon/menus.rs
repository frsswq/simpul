//! Floating anchored popovers for the top ribbon: Export, Figma-style Font Family & Size
//! pickers, Spacing Presets, Document Callout, and Connector Port Sides.

use flow_core::{
    DocumentStyle, FONT_PRESETS, FONT_SIZE_PRESETS, LayoutSpacing, SPACING_PRESETS, Side,
    TextStylePatch, has_manual_routing, reset_layout_spacing, reset_line_routing, set_document,
    set_document_style, set_layout_spacing, set_line_sides, shows_number,
};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};
use gpui_component::input::Input;
use gpui_component::{Sizable as _, h_flex, v_flex};

use super::{BOLD_BTN_W, FONT_TRIGGER_W, SIZE_BOX_W, SPACING_BOX_W, ribbon_chip_btn};
use crate::editor::icons::{
    ICON_CHECK, ICON_DRAWIO, ICON_EXPORT, ICON_IMAGE, ICON_PDF, ICON_ROTATE_CCW, svg_icon,
};
use crate::editor::state::ToolbarMenu;
use crate::editor::{ExportDrawio, ExportPdf, ExportPng, ExportVsdx, FlowchartEditor};
use crate::theme::{
    ACCENT, ACCENT_FOREGROUND, BORDER, BORDER_SUBTLE, CARD, FOREGROUND, FORMAT_BAR_HEIGHT, HOVER,
    ICON_MD, ICON_SM, MUTED_FOREGROUND, RADIUS_MD, RADIUS_SM, SPACE_0_5, SPACE_1, SPACE_2, SPACE_3,
    TOOLBAR_HEIGHT, TYPE_CONTROL, TYPE_LABEL, field_label, font_features_tabular, shadow_popover,
};

const RIBBON_POPOVER_TOP: f32 = TOOLBAR_HEIGHT + FORMAT_BAR_HEIGHT + 2.0;

impl FlowchartEditor {
    /// Render whichever floating top-ribbon dropdown popover is currently open.
    pub(in crate::editor) fn render_ribbon_menus(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = match self.toolbar_menu() {
            ToolbarMenu::Closed | ToolbarMenu::Library => return None,
            ToolbarMenu::Export => Self::build_export_popover(cx),
            ToolbarMenu::FontFamily => self.build_font_family_popover(cx)?,
            ToolbarMenu::FontSize => self.build_font_size_popover(cx)?,
            ToolbarMenu::SpacingPresets => self.build_spacing_presets_popover(cx),
            ToolbarMenu::DocumentCallout => self.build_document_popover(cx)?,
            ToolbarMenu::ConnectorPorts => self.build_connector_ports_popover(cx)?,
        };

        Some(
            div()
                .id("ribbon-menu-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                        cx.notify();
                    }),
                )
                .child(menu)
                .into_any_element(),
        )
    }

    fn build_export_popover(cx: &mut Context<Self>) -> AnyElement {
        popover_shell("export-menu-popover", 210.0)
            .top(px(TOOLBAR_HEIGHT + 2.0))
            .right(px(SPACE_3))
            .child(export_menu_item(
                "exp-vsdx",
                ICON_EXPORT,
                "Visio",
                ".vsdx",
                cx.listener(|this, _, window, cx| {
                    this.action_export_vsdx(&ExportVsdx, window, cx);
                }),
            ))
            .child(export_menu_item(
                "exp-drawio",
                ICON_DRAWIO,
                "draw.io",
                ".drawio",
                cx.listener(|this, _, window, cx| {
                    this.action_export_drawio(&ExportDrawio, window, cx);
                }),
            ))
            .child(popover_divider())
            .child(export_menu_item(
                "exp-pdf",
                ICON_PDF,
                "PDF Document",
                ".pdf",
                cx.listener(|this, _, window, cx| {
                    this.action_export_pdf(&ExportPdf, window, cx);
                }),
            ))
            .child(export_menu_item(
                "exp-png",
                ICON_IMAGE,
                "PNG Image",
                ".png",
                cx.listener(|this, _, window, cx| {
                    this.action_export_png(&ExportPng, window, cx);
                }),
            ))
            .into_any_element()
    }

    fn build_font_family_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let target = self.current_text_target()?;
        let summary = self.current_text_summary()?;

        let mut panel = popover_shell("font-family-popover", 192.0)
            .top(px(RIBBON_POPOVER_TOP))
            .left(px(SPACE_3));

        for &preset in &FONT_PRESETS {
            let t = target.clone();
            let active = summary.font.as_deref() == Some(preset);
            panel =
                panel.child(
                    h_flex()
                        .id(SharedString::from(format!("pop-font-{preset}")))
                        .w_full()
                        .h(px(28.0))
                        .px(px(SPACE_2))
                        .rounded(px(RADIUS_SM))
                        .items_center()
                        .gap(px(SPACE_2))
                        .bg(rgb(if active { ACCENT } else { CARD }))
                        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                            this.apply_text_patch(
                                &t,
                                TextStylePatch::Font(Some(preset.to_owned())),
                                window,
                                cx,
                            );
                        }))
                        .child(div().w(px(ICON_SM)).flex().items_center().children(
                            active.then(|| svg_icon(ICON_CHECK, ICON_SM, ACCENT_FOREGROUND)),
                        ))
                        .child(
                            div()
                                .font_family(preset)
                                .text_size(px(12.5))
                                .text_color(rgb(if active {
                                    ACCENT_FOREGROUND
                                } else {
                                    FOREGROUND
                                }))
                                .child(preset),
                        ),
                );
        }

        if summary.has_override {
            let t_reset = target;
            panel = panel.child(popover_divider()).child(
                h_flex()
                    .id("pop-font-reset")
                    .w_full()
                    .h(px(28.0))
                    .px(px(SPACE_2))
                    .rounded(px(RADIUS_SM))
                    .items_center()
                    .gap(px(SPACE_2))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                        this.apply_text_patch(&t_reset, TextStylePatch::Reset, window, cx);
                    }))
                    .child(svg_icon(ICON_ROTATE_CCW, ICON_SM, MUTED_FOREGROUND))
                    .child(
                        div()
                            .text_size(px(TYPE_CONTROL.size))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child("Reset Font & Size"),
                    ),
            );
        }

        Some(panel.into_any_element())
    }

    fn build_font_size_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let target = self.current_text_target()?;
        let summary = self.current_text_summary()?;
        let left_x = SPACE_3 + FONT_TRIGGER_W + SPACE_1 + BOLD_BTN_W + SPACE_1;

        let mut panel = popover_shell("font-size-popover", 88.0)
            .top(px(RIBBON_POPOVER_TOP))
            .left(px(left_x));

        for &sz in &FONT_SIZE_PRESETS {
            let t = target.clone();
            let active = summary.size == Some(sz);
            let label: SharedString = sz.to_string().into();
            panel =
                panel.child(
                    h_flex()
                        .id(SharedString::from(format!("pop-sz-{sz}")))
                        .w_full()
                        .h(px(24.0))
                        .px(px(SPACE_2))
                        .rounded(px(RADIUS_SM))
                        .items_center()
                        .gap(px(SPACE_2))
                        .bg(rgb(if active { ACCENT } else { CARD }))
                        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                            this.apply_text_patch(&t, TextStylePatch::Size(Some(sz)), window, cx);
                        }))
                        .child(div().w(px(ICON_SM)).flex().items_center().children(
                            active.then(|| svg_icon(ICON_CHECK, ICON_SM, ACCENT_FOREGROUND)),
                        ))
                        .child(
                            div()
                                .font_features(font_features_tabular())
                                .text_size(px(TYPE_CONTROL.size))
                                .text_color(rgb(if active {
                                    ACCENT_FOREGROUND
                                } else {
                                    FOREGROUND
                                }))
                                .child(label),
                        ),
                );
        }

        Some(panel.into_any_element())
    }

    fn build_spacing_presets_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let spacing = self.flow().spacing;
        let cur_h = spacing.effective_horizontal();
        let cur_v = spacing.effective_vertical();
        let left_x =
            SPACE_3 + FONT_TRIGGER_W + SPACE_1 + BOLD_BTN_W + SPACE_1 + SIZE_BOX_W + SPACE_1 + 13.0;

        let mut panel = popover_shell("spacing-presets-popover", 196.0)
            .top(px(RIBBON_POPOVER_TOP))
            .left(px(left_x))
            .child(
                div()
                    .px(px(SPACE_2))
                    .py(px(SPACE_0_5))
                    .child(field_label("Margin & Gap Spacing")),
            );

        for &(name, h, v) in &SPACING_PRESETS {
            let active = cur_h == h && cur_v == v;
            panel = panel.child(
                h_flex()
                    .id(SharedString::from(format!("pop-sp-{name}")))
                    .w_full()
                    .h(px(28.0))
                    .px(px(SPACE_2))
                    .rounded(px(RADIUS_SM))
                    .items_center()
                    .justify_between()
                    .bg(rgb(if active { ACCENT } else { CARD }))
                    .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                        this.apply_edit_and_sync(
                            |f| {
                                set_layout_spacing(
                                    f,
                                    LayoutSpacing {
                                        horizontal: Some(h),
                                        vertical: Some(v),
                                    },
                                )
                            },
                            window,
                            cx,
                        );
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(SPACE_2))
                            .child(div().w(px(ICON_SM)).flex().items_center().children(
                                active.then(|| svg_icon(ICON_CHECK, ICON_SM, ACCENT_FOREGROUND)),
                            ))
                            .child(
                                div()
                                    .text_size(px(TYPE_CONTROL.size))
                                    .text_color(rgb(if active {
                                        ACCENT_FOREGROUND
                                    } else {
                                        FOREGROUND
                                    }))
                                    .child(name),
                            ),
                    )
                    .child(
                        div()
                            .font_features(font_features_tabular())
                            .text_size(px(TYPE_LABEL.size))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child(format!("{h} x {v}")),
                    ),
            );
        }

        if !spacing.is_default() {
            panel = panel.child(popover_divider()).child(
                h_flex()
                    .id("pop-sp-reset")
                    .w_full()
                    .h(px(28.0))
                    .px(px(SPACE_2))
                    .rounded(px(RADIUS_SM))
                    .items_center()
                    .gap(px(SPACE_2))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                        this.apply_edit_and_sync(reset_layout_spacing, window, cx);
                    }))
                    .child(svg_icon(ICON_ROTATE_CCW, ICON_SM, MUTED_FOREGROUND))
                    .child(
                        div()
                            .text_size(px(TYPE_CONTROL.size))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child("Reset Spacing"),
                    ),
            );
        }

        panel.into_any_element()
    }

    fn build_document_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let step_id = self.single_selected_step_id()?;
        let step = self.flow().steps.iter().find(|s| s.id == step_id)?.clone();
        if !step.kind.allows_document() {
            return None;
        }
        let has_number = shows_number(&step);
        let left_x = SPACE_3
            + FONT_TRIGGER_W
            + SPACE_1
            + BOLD_BTN_W
            + SPACE_1
            + SIZE_BOX_W
            + 18.0
            + SPACING_BOX_W * 2.0
            + 30.0
            + 18.0
            + 112.0
            + 42.0
            + if has_number { 48.0 } else { 0.0 };

        let mut panel = popover_shell("doc-callout-popover", 244.0)
            .top(px(RIBBON_POPOVER_TOP))
            .left(px(left_x))
            .p(px(SPACE_2))
            .gap(px(SPACE_2))
            .child(field_label("Document Callout"))
            .child(Input::new(&self.step_doc_input).small());

        if step.document.is_some() {
            let cur_style = step.document_style;
            let sid_single = step_id.clone();
            let sid_multi = step_id.clone();
            let sid_clear = step_id;
            panel = panel
                .child(
                    h_flex()
                        .w_full()
                        .gap(px(SPACE_1))
                        .child(div().flex_1().child(ribbon_chip_btn(
                            "pop-doc-single",
                            "Single",
                            cur_style == DocumentStyle::Single,
                            cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(
                                    |f| set_document_style(f, &sid_single, DocumentStyle::Single),
                                    window,
                                    cx,
                                );
                            }),
                        )))
                        .child(div().flex_1().child(ribbon_chip_btn(
                            "pop-doc-multi",
                            "Multiple",
                            cur_style == DocumentStyle::Multiple,
                            cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(
                                    |f| set_document_style(f, &sid_multi, DocumentStyle::Multiple),
                                    window,
                                    cx,
                                );
                            }),
                        ))),
                )
                .child(ribbon_chip_btn(
                    "pop-doc-clear",
                    "Remove Document",
                    false,
                    cx.listener(move |this, _, window, cx| {
                        this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                        this.apply_edit_and_sync(|f| set_document(f, &sid_clear, None), window, cx);
                    }),
                ));
        }

        Some(panel.into_any_element())
    }

    fn build_connector_ports_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line_id = self.single_selected_line_id()?;
        let line = self.flow().lines.iter().find(|l| l.id == line_id)?.clone();
        let from_side = line.from.side;
        let to_side = line.to.side;
        let side_choices: [(Option<Side>, &'static str); 5] = [
            (None, "Auto"),
            (Some(Side::Top), "T"),
            (Some(Side::Right), "R"),
            (Some(Side::Bottom), "B"),
            (Some(Side::Left), "L"),
        ];
        let left_x = SPACE_3
            + FONT_TRIGGER_W
            + SPACE_1
            + BOLD_BTN_W
            + SPACE_1
            + SIZE_BOX_W
            + 18.0
            + SPACING_BOX_W * 2.0
            + 30.0
            + 18.0
            + 138.0;

        let mut panel = popover_shell("connector-ports-popover", 228.0)
            .top(px(RIBBON_POPOVER_TOP))
            .left(px(left_x))
            .p(px(SPACE_2))
            .gap(px(SPACE_2))
            .child(field_label("Start Side"))
            .child(
                h_flex()
                    .w_full()
                    .gap(px(SPACE_1))
                    .children(side_choices.into_iter().map(|(choice, text)| {
                        let lid = line_id.clone();
                        div().flex_1().child(ribbon_chip_btn(
                            SharedString::from(format!("pop-from-{text}")),
                            text,
                            from_side == choice,
                            cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(
                                    |f| set_line_sides(f, &lid, choice, to_side),
                                    window,
                                    cx,
                                );
                            }),
                        ))
                    })),
            )
            .child(field_label("End Side"))
            .child(
                h_flex()
                    .w_full()
                    .gap(px(SPACE_1))
                    .children(side_choices.into_iter().map(|(choice, text)| {
                        let lid = line_id.clone();
                        div().flex_1().child(ribbon_chip_btn(
                            SharedString::from(format!("pop-to-{text}")),
                            text,
                            to_side == choice,
                            cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(
                                    |f| set_line_sides(f, &lid, from_side, choice),
                                    window,
                                    cx,
                                );
                            }),
                        ))
                    })),
            );

        if has_manual_routing(&line) {
            let lid_rst = line_id;
            panel = panel.child(popover_divider()).child(ribbon_chip_btn(
                "pop-ports-reset",
                "Reset Routing & Sides",
                false,
                cx.listener(move |this, _, window, cx| {
                    this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                    this.apply_edit_and_sync(|f| reset_line_routing(f, &lid_rst), window, cx);
                }),
            ));
        }

        Some(panel.into_any_element())
    }
}

fn popover_shell(id: &'static str, width: f32) -> gpui::Stateful<gpui::Div> {
    v_flex()
        .id(id)
        .absolute()
        .w(px(width))
        .p(px(SPACE_1))
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(RADIUS_MD))
        .shadow(shadow_popover())
        .gap(px(SPACE_0_5))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
}

fn popover_divider() -> impl IntoElement {
    div()
        .w_full()
        .h(px(1.0))
        .my(px(SPACE_1))
        .bg(rgb(BORDER_SUBTLE))
}

fn export_menu_item(
    id: &'static str,
    icon_data: &'static str,
    label: &'static str,
    ext: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .w_full()
        .h(px(30.0))
        .px(px(SPACE_2))
        .rounded(px(RADIUS_SM))
        .items_center()
        .justify_between()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)))
        .on_click(on_click)
        .child(
            h_flex()
                .items_center()
                .gap(px(SPACE_2))
                .child(svg_icon(icon_data, ICON_MD, FOREGROUND))
                .child(
                    div()
                        .text_size(px(TYPE_CONTROL.size))
                        .line_height(px(TYPE_CONTROL.line_height))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rgb(FOREGROUND))
                        .child(label),
                ),
        )
        .child(
            div()
                .text_size(px(TYPE_LABEL.size))
                .line_height(px(TYPE_LABEL.line_height))
                .text_color(rgb(MUTED_FOREGROUND))
                .child(ext),
        )
}
