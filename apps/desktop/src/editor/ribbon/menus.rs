//! Floating anchored popovers for the top ribbon: Export, Font Family & Size
//! pickers, Document Callout, and Connector Port Sides.

use std::sync::OnceLock;

use flow_core::{
    DocumentStyle, FONT_PRESETS, FONT_SIZE_PRESETS, Side, TextStylePatch, has_manual_routing,
    reset_line_routing, set_document, set_document_style, set_line_anchors, set_line_sides,
    shows_number,
};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, rgb,
};
use gpui_component::input::{Input, InputEvent, InputState, Textarea};
use gpui_component::{Sizable as _, h_flex, v_flex};
use simpul_kernel::Slot;

use super::{BOLD_BTN_W, FONT_TRIGGER_W, SIZE_BOX_W, SPACING_BOX_W, ribbon_chip_btn};
use crate::editor::icons::{
    ICON_CHECK, ICON_DRAWIO, ICON_EXPORT, ICON_IMAGE, ICON_PDF, ICON_ROTATE_CCW, ICON_SEARCH,
    svg_icon,
};
use crate::editor::state::ToolbarMenu;
use crate::editor::{ExportDrawio, ExportPdf, ExportPng, ExportSvg, ExportVsdx, FlowchartEditor};
use crate::theme::{
    ACCENT, ACCENT_FOREGROUND, BORDER, BORDER_SUBTLE, CARD, FOREGROUND, FORMAT_BAR_HEIGHT, HOVER,
    ICON_MD, ICON_SM, MUTED_FOREGROUND, RADIUS_MD, RADIUS_SM, SPACE_0_5, SPACE_1, SPACE_2, SPACE_3,
    TOOLBAR_HEIGHT, TYPE_CONTROL, TYPE_LABEL, field_label, font_features_tabular, shadow_popover,
};

const RIBBON_POPOVER_TOP: f32 = TOOLBAR_HEIGHT + FORMAT_BAR_HEIGHT + 2.0;

/// Process-wide cache of deduplicated, alphabetically sorted installed system font family names.
static INSTALLED_FONTS: OnceLock<Vec<SharedString>> = OnceLock::new();

/// Per-window decoupled font picker search state stored in `FlowchartEditor::slots`.
static FONT_PICKER_SLOT: Slot<FontPickerState> = Slot::new();

struct FontPickerState {
    search_input: Entity<InputState>,
    query: String,
    _subscription: Subscription,
}

/// Filter internal dot-prefixed macOS system names, deduplicate case-insensitively, and sort
/// alphabetically (falling back to `FONT_PRESETS` if no system fonts are reported).
pub(in crate::editor) fn normalize_installed_fonts(raw: Vec<String>) -> Vec<SharedString> {
    let mut cleaned: Vec<String> = raw
        .into_iter()
        .map(|name| {
            name.chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .filter(|name| !name.is_empty() && !name.starts_with('.'))
        .collect();
    if cleaned.is_empty() {
        cleaned.extend(FONT_PRESETS.iter().map(|&preset| preset.to_owned()));
    }
    cleaned.sort_by(|a, b| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then_with(|| a.cmp(b))
    });
    cleaned.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    cleaned.into_iter().map(SharedString::from).collect()
}

fn cached_installed_fonts(cx: &Context<FlowchartEditor>) -> &'static [SharedString] {
    INSTALLED_FONTS
        .get_or_init(|| normalize_installed_fonts(cx.text_system().all_font_names()))
        .as_slice()
}

fn filter_fonts<'a>(fonts: &'a [SharedString], query: &str) -> Vec<&'a SharedString> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return fonts.iter().collect();
    }
    fonts
        .iter()
        .filter(|font| font.to_ascii_lowercase().contains(&needle))
        .collect()
}

