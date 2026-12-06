//! Unified 44 px top icon toolbar and floating multi-format Export menu.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, img, px, rgb,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::icons::{
    ICON_CHEVRON_DOWN, ICON_COMPACT, ICON_DRAWIO, ICON_EXPORT, ICON_GRID, ICON_IMAGE, ICON_LIBRARY,
    ICON_NEW, ICON_NUMBER, ICON_OPEN, ICON_PDF, ICON_REDO, ICON_SAVE, ICON_SEARCH, ICON_SLIDERS,
    ICON_TEXT, ICON_TRASH, ICON_UNDO, app_icon_image, svg_icon,
};
use super::state::ToolbarMenu;
use super::{
    CompactGrid, DeleteSelected, EditSelectedStep, ExportDrawio, ExportPdf, ExportPng, ExportVsdx,
    FlowchartEditor, NewFlow, OpenCommandPalette, OpenFlow, Redo, RenumberSteps, SaveFlow,
    ToggleLibrary, Undo,
};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    DISABLED_FOREGROUND, FOREGROUND, HOVER, ICON_APP, ICON_MD, ICON_SM, MUTED_FOREGROUND, PRIMARY,
    PRIMARY_FOREGROUND, PRIMARY_HOVER, RADIUS_MD, RADIUS_SM, SPACE_0_5, SPACE_1, SPACE_1_5,
    SPACE_2, SPACE_2_5, SPACE_3, TOOLBAR_BTN_SIZE, TOOLBAR_HEIGHT, TYPE_CONTROL, TYPE_LABEL,
    shadow_popover, toolbar_divider,
};

impl FlowchartEditor {
    /// Render the single-row 44 px unified icon toolbar.
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let can_undo = self.history.can_undo();
        let can_redo = self.history.can_redo();
        let has_selection = !self.selection.is_empty()
            || (self.selected_lane.is_some() && self.flow().lanes.len() > 1);
        let has_step_sel = self.single_selected_step_id().is_some()
            || self.selected_lane.is_some()
            || self.single_selected_line_id().is_some();
        let export_open = self.toolbar_menu() == ToolbarMenu::Export;
        let library_open = self.toolbar_menu() == ToolbarMenu::Library;
        let palette_open = self.is_command_palette_open();

