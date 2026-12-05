//! Visio-inspired title/quick-access bar, tabbed ribbon strip, and elevated command card.

use flow_core::{StepKind, add_lane};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb,
    svg,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::icons::{
    ICON_DRAWIO, ICON_EXPORT, ICON_FIT, ICON_GRID, ICON_LANE, ICON_MINIMAP, ICON_NEW, ICON_NUMBER,
    ICON_OPEN, ICON_POINTER, ICON_REDO, ICON_RULER, ICON_SAVE, ICON_SHAPES, ICON_SLIDERS,
    ICON_TEXT, ICON_TRASH, ICON_UNDO, ICON_ZOOM_IN, ICON_ZOOM_OUT, shape_icon_svg, brand_logo_bytes,
    svg_icon,
};
use super::state::RibbonTab;
use super::{
    DeleteSelected, EditSelectedStep, ExportDrawio, ExportVsdx, FlowchartEditor, NewFlow, OpenFlow,
    Redo, RenumberSteps, SaveFlow, ToggleMinimap, Undo, ZoomFit, ZoomIn, ZoomOut,
};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, BRAND_NAVY, CARD,
    CTRL_RIBBON_LG, CTRL_RIBBON_SM, CTRL_SM, DISABLED_FOREGROUND, FOREGROUND, HOVER, ICON_LG,
    ICON_MD, ICON_SM, MUTED_FOREGROUND, PRIMARY, PRIMARY_FOREGROUND, PRIMARY_HOVER, QAT_HEIGHT,
    RADIUS_MD, RADIUS_SM, RADIUS_XS, RIBBON_CARD_HEIGHT, SPACE_0_5, SPACE_1, SPACE_1_5, SPACE_2,
    SPACE_2_5, SPACE_3, TAB_BAR_HEIGHT, TYPE_CAPTION, TYPE_CONTROL, TYPE_DOC_TITLE,
    TYPE_RIBBON_ITEM, ribbon_divider, shadow_ribbon_card, typeset,
};

impl FlowchartEditor {
    /// Render the Visio-style quick-access header, ribbon tab bar, and elevated command card.
    pub(super) fn render_ribbon(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .bg(rgb(BACKGROUND))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(self.render_quick_access_bar(cx))
            .child(self.render_ribbon_tabs(cx))
            .child(self.render_ribbon_card(cx))
    }

    fn render_quick_access_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let can_undo = self.history.can_undo();
        let can_redo = self.history.can_redo();
        let doc_label = self
            .current_file
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
            .or_else(|| {
                self.flow()
                    .fields
                    .get("title")
                    .filter(|t| !t.trim().is_empty())
                    .cloned()
            })
            .unwrap_or_else(|| "Untitled Flowchart".to_owned());
        let props_open = self.properties_pane().is_expanded();

