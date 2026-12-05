//! Visio-inspired title/quick-access bar, tabbed ribbon strip, and command groups.

use flow_core::{StepKind, add_lane};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rgb,
    svg,
};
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

const VISIO_BLUE: u32 = 0x2B579A;
const VISIO_BLUE_HOVER: u32 = 0x234882;
const LOGO_NAVY: u32 = 0x1D3863;
const RIBBON_SURFACE: u32 = 0xF3F2F1;
const CARD_BG: u32 = 0xFFFFFF;
const BORDER_SUBTLE: u32 = 0xE1DFDD;
const BORDER_STRONG: u32 = 0xD2D0CE;
const TEXT_PRIMARY: u32 = 0x201F1E;
const TEXT_MUTED: u32 = 0x605E5C;
const TEXT_DISABLED: u32 = 0xA19F9D;
const HOVER_BG: u32 = 0xEDEBE9;
const ACTIVE_BG: u32 = 0xDEECF9;

impl FlowchartEditor {
    /// Render the Visio-style quick-access header, ribbon tab bar, and command card.
    pub(super) fn render_ribbon(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .bg(rgb(RIBBON_SURFACE))
            .border_b_1()
            .border_color(rgb(BORDER_STRONG))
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
        let props_open = self.properties_pane.is_expanded();

        h_flex()
            .w_full()
            .h(px(34.0))
            .px(px(10.0))
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .h(px(24.0))
                            .pl(px(2.0))
                            .pr(px(8.0))
                            .flex()
                            .items_center()
                            .child(
                                svg()
                                    .data(brand_logo_bytes())
                                    .w(px(90.0))
                                    .h(px(14.0))
                                    .text_color(rgb(LOGO_NAVY)),
                            ),
                    )
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(16.0))
                            .mr(px(2.0))
                            .bg(rgb(BORDER_STRONG)),
                    )
                    .child(qat_icon_button(
                        "qat-save",
                        ICON_SAVE,
                        true,
                        cx.listener(|this, _, window, cx| {
                            this.action_save_json(&SaveFlow, window, cx);
                        }),
                    ))
                    .child(qat_icon_button(
                        "qat-undo",
                        ICON_UNDO,
                        can_undo,
                        cx.listener(|this, _, window, cx| {
                            this.action_undo(&Undo, window, cx);
                        }),
                    ))
                    .child(qat_icon_button(
                        "qat-redo",
                        ICON_REDO,
                        can_redo,
                        cx.listener(|this, _, window, cx| {
                            this.action_redo(&Redo, window, cx);
                        }),
                    ))
                    .child(
                        div()
                            .pl(px(10.0))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(format!("{doc_label}  -  Flowchart Editor")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("top-toggle-properties")
                            .h(px(24.0))
                            .px(px(10.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if props_open {
                                rgb(VISIO_BLUE)
                            } else {
                                rgb(BORDER_STRONG)
                            })
                            .bg(if props_open {
                                rgb(ACTIVE_BG)
                            } else {
                                rgb(CARD_BG)
                            })
                            .hover(|s| s.bg(rgb(if props_open { ACTIVE_BG } else { HOVER_BG })))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.properties_pane.toggle();
                                cx.notify();
                            }))
                            .child(svg_icon(
                                ICON_SLIDERS,
                                13.0,
                                if props_open { VISIO_BLUE } else { TEXT_PRIMARY },
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if props_open {
                                        rgb(VISIO_BLUE)
                                    } else {
                                        rgb(TEXT_PRIMARY)
                                    })
                                    .child("Properties"),
                            ),
                    )
                    .child(
                        div()
                            .id("top-export-vsdx")
                            .h(px(24.0))
                            .px(px(10.0))
                            .rounded(px(4.0))
                            .bg(rgb(VISIO_BLUE))
                            .hover(|s| s.bg(rgb(VISIO_BLUE_HOVER)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.action_export_vsdx(&ExportVsdx, window, cx);
                            }))
                            .child(svg_icon(ICON_EXPORT, 13.0, 0xFFFFFF))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xFFFFFF))
                                    .child("Export .vsdx"),
                            ),
                    ),
            )
    }

    fn render_ribbon_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .w_full()
            .h(px(28.0))
            .px(px(12.0))
            .gap(px(4.0))
            .items_end()
            .children(RibbonTab::ALL.into_iter().map(|tab| {
                let active = self.ribbon_tab == tab;
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "ribbon-tab-{tab:?}"
                    ))))
                    .h(px(26.0))
                    .px(px(10.0))
                    .rounded_t(px(4.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .pt(px(4.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER_BG)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ribbon_tab = tab;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(if active { TEXT_PRIMARY } else { TEXT_MUTED }))
                            .child(tab.label()),
                    )
                    .child(div().w_full().h(px(2.5)).rounded_full().bg(if active {
                        rgb(VISIO_BLUE)
                    } else {
                        rgb(RIBBON_SURFACE)
                    }))
            }))
    }

    fn render_ribbon_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = h_flex()
            .w_full()
            .h(px(74.0))
            .px(px(8.0))
            .py(px(4.0))
            .gap(px(4.0))
            .items_stretch()
            .bg(rgb(CARD_BG))
            .rounded(px(6.0))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE));

        match self.ribbon_tab {
            RibbonTab::Home => {
                let can_undo = self.history.can_undo();
                let can_redo = self.history.can_redo();
                let has_selection = !self.selection.is_empty();
                let has_step_sel = self.single_selected_step_id().is_some();

                row = row
                    .child(ribbon_group(
                        "File",
                        h_flex()
                            .gap(px(2.0))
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
                                    .gap(px(2.0))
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
                    .child(ribbon_sep())
                    .child(ribbon_group(
                        "History",
                        v_flex()
                            .gap(px(2.0))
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
                    .child(ribbon_sep())
                    .child(ribbon_group(
                        "Tools",
                        h_flex()
                            .gap(px(2.0))
                            .items_center()
                            .child(
                                v_flex()
                                    .gap(px(2.0))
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
                                        "Edit Text",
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
                    .child(ribbon_sep())
                    .child(ribbon_group(
                        "Process",
                        h_flex()
                            .gap(px(2.0))
                            .items_center()
                            .child(ribbon_large_btn(
                                "rib-renumber",
                                ICON_NUMBER,
                                "Renumber",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_renumber(&RenumberSteps, window, cx);
                                }),
                            ))
                            .child(ribbon_large_btn(
                                "rib-add-lane",
                                ICON_LANE,
                                "Add Lane",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.apply_edit_and_sync(
                                        |f| add_lane(f, "New lane"),
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    ))
                    .child(ribbon_sep())
                    .child(ribbon_group(
                        "Export",
                        h_flex()
                            .gap(px(2.0))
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
                let mut shapes_row = h_flex().gap(px(2.0)).items_center();
                for kind in StepKind::ALL {
                    let active = self.quick_kind == kind;
                    shapes_row = shapes_row.child(ribbon_large_btn(
                        SharedString::from(format!("rib-ins-{kind:?}")),
                        shape_icon_svg(kind),
                        kind.label(),
                        true,
                        active,
                        cx.listener(move |this, _, _, cx| {
                            this.quick_kind = kind;
                            this.shapes_pane = super::state::PaneVisibility::Expanded;
                            cx.notify();
                        }),
                    ));
                }
                row = row
                    .child(ribbon_group("Quick Shape", shapes_row))
                    .child(ribbon_sep())
                    .child(ribbon_group(
                        "Swimlanes",
                        ribbon_large_btn(
                            "rib-ins-lane",
                            ICON_LANE,
                            "Add Lane",
                            true,
                            false,
                            cx.listener(|this, _, window, cx| {
                                this.apply_edit_and_sync(|f| add_lane(f, "New lane"), window, cx);
                            }),
                        ),
                    ));
            }
            RibbonTab::Design => {
                row = row
                    .child(ribbon_group(
                        "Layout",
                        h_flex()
                            .gap(px(2.0))
                            .items_center()
                            .child(ribbon_large_btn(
                                "rib-des-renumber",
                                ICON_NUMBER,
                                "Renumber",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_renumber(&RenumberSteps, window, cx);
                                }),
                            ))
                            .child(ribbon_large_btn(
                                "rib-des-fit",
                                ICON_FIT,
                                "Fit Page",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_zoom_fit(&ZoomFit, window, cx);
                                }),
                            )),
                    ))
                    .child(ribbon_sep())
                    .child(ribbon_group(
                        "Document",
                        ribbon_large_btn(
                            "rib-des-props",
                            ICON_SLIDERS,
                            "Properties",
                            true,
                            self.properties_pane.is_expanded(),
                            cx.listener(|this, _, _, cx| {
                                this.properties_pane.toggle();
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
                            .gap(px(4.0))
                            .items_center()
                            .child(
                                v_flex()
                                    .gap(px(2.0))
                                    .child(ribbon_small_btn(
                                        "rib-view-rulers",
                                        ICON_RULER,
                                        "Rulers",
                                        true,
                                        self.show_rulers,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_rulers = !this.show_rulers;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(ribbon_small_btn(
                                        "rib-view-grid",
                                        ICON_GRID,
                                        "Gridlines",
                                        true,
                                        self.show_grid,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_grid = !this.show_grid;
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .child(
                                v_flex()
                                    .gap(px(2.0))
                                    .child(ribbon_small_btn(
                                        "rib-view-shapes",
                                        ICON_SHAPES,
                                        "Shapes Pane",
                                        true,
                                        self.shapes_pane.is_expanded(),
                                        cx.listener(|this, _, _, cx| {
                                            this.shapes_pane.toggle();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(ribbon_small_btn(
                                        "rib-view-props",
                                        ICON_SLIDERS,
                                        "Properties",
                                        true,
                                        self.properties_pane.is_expanded(),
                                        cx.listener(|this, _, _, cx| {
                                            this.properties_pane.toggle();
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .child(ribbon_large_btn(
                                "rib-view-map",
                                ICON_MINIMAP,
                                "Pan & Zoom",
                                true,
                                self.show_minimap,
                                cx.listener(|this, _, window, cx| {
                                    this.action_toggle_minimap(&ToggleMinimap, window, cx);
                                }),
                            )),
                    ))
                    .child(ribbon_sep())
                    .child(ribbon_group(
                        "Zoom",
                        h_flex()
                            .gap(px(2.0))
                            .items_center()
                            .child(ribbon_large_btn(
                                "rib-view-fit",
                                ICON_FIT,
                                "Fit Window",
                                true,
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.action_zoom_fit(&ZoomFit, window, cx);
                                }),
                            ))
                            .child(
                                v_flex()
                                    .gap(px(2.0))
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

        div().px(px(8.0)).pb(px(6.0)).child(row)
    }
}

fn ribbon_group(title: &'static str, body: impl IntoElement) -> AnyElement {
    v_flex()
        .h_full()
        .px(px(6.0))
        .justify_between()
        .items_center()
        .child(div().flex_1().flex().items_center().child(body))
        .child(
            div()
                .text_size(px(10.0))
                .text_color(rgb(TEXT_MUTED))
                .child(title),
        )
        .into_any_element()
}

fn ribbon_sep() -> impl IntoElement {
    div()
        .w(px(1.0))
        .my(px(4.0))
        .bg(rgb(BORDER_SUBTLE))
        .flex_shrink_0()
}

fn qat_icon_button(
    id: &'static str,
    icon_data: &'static str,
    enabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let fg = if enabled { TEXT_PRIMARY } else { TEXT_DISABLED };
    let base = div()
        .id(id)
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .child(svg_icon(icon_data, 14.0, fg));

    if enabled {
        base.cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER_BG)))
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
        TEXT_DISABLED
    } else if active {
        VISIO_BLUE
    } else {
        TEXT_PRIMARY
    };
    let mut el = div()
        .id(id)
        .min_w(px(48.0))
        .h(px(48.0))
        .px(px(6.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(if active { rgb(0x9BC3E8) } else { rgb(CARD_BG) })
        .bg(if active { rgb(ACTIVE_BG) } else { rgb(CARD_BG) })
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .child(svg_icon(icon_data, 18.0, fg))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgb(fg))
                .whitespace_nowrap()
                .child(label),
        );

    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(if active { ACTIVE_BG } else { HOVER_BG })))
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
        TEXT_DISABLED
    } else if active {
        VISIO_BLUE
    } else {
        TEXT_PRIMARY
    };
    let mut el = div()
        .id(id)
        .h(px(22.0))
        .px(px(6.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(if active { rgb(0x9BC3E8) } else { rgb(CARD_BG) })
        .bg(if active { rgb(ACTIVE_BG) } else { rgb(CARD_BG) })
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(svg_icon(icon_data, 13.0, fg))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgb(fg))
                .whitespace_nowrap()
                .child(label),
        );

    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(if active { ACTIVE_BG } else { HOVER_BG })))
            .on_click(on_click);
    }
    el
}