impl FlowchartEditor {
    /// Initialize per-window font picker search input and state slot without growing `FlowchartEditor`.
    pub(in crate::editor) fn init_font_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search fonts..."));
        let sub = cx.subscribe_in(
            &search_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if this.toolbar_menu() != ToolbarMenu::FontFamily {
                    return;
                }
                match event {
                    InputEvent::Change => {
                        let next_query = state.read(cx).value().to_string();
                        if let Some(picker) = this.slots.get_mut(&FONT_PICKER_SLOT) {
                            picker.query = next_query;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        if let Some(target) = this.current_text_target() {
                            let query = this
                                .slots
                                .get(&FONT_PICKER_SLOT)
                                .map_or_else(String::new, |p| p.query.clone());
                            let fonts = cached_installed_fonts(cx);
                            if let Some(first) = filter_fonts(fonts, &query).first() {
                                let chosen = first.to_string();
                                this.close_ribbon_menu(window, cx);
                                this.apply_text_patch(
                                    &target,
                                    TextStylePatch::Font(Some(chosen)),
                                    window,
                                    cx,
                                );
                            }
                        }
                    }
                    _ => {}
                }
            },
        );
        self.slots.insert(
            &FONT_PICKER_SLOT,
            FontPickerState {
                search_input,
                query: String::new(),
                _subscription: sub,
            },
        );
    }

    pub(in crate::editor) fn toggle_font_family_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opening = self.toolbar_menu() != ToolbarMenu::FontFamily;
        if opening {
            let _ = cached_installed_fonts(cx);
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::FontFamily);
            let input = self.slots.get_mut(&FONT_PICKER_SLOT).map(|picker| {
                picker.query.clear();
                picker.search_input.clone()
            });
            if let Some(search_input) = input {
                search_input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                    state.focus(window, cx);
                });
            }
            cx.notify();
        } else {
            self.close_ribbon_menu(window, cx);
        }
    }

    pub(super) fn close_ribbon_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        if let Some(picker) = self.slots.get_mut(&FONT_PICKER_SLOT) {
            picker.query.clear();
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Render whichever floating top-ribbon dropdown popover is currently open.
    pub(in crate::editor) fn render_ribbon_menus(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = match self.toolbar_menu() {
            ToolbarMenu::Closed => return None,
            ToolbarMenu::Export => Self::build_export_popover(cx),
            ToolbarMenu::FontFamily => self.build_font_family_popover(cx)?,
            ToolbarMenu::FontSize => self.build_font_size_popover(cx)?,
            ToolbarMenu::DocumentCallout => self.build_document_popover(cx)?,
            ToolbarMenu::ConnectorPorts => self.build_connector_ports_popover(cx)?,
        };

        Some(
            div()
                .id("ribbon-menu-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.close_ribbon_menu(window, cx);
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
                "exp-svg",
                ICON_IMAGE,
                "SVG Vector",
                ".svg",
                cx.listener(|this, _, window, cx| {
                    this.action_export_svg(&ExportSvg, window, cx);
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
        let picker = self.slots.get(&FONT_PICKER_SLOT)?;
        let search_input = picker.search_input.clone();
        let fonts = cached_installed_fonts(cx);
        let filtered = filter_fonts(fonts, &picker.query);

        let mut list = v_flex()
            .id("font-family-list")
            .w_full()
            .max_h(px(280.0))
            .overflow_y_scroll();

        if filtered.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .px(px(SPACE_2))
                    .py(px(SPACE_2))
                    .text_size(px(TYPE_CONTROL.size))
                    .text_color(rgb(MUTED_FOREGROUND))
                    .child("No matching fonts"),
            );
        } else {
            for (idx, font) in filtered.into_iter().enumerate() {
                let t = target.clone();
                let font_label = font.clone();
                let font_value = font.to_string();
                let active = summary
                    .font
                    .as_deref()
                    .is_some_and(|cur| cur.eq_ignore_ascii_case(font.as_ref()));
                list = list.child(
                    h_flex()
                        .id(("pop-font", idx))
                        .w_full()
                        .h(px(26.0))
                        .flex_shrink_0()
                        .px(px(SPACE_2))
                        .rounded(px(RADIUS_SM))
                        .items_center()
                        .gap(px(SPACE_2))
                        .bg(rgb(if active { ACCENT } else { CARD }))
                        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_ribbon_menu(window, cx);
                            this.apply_text_patch(
                                &t,
                                TextStylePatch::Font(Some(font_value.clone())),
                                window,
                                cx,
                            );
                        }))
                        .child(
                            div()
                                .w(px(ICON_SM))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .children(
                                    active
                                        .then(|| svg_icon(ICON_CHECK, ICON_SM, ACCENT_FOREGROUND)),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(TYPE_CONTROL.size))
                                .text_color(rgb(if active {
                                    ACCENT_FOREGROUND
                                } else {
                                    FOREGROUND
                                }))
                                .child(font_label),
                        ),
                );
            }
        }

        let search_row = h_flex()
            .w_full()
            .px(px(SPACE_2))
            .py(px(SPACE_1))
            .gap(px(SPACE_1))
            .items_center()
            .border_b_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(svg_icon(ICON_SEARCH, ICON_SM, MUTED_FOREGROUND))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(Input::new(&search_input).appearance(false).xsmall()),
            );

        let mut panel = popover_shell("font-family-popover", 240.0)
            .top(px(RIBBON_POPOVER_TOP))
            .left(px(SPACE_3))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_ribbon_menu(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(search_row)
            .child(list);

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
                        this.close_ribbon_menu(window, cx);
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

        let mut panel = popover_shell("font-size-popover", 70.0)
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

    fn build_document_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let step_id = self.single_selected_step_id()?;
        let step = self.flow().steps.iter().find(|s| s.id == step_id)?.clone();
        if !step.kind.allows_document() {
            return None;
        }
        let has_number = shows_number(&step);
        let spacing_reset_w = self.spacing_reset_btn_width();
        let popover_w = 280.0_f32;
        let raw_left_x = SPACE_3
            + FONT_TRIGGER_W
            + SPACE_1
            + BOLD_BTN_W
            + SPACE_1
            + SIZE_BOX_W
            + 18.0
            + SPACING_BOX_W * 2.0
            + SPACE_1
            + spacing_reset_w
            + 18.0
            + 112.0
            + 42.0
            + if has_number { 48.0 } else { 0.0 };
        let left_x = self.clamp_ribbon_popover_left(raw_left_x, popover_w);

        let mut panel = popover_shell("doc-callout-popover", popover_w)
            .top(px(RIBBON_POPOVER_TOP))
            .left(px(left_x))
            .p(px(SPACE_2))
            .gap(px(SPACE_2))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_ribbon_menu(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(field_label("Document Callout"))
            .child(Textarea::new(&self.step_doc_input).small().h(px(112.0)));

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
        let flow = self.flow();
        let line = flow.lines.iter().find(|l| l.id == line_id)?.clone();
        let from_side = line.from.side;
        let to_side = line.to.side;
        let from_anchor = line.from.anchor;
        let to_anchor = line.to.anchor;
        let from_multi = flow
            .steps
            .iter()
            .find(|s| s.id == line.from.step)
            .is_some_and(flow_core::Step::is_multi_row);
        let to_multi = flow
            .steps
            .iter()
            .find(|s| s.id == line.to.step)
            .is_some_and(flow_core::Step::is_multi_row);
        let side_choices: [(Option<Side>, &'static str); 5] = [
            (None, "Auto"),
            (Some(Side::Top), "T"),
            (Some(Side::Right), "R"),
            (Some(Side::Bottom), "B"),
            (Some(Side::Left), "L"),
        ];
        let anchor_choices: [(Option<u16>, &'static str); 4] = [
            (None, "Auto"),
            (Some(250), "Top"),
            (Some(500), "Mid"),
            (Some(750), "Bot"),
        ];
        let spacing_reset_w = self.spacing_reset_btn_width();
        let popover_w = 228.0_f32;
        let raw_left_x = SPACE_3
            + FONT_TRIGGER_W
            + SPACE_1
            + BOLD_BTN_W
            + SPACE_1
            + SIZE_BOX_W
            + 18.0
            + SPACING_BOX_W * 2.0
            + SPACE_1
            + spacing_reset_w
            + 18.0
            + 138.0;
        let left_x = self.clamp_ribbon_popover_left(raw_left_x, popover_w);

        let mut panel = popover_shell("connector-ports-popover", popover_w)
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

        if from_multi {
            panel = panel.child(field_label("Start Glue Position")).child(
                h_flex()
                    .w_full()
                    .gap(px(SPACE_1))
                    .children(anchor_choices.into_iter().map(|(choice, text)| {
                        let lid = line_id.clone();
                        div().flex_1().child(ribbon_chip_btn(
                            SharedString::from(format!("pop-from-anc-{text}")),
                            text,
                            from_anchor == choice,
                            cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(
                                    |f| set_line_anchors(f, &lid, choice, to_anchor),
                                    window,
                                    cx,
                                );
                            }),
                        ))
                    })),
            );
        }
        if to_multi {
            panel = panel.child(field_label("End Glue Position")).child(
                h_flex()
                    .w_full()
                    .gap(px(SPACE_1))
                    .children(anchor_choices.into_iter().map(|(choice, text)| {
                        let lid = line_id.clone();
                        div().flex_1().child(ribbon_chip_btn(
                            SharedString::from(format!("pop-to-anc-{text}")),
                            text,
                            to_anchor == choice,
                            cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(
                                    |f| set_line_anchors(f, &lid, from_anchor, choice),
                                    window,
                                    cx,
                                );
                            }),
                        ))
                    })),
            );
        }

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

    fn clamp_ribbon_popover_left(&self, preferred_x: f32, popover_width: f32) -> f32 {
        let right_edge = f32::from(self.canvas_bounds.right());
        if right_edge > popover_width + 24.0 {
            preferred_x.clamp(SPACE_2, (right_edge - popover_width - SPACE_3).max(SPACE_2))
        } else {
            preferred_x.max(SPACE_2)
        }
    }

    fn spacing_reset_btn_width(&self) -> f32 {
        let scoped_col = self.selected_spacing_column();
        let col_override = scoped_col.is_some_and(|c| self.flow().spacing.has_col_gap_override(c));
        let outer_margin_override =
            scoped_col.is_none() && self.flow().spacing.has_outer_margin_override();
        let row_override = self
            .selected_spacing_row()
            .is_some_and(|(lid, t)| self.flow().spacing.has_row_gap_override(&lid, t));
        if col_override || row_override || outer_margin_override {
            24.0 + SPACE_1
        } else {
            0.0
        }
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
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation())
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