        h_flex()
            .w_full()
            .h(px(QAT_HEIGHT))
            .px(px(SPACE_3))
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1))
                    .child(
                        div()
                            .h(px(CTRL_SM))
                            .pr(px(SPACE_2))
                            .flex()
                            .items_center()
                            .child(
                                svg()
                                    .data(brand_logo_bytes())
                                    .w(px(90.0))
                                    .h(px(14.0))
                                    .text_color(rgb(BRAND_NAVY)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(16.0))
                            .mr(px(SPACE_0_5))
                            .bg(rgb(BORDER)),
                    )
                    .child(qat_icon_button(
                        "qat-save",
                        ICON_SAVE,
                        "Save",
                        true,
                        cx.listener(|this, _, window, cx| {
                            this.action_save_json(&SaveFlow, window, cx);
                        }),
                    ))
                    .child(qat_icon_button(
                        "qat-undo",
                        ICON_UNDO,
                        "Undo",
                        can_undo,
                        cx.listener(|this, _, window, cx| {
                            this.action_undo(&Undo, window, cx);
                        }),
                    ))
                    .child(qat_icon_button(
                        "qat-redo",
                        ICON_REDO,
                        "Redo",
                        can_redo,
                        cx.listener(|this, _, window, cx| {
                            this.action_redo(&Redo, window, cx);
                        }),
                    ))
                    .child(
                        div()
                            .pl(px(SPACE_2_5))
                            .child(typeset(TYPE_DOC_TITLE, format!("{doc_label}  -  Simpul"))),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1_5))
                    .child(
                        div()
                            .id("top-toggle-properties")
                            .h(px(CTRL_SM))
                            .px(px(SPACE_2_5))
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .border_color(rgb(if props_open { ACCENT_BORDER } else { BORDER }))
                            .bg(rgb(if props_open { ACCENT } else { CARD }))
                            .hover(|s| s.bg(rgb(if props_open { ACCENT } else { HOVER })))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_1_5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update_chrome(|chrome| chrome.properties_pane.toggle());
                                cx.notify();
                            }))
                            .child(svg_icon(
                                ICON_SLIDERS,
                                ICON_SM,
                                if props_open {
                                    ACCENT_FOREGROUND
                                } else {
                                    FOREGROUND
                                },
                            ))
                            .child(
                                div()
                                    .text_size(px(TYPE_CONTROL.size))
                                    .line_height(px(TYPE_CONTROL.line_height))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(if props_open {
                                        ACCENT_FOREGROUND
                                    } else {
                                        FOREGROUND
                                    }))
                                    .child("Properties"),
                            ),
                    )
                    .child(
                        div()
                            .id("top-export-vsdx")
                            .h(px(CTRL_SM))
                            .px(px(SPACE_2_5))
                            .rounded(px(RADIUS_SM))
                            .bg(rgb(PRIMARY))
                            .hover(|s| s.bg(rgb(PRIMARY_HOVER)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_1_5))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.action_export_vsdx(&ExportVsdx, window, cx);
                            }))
                            .child(svg_icon(ICON_EXPORT, ICON_SM, PRIMARY_FOREGROUND))
                            .child(
                                div()
                                    .text_size(px(TYPE_CONTROL.size))
                                    .line_height(px(TYPE_CONTROL.line_height))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(PRIMARY_FOREGROUND))
                                    .child("Export .vsdx"),
                            ),
                    ),
            )
    }

    fn render_ribbon_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .w_full()
            .h(px(TAB_BAR_HEIGHT))
            .px(px(SPACE_3))
            .gap(px(SPACE_1))
            .items_end()
            .children(RibbonTab::ALL.into_iter().map(|tab| {
                let active = self.ribbon_tab() == tab;
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "ribbon-tab-{tab:?}"
                    ))))
                    .h(px(26.0))
                    .px(px(SPACE_2_5))
                    .rounded_t(px(RADIUS_SM))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .pt(px(SPACE_1))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_chrome(|chrome| chrome.ribbon_tab = tab);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(TYPE_CONTROL.size))
                            .line_height(px(TYPE_CONTROL.line_height))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(if active { FOREGROUND } else { MUTED_FOREGROUND }))
                            .child(tab.label()),
                    )
                    .child(div().w_full().h(px(2.5)).rounded_full().bg(rgb(if active {
                        PRIMARY
                    } else {
                        BACKGROUND
                    })))
            }))
    }

    fn render_ribbon_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = h_flex()
            .w_full()
            .h(px(RIBBON_CARD_HEIGHT))
            .px(px(SPACE_2))
            .py(px(SPACE_1))
            .gap(px(SPACE_1))
            .items_stretch()
            .bg(rgb(CARD))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .shadow(shadow_ribbon_card());

        match self.ribbon_tab() {
            RibbonTab::Home => {
                let can_undo = self.history.can_undo();
                let can_redo = self.history.can_redo();
                let has_selection = !self.selection.is_empty()
                    || (self.selected_lane.is_some() && self.flow().lanes.len() > 1);
                let has_step_sel = self.single_selected_step_id().is_some()
                    || self.selected_lane.is_some()
                    || self.single_selected_line_id().is_some();

                row = row
                    .child(ribbon_group(
                        "File",
                        h_flex()
                            .gap(px(SPACE_0_5))
                            .items_center()
                            .child(ribbon_large_btn(
                                "rib-new",
                                ICON_NEW,
                                "New",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_new(&NewFlow, window, cx);
                                }),
                            ))
                            .child(
                                v_flex()
                                    .gap(px(SPACE_0_5))
                                    .child(ribbon_small_btn(
                                        "rib-open",
                                        ICON_OPEN,
                                        "Open",
                                        true,
                                        false,
                                        cx.listener(|this, _, window, cx| {
                                            this.action_open(&OpenFlow, window, cx);
                                        }),
                                    ))
                                    .child(ribbon_small_btn(
                                        "rib-save",
                                        ICON_SAVE,
                                        "Save",
                                        true,
                                        false,
                                        cx.listener(|this, _, window, cx| {
                                            this.action_save_json(&SaveFlow, window, cx);
                                        }),
                                    )),
                            ),
                    ))
                    .child(ribbon_divider())
                    .child(ribbon_group(
                        "History",
                        v_flex()
                            .gap(px(SPACE_0_5))
                            .child(ribbon_small_btn(
                                "rib-undo",
                                ICON_UNDO,
                                "Undo",
                                can_undo,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_undo(&Undo, window, cx);
                                }),
                            ))
                            .child(ribbon_small_btn(
                                "rib-redo",
                                ICON_REDO,
                                "Redo",
                                can_redo,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_redo(&Redo, window, cx);
                                }),
                            )),
                    ))
                    .child(ribbon_divider())
                    .child(ribbon_group(
                        "Tools",
                        h_flex()
                            .gap(px(SPACE_0_5))
                            .items_center()
                            .child(
                                v_flex()
                                    .gap(px(SPACE_0_5))
                                    .child(ribbon_small_btn(
                                        "rib-pointer",
                                        ICON_POINTER,
                                        "Pointer Tool",
                                        true,
                                        true,
                                        cx.listener(|this, _, _, cx| {
                                            this.mode = super::state::EditorMode::Idle;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(ribbon_small_btn(
                                        "rib-edit-text",
                                        ICON_TEXT,
                                        "Text",
                                        has_step_sel,
                                        false,
                                        cx.listener(|this, _, window, cx| {
                                            this.action_edit_selected(
                                                &EditSelectedStep,
                                                window,
                                                cx,
                                            );
                                        }),
                                    )),
                            )
                            .child(ribbon_large_btn(
                                "rib-delete",
                                ICON_TRASH,
                                "Delete",
                                has_selection,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_delete(&DeleteSelected, window, cx);
                                }),
                            )),
                    ))
                    .child(ribbon_divider())
                    .child(ribbon_group(
                        "Flowchart",
                        h_flex()
                            .gap(px(SPACE_0_5))
                            .items_center()
                            .child(ribbon_large_btn(
                                "rib-renumber",
                                ICON_NUMBER,
                                "Number Shapes",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_renumber(&RenumberSteps, window, cx);
                                }),
                            ))
                            .child(ribbon_large_btn(
                                "rib-add-lane",
                                ICON_LANE,
                                "Swimlane",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| add_lane(f, "Function"),
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    ))
                    .child(ribbon_divider())
                    .child(ribbon_group(
                        "Export",
                        h_flex()
                            .gap(px(SPACE_0_5))
                            .items_center()
                            .child(ribbon_large_btn(
                                "rib-vsdx",
                                ICON_EXPORT,
                                "Visio .vsdx",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_export_vsdx(&ExportVsdx, window, cx);
                                }),
                            ))
                            .child(ribbon_large_btn(
                                "rib-drawio",
                                ICON_DRAWIO,
                                "draw.io",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_export_drawio(&ExportDrawio, window, cx);
                                }),
                            )),
                    ));
            }
            RibbonTab::Insert => {
                let mut shapes_row = h_flex().gap(px(SPACE_0_5)).items_center();
                for kind in StepKind::STENCIL {
                    let active = self.quick_kind.is_same_shape(kind);
                    shapes_row = shapes_row.child(ribbon_large_btn(
                        SharedString::from(format!("rib-ins-{kind:?}")),
                        shape_icon_svg(kind),
                        kind.label(),
                        true,
                        active,
                        cx.listener(move |this, _, _, cx| {
                            this.quick_kind = kind;
                            this.update_chrome(|chrome| {
                                chrome.shapes_pane = super::state::PaneVisibility::Expanded;
                            });
                            cx.notify();
                        }),
                    ));
                }
                row = row
                    .child(ribbon_group("Shapes", shapes_row))
                    .child(ribbon_divider())
                    .child(ribbon_group(
                        "Cross-Functional",
                        ribbon_large_btn(
                            "rib-ins-lane",
                            ICON_LANE,
                            "Swimlane",
                            true,
                            false,
                            cx.listener(|this, _, window, cx| {
                                this.apply_edit_and_sync(|f| add_lane(f, "Function"), window, cx);
                            }),
                        ),
                    ));
            }
            RibbonTab::Design => {
                row = row
                    .child(ribbon_group(
                        "Page",
                        h_flex()
                            .gap(px(SPACE_0_5))
                            .items_center()
                            .child(ribbon_large_btn(
                                "rib-des-renumber",
                                ICON_NUMBER,
                                "Number Shapes",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_renumber(&RenumberSteps, window, cx);
                                }),
                            ))
                            .child(ribbon_large_btn(
                                "rib-des-fit",
                                ICON_FIT,
                                "Fit to Window",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_zoom_fit(&ZoomFit, window, cx);
                                }),
                            )),
                    ))
                    .child(ribbon_divider())
                    .child(ribbon_group(
                        "Document",
                        ribbon_large_btn(
                            "rib-des-props",
                            ICON_SLIDERS,
                            "Properties",
                            true,
                            self.properties_pane().is_expanded(),
                            cx.listener(|this, _, _, cx| {
                                this.update_chrome(|chrome| chrome.properties_pane.toggle());
                                cx.notify();
                            }),
                        ),
                    ));
            }
            RibbonTab::View => {
                row = row
                    .child(ribbon_group(
                        "Show",
                        h_flex()
                            .gap(px(SPACE_1))
                            .items_center()
                            .child(
                                v_flex()
                                    .gap(px(SPACE_0_5))
                                    .child(ribbon_small_btn(
                                        "rib-view-rulers",
                                        ICON_RULER,
                                        "Ruler",
                                        true,
                                        self.show_rulers(),
                                        cx.listener(|this, _, _, cx| {
                                            this.update_chrome(|chrome| {
                                                chrome.show_rulers = !chrome.show_rulers;
                                            });
                                            cx.notify();
                                        }),
                                    ))
                                    .child(ribbon_small_btn(
                                        "rib-view-grid",
                                        ICON_GRID,
                                        "Grid",
                                        true,
                                        self.show_grid(),
                                        cx.listener(|this, _, _, cx| {
                                            this.update_chrome(|chrome| {
                                                chrome.show_grid = !chrome.show_grid;
                                            });
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .child(
                                v_flex()
                                    .gap(px(SPACE_0_5))
                                    .child(ribbon_small_btn(
                                        "rib-view-shapes",
                                        ICON_SHAPES,
                                        "Shapes",
                                        true,
                                        self.shapes_pane().is_expanded(),
                                        cx.listener(|this, _, _, cx| {
                                            this.update_chrome(|chrome| {
                                                chrome.shapes_pane.toggle();
                                            });
                                            cx.notify();
                                        }),
                                    ))
                                    .child(ribbon_small_btn(
                                        "rib-view-props",
                                        ICON_SLIDERS,
                                        "Properties",
                                        true,
                                        self.properties_pane().is_expanded(),
                                        cx.listener(|this, _, _, cx| {
                                            this.update_chrome(|chrome| {
                                                chrome.properties_pane.toggle();
                                            });
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .child(ribbon_large_btn(
                                "rib-view-map",
                                ICON_MINIMAP,
                                "Pan & Zoom",
                                true,
                                self.show_minimap(),
                                cx.listener(|this, _, window, cx| {
                                    this.action_toggle_minimap(&ToggleMinimap, window, cx);
                                }),
                            )),
                    ))
                    .child(ribbon_divider())
                    .child(ribbon_group(
                        "Zoom",
                        h_flex()
                            .gap(px(SPACE_0_5))
                            .items_center()
                            .child(ribbon_large_btn(
                                "rib-view-fit",
                                ICON_FIT,
                                "Fit to Window",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_zoom_fit(&ZoomFit, window, cx);
                                }),
                            ))
                            .child(
                                v_flex()
                                    .gap(px(SPACE_0_5))
                                    .child(ribbon_small_btn(
                                        "rib-view-zin",
                                        ICON_ZOOM_IN,
                                        "Zoom In",
                                        true,
                                        false,
                                        cx.listener(|this, _, window, cx| {
                                            this.action_zoom_in(&ZoomIn, window, cx);
                                        }),
                                    ))
                                    .child(ribbon_small_btn(
                                        "rib-view-zout",
                                        ICON_ZOOM_OUT,
                                        "Zoom Out",
                                        true,
                                        false,
                                        cx.listener(|this, _, window, cx| {
                                            this.action_zoom_out(&ZoomOut, window, cx);
                                        }),
                                    )),
                            ),
                    ));
            }
        }

        div().px(px(SPACE_2)).pb(px(SPACE_1_5)).child(row)
    }
}

fn ribbon_group(title: &'static str, body: impl IntoElement) -> AnyElement {
    v_flex()
        .h_full()
        .px(px(SPACE_1_5))
        .justify_between()
        .items_center()
        .child(div().flex_1().flex().items_center().child(body))
        .child(typeset(TYPE_CAPTION, title))
        .into_any_element()
}

fn qat_icon_button(
    id: &'static str,
    icon_data: &'static str,
    tooltip: &'static str,
    enabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let fg = if enabled {
        FOREGROUND
    } else {
        DISABLED_FOREGROUND
    };
    let base = div()
        .id(id)
        .w(px(CTRL_SM))
        .h(px(CTRL_SM))
        .rounded(px(RADIUS_SM))
        .flex()
        .items_center()
        .justify_center()
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .child(svg_icon(icon_data, ICON_MD, fg));

    if enabled {
        base.cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(on_click)
    } else {
        base
    }
}

fn ribbon_large_btn(
    id: impl Into<ElementId>,
    icon_data: &'static str,
    label: &'static str,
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
    let mut el = div()
        .id(id)
        .min_w(px(CTRL_RIBBON_LG))
        .h(px(CTRL_RIBBON_LG))
        .px(px(SPACE_1_5))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(rgb(if active { ACCENT_BORDER } else { CARD }))
        .bg(rgb(if active { ACCENT } else { CARD }))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .child(svg_icon(icon_data, ICON_LG, fg))
        .child(
            div()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .line_height(px(TYPE_RIBBON_ITEM.line_height))
                .text_color(rgb(fg))
                .whitespace_nowrap()
                .child(label),
        );

    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
            .on_click(on_click);
    }
    el
}

fn ribbon_small_btn(
    id: impl Into<ElementId>,
    icon_data: &'static str,
    label: &'static str,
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
    let mut el = div()
        .id(id)
        .h(px(CTRL_RIBBON_SM))
        .px(px(SPACE_1_5))
        .rounded(px(RADIUS_XS))
        .border_1()
        .border_color(rgb(if active { ACCENT_BORDER } else { CARD }))
        .bg(rgb(if active { ACCENT } else { CARD }))
        .flex()
        .items_center()
        .gap(px(SPACE_1_5))
        .child(svg_icon(icon_data, ICON_SM, fg))
        .child(
            div()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .line_height(px(TYPE_RIBBON_ITEM.line_height))
                .text_color(rgb(fg))
                .whitespace_nowrap()
                .child(label),
        );

    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
            .on_click(on_click);
    }
    el
}