        h_flex()
            .w_full()
            .h(px(TOOLBAR_HEIGHT))
            .px(px(SPACE_3))
            .items_center()
            .justify_between()
            .bg(rgb(BACKGROUND))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1))
                    .child(
                        div()
                            .id("toolbar-app-icon")
                            .h(px(TOOLBAR_BTN_SIZE))
                            .pr(px(SPACE_1_5))
                            .flex()
                            .items_center()
                            .tooltip(|window, cx| Tooltip::new("Simpul").build(window, cx))
                            .child(img(app_icon_image()).size(px(ICON_APP)).flex_shrink_0()),
                    )
                    .child(toolbar_divider())
                    .child(toolbar_icon_btn(
                        "tb-new",
                        ICON_NEW,
                        "New Flowchart (Ctrl+N)",
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_new(&NewFlow, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-open",
                        ICON_OPEN,
                        "Open Flowchart (Ctrl+O)",
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_open(&OpenFlow, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-save",
                        ICON_SAVE,
                        "Save (Ctrl+S)",
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_save_json(&SaveFlow, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-library",
                        ICON_LIBRARY,
                        "Draft Library (Auto-Saved Flowcharts)",
                        true,
                        library_open,
                        cx.listener(|this, _, window, cx| {
                            this.action_toggle_library(&ToggleLibrary, window, cx);
                        }),
                    ))
                    .child(toolbar_divider())
                    .child(toolbar_icon_btn(
                        "tb-undo",
                        ICON_UNDO,
                        "Undo (Ctrl+Z)",
                        can_undo,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_undo(&Undo, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-redo",
                        ICON_REDO,
                        "Redo (Ctrl+Y)",
                        can_redo,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_redo(&Redo, window, cx);
                        }),
                    ))
                    .child(toolbar_divider())
                    .child(toolbar_icon_btn(
                        "tb-edit-text",
                        ICON_TEXT,
                        "Edit Text (F2)",
                        has_step_sel,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_edit_selected(&EditSelectedStep, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-delete",
                        ICON_TRASH,
                        "Delete Selected (Delete)",
                        has_selection,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_delete(&DeleteSelected, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-renumber",
                        ICON_NUMBER,
                        "Number Shapes",
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_renumber(&RenumberSteps, window, cx);
                        }),
                    ))
                    .child(toolbar_divider())
                    .child(toolbar_icon_btn(
                        "tb-grid",
                        ICON_GRID,
                        "Toggle Alignment Guides",
                        true,
                        self.show_grid(),
                        cx.listener(|this, _, _, cx| {
                            this.update_chrome(|chrome| {
                                chrome.show_grid = !chrome.show_grid;
                            });
                            cx.notify();
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-compact",
                        ICON_COMPACT,
                        "Compact Grid (Remove Empty Columns & Rows)",
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_compact_grid(&CompactGrid, window, cx);
                        }),
                    )),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1_5))
                    .child(toolbar_icon_btn(
                        "tb-command-palette",
                        ICON_SEARCH,
                        "Command Palette (Ctrl+K)",
                        true,
                        palette_open,
                        cx.listener(|this, _, window, cx| {
                            this.action_toggle_command_palette(&OpenCommandPalette, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-properties",
                        ICON_SLIDERS,
                        "Toggle Properties",
                        true,
                        self.properties_pane().is_expanded(),
                        cx.listener(|this, _, _, cx| {
                            this.update_chrome(|chrome| chrome.properties_pane.toggle());
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .id("tb-export-menu")
                            .h(px(TOOLBAR_BTN_SIZE))
                            .px(px(SPACE_2_5))
                            .rounded(px(RADIUS_SM))
                            .bg(rgb(if export_open { PRIMARY_HOVER } else { PRIMARY }))
                            .hover(|s| s.bg(rgb(PRIMARY_HOVER)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_1_5))
                            .tooltip(|window, cx| {
                                Tooltip::new("Export to Visio, draw.io, PDF, or PNG")
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update_chrome(|chrome| chrome.toolbar_menu.toggle_export());
                                cx.notify();
                            }))
                            .child(svg_icon(ICON_EXPORT, ICON_SM, PRIMARY_FOREGROUND))
                            .child(
                                div()
                                    .text_size(px(TYPE_CONTROL.size))
                                    .line_height(px(TYPE_CONTROL.line_height))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(PRIMARY_FOREGROUND))
                                    .child("Export"),
                            )
                            .child(svg_icon(ICON_CHEVRON_DOWN, ICON_SM, PRIMARY_FOREGROUND)),
                    ),
            )
    }

    /// Render the floating multi-format Export dropdown menu when open.
    pub(super) fn render_export_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toolbar_menu() != ToolbarMenu::Export {
            return None;
        }

        let menu = v_flex()
            .id("export-menu-popover")
            .absolute()
            .top(px(TOOLBAR_HEIGHT + 2.0))
            .right(px(SPACE_3))
            .w(px(210.0))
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
            .child(
                div()
                    .w_full()
                    .h(px(1.0))
                    .my(px(SPACE_1))
                    .bg(rgb(BORDER_SUBTLE)),
            )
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
            ));

        Some(
            div()
                .id("export-menu-backdrop")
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
}

fn toolbar_icon_btn(
    id: &'static str,
    icon_data: &'static str,
    tooltip: &'static str,
    enabled: bool,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let fg = if !enabled {
        DISABLED_FOREGROUND
    } else if active {
        ACCENT_FOREGROUND
    } else {
        FOREGROUND
    };
    let mut base = div()
        .id(id)
        .w(px(TOOLBAR_BTN_SIZE))
        .h(px(TOOLBAR_BTN_SIZE))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(rgb(if active { ACCENT_BORDER } else { BACKGROUND }))
        .bg(rgb(if active { ACCENT } else { BACKGROUND }))
        .flex()
        .items_center()
        .justify_center()
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .child(svg_icon(icon_data, ICON_MD, fg));

    if enabled {
        base = base
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
            .on_click(on_click);
    }
    base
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
