//! Visio-inspired Shapes stencil pane, canvas viewport, page tab strip, and bottom status/zoom bar.

mod viewport;

use flow_core::{DEFAULT_MAX_COLS_PER_PAGE, Point, StepKind, split_flow_pages};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    canvas, div, px, rgb, svg,
};
use gpui_component::input::Textarea;
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::icons::{
    ICON_DOCUMENT, ICON_FIT, ICON_LANE, ICON_MINIMAP, ICON_MINUS, ICON_PLUS, shape_icon_svg,
    svg_icon,
};
use super::state::{CONTEXT_MENU_SLOT, EditorMode, PageViewMode, should_show_sheet_tab_tooltips};
use super::{FlowchartEditor, ToggleMinimap, ZoomFit, ZoomIn, ZoomOut};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    CARD_FOREGROUND, CTRL_MD, CTRL_XS, DESTRUCTIVE, FOREGROUND, HOVER, ICON_SM, ICON_STENCIL,
    MUTED_FOREGROUND, PAGE_TAB_HEIGHT, PRIMARY, RADIUS_SM, RADIUS_XS, RING, SHAPES_RAIL_WIDTH,
    SIDEBAR, SIDEBAR_BORDER, SIDEBAR_FOREGROUND, SLIDER_TRACK, SPACE_1, SPACE_1_5, SPACE_2,
    SPACE_2_5, SPACE_3, SPACE_3_5, STATUS_BAR_HEIGHT, TYPE_NUMERIC, TYPE_RIBBON_ITEM,
    font_features_tabular, typeset,
};

impl FlowchartEditor {
    fn begin_palette_shape_drag(
        &mut self,
        kind: StepKind,
        event: &MouseDownEvent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }
        self.quick_kind = kind;
        self.mode = EditorMode::DraggingPaletteShape {
            kind,
            start_screen: Point::new(f64::from(event.position.x), f64::from(event.position.y)),
            target: None,
            cursor_world: None,
            dragged: false,
        };
        cx.notify();
    }

    fn begin_palette_lane_drag(
        &mut self,
        event: &MouseDownEvent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }
        self.mode = EditorMode::DraggingPaletteLane {
            start_screen: Point::new(f64::from(event.position.x), f64::from(event.position.y)),
            cursor_world: None,
            insert_index: None,
            dragged: false,
        };
        cx.notify();
    }

    fn begin_palette_document_drag(
        &mut self,
        event: &MouseDownEvent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_editing() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }
        self.mode = EditorMode::DraggingPaletteDocument {
            start_screen: Point::new(f64::from(event.position.x), f64::from(event.position.y)),
            target_step: None,
            cursor_world: None,
            dragged: false,
        };
        cx.notify();
    }

    /// Render the fixed slim icon stencil rail on the left (no expand toggle).
    pub(super) fn render_palette(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w(px(SHAPES_RAIL_WIDTH))
            .h_full()
            .py(px(SPACE_2))
            .gap(px(SPACE_1))
            .items_center()
            .bg(rgb(SIDEBAR))
            .border_r_1()
            .border_color(rgb(SIDEBAR_BORDER))
            .children(StepKind::STENCIL.into_iter().map(|kind| {
                let is_active = self.quick_kind.is_same_shape(kind);
                let icon_svg = shape_icon_svg(kind);
                let tooltip = kind.label();
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "rail-shape-{kind:?}"
                    ))))
                    .w(px(36.0))
                    .h(px(CTRL_MD))
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(rgb(if is_active { ACCENT_BORDER } else { SIDEBAR }))
                    .bg(rgb(if is_active { ACCENT } else { SIDEBAR }))
                    .hover(move |s| s.bg(rgb(if is_active { ACCENT } else { HOVER })))
                    .cursor_grab()
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.begin_palette_shape_drag(kind, event, window, cx);
                        }),
                    )
                    .child(
                        svg()
                            .data(icon_svg.as_bytes())
                            .size(px(ICON_STENCIL))
                            .text_color(rgb(if is_active {
                                ACCENT_FOREGROUND
                            } else {
                                SIDEBAR_FOREGROUND
                            })),
                    )
            }))
            .child(
                div()
                    .id("rail-document")
                    .w(px(36.0))
                    .h(px(CTRL_MD))
                    .rounded(px(RADIUS_SM))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_grab()
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(|window, cx| {
                        Tooltip::new("Document (drag onto a shape or click with a shape selected)")
                            .build(window, cx)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.begin_palette_document_drag(event, window, cx);
                        }),
                    )
                    .child(svg_icon(ICON_DOCUMENT, 20.0, SIDEBAR_FOREGROUND)),
            )
            .child(div().w(px(28.0)).h(px(1.0)).bg(rgb(BORDER_SUBTLE)))
            .child(
                div()
                    .id("rail-swimlane")
                    .w(px(36.0))
                    .h(px(CTRL_MD))
                    .rounded(px(RADIUS_SM))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_grab()
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(|window, cx| {
                        Tooltip::new("Swimlane (drag between lanes or click to insert)")
                            .build(window, cx)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.begin_palette_lane_drag(event, window, cx);
                        }),
                    )
                    .child(svg_icon(ICON_LANE, 20.0, SIDEBAR_FOREGROUND)),
            )
            .into_any_element()
    }

    /// Render the Visio-style bottom page tab strip and status/zoom bar.
    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (msg_text, msg_color) = match self.status() {
            Some(s) if s.is_error => (s.text.clone(), DESTRUCTIVE),
            Some(s) => (s.text.clone(), MUTED_FOREGROUND),
            None => (String::new(), MUTED_FOREGROUND),
        };
        let lane_count = self.flow().lanes.len();
        let step_count = self.flow().steps.len();
        let line_count = self.flow().lines.len();
        let counts = format!(
            "{}  ·  {}  ·  {}",
            plural_count(lane_count, "swimlane", "swimlanes"),
            plural_count(step_count, "shape", "shapes"),
            plural_count(line_count, "connector", "connectors"),
        );
        let zoom_pct = format!("{}%", (self.camera.zoom * 100.0).round() as i32);
        let slider_ratio = ((self.camera.zoom - 0.25) / 2.25).clamp(0.0, 1.0);
        let thumb_left = (slider_ratio * 84.0) as f32;
        let slider_entity = cx.entity().downgrade();
        let show_minimap = self.show_minimap();
        let sheet_count = self.sheets.len().max(1);
        let page_count = split_flow_pages(self.flow(), DEFAULT_MAX_COLS_PER_PAGE)
            .len()
            .max(1);
        let active_page = self.page_view_mode();
        let page_indicator = if page_count > 1 {
            match active_page {
                PageViewMode::All => format!(
                    "Sheet {} of {sheet_count} · {page_count} print pages",
                    self.active_sheet + 1
                ),
                PageViewMode::Page(idx) => format!(
                    "Sheet {} of {sheet_count} · Print Page {} of {page_count}",
                    self.active_sheet + 1,
                    (idx + 1).min(page_count)
                ),
            }
        } else {
            format!("Sheet {} of {sheet_count}", self.active_sheet + 1)
        };

        let editing_tab = self.mode.editing_sheet_tab();
        let show_tab_tooltips = should_show_sheet_tab_tooltips(self.slots.get(&CONTEXT_MENU_SLOT));
        let mut tab_strip = h_flex()
            .id("sheet-tabs-scroll")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .items_end()
            .gap(px(SPACE_1));
        for (idx, sheet) in self.sheets.iter().enumerate() {
            let is_active = idx == self.active_sheet;
            if editing_tab == Some(idx) {
                tab_strip = tab_strip.child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "sheet-tab-edit-{idx}"
                        ))))
                        .flex_shrink_0()
                        .w(px(124.0))
                        .h(px(23.0))
                        .px(px(SPACE_1))
                        .bg(rgb(CARD))
                        .border_1()
                        .border_color(rgb(RING))
                        .rounded(px(RADIUS_XS))
                        .flex()
                        .items_center()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            Textarea::new(&self.inline_editor)
                                .appearance(false)
                                .h_full(),
                        ),
                );
            } else {
                tab_strip = tab_strip.child(sheet_tab_item(
                    format!("sheet-tab-{idx}"),
                    sheet.name.clone(),
                    is_active,
                    show_tab_tooltips,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.switch_sheet(idx, window, cx);
                            this.begin_inline_sheet_rename(idx, window, cx);
                        } else {
                            this.switch_sheet(idx, window, cx);
                        }
                    }),
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.open_sheet_tab_context_menu(idx, event.position, window, cx);
                    }),
                ));
            }
        }

        let mut pinned_controls = h_flex()
            .flex_shrink_0()
            .h_full()
            .items_end()
            .gap(px(SPACE_1))
            .pl(px(SPACE_1))
            .child(
                div()
                    .id("sheet-add-btn")
                    .w(px(22.0))
                    .h(px(21.0))
                    .mb(px(1.0))
                    .rounded(px(RADIUS_XS))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(|window, cx| Tooltip::new("Add Sheet").build(window, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_sheet(window, cx);
                    }))
                    .child(svg_icon(ICON_PLUS, ICON_SM, MUTED_FOREGROUND)),
            );

        if page_count > 1 {
            pinned_controls = pinned_controls.child(
                div()
                    .w(px(1.0))
                    .h(px(14.0))
                    .mx(px(SPACE_1))
                    .mb(px(4.0))
                    .bg(rgb(BORDER)),
            );
            pinned_controls = pinned_controls.child(print_page_chip(
                "page-view-all",
                "All".to_owned(),
                active_page == PageViewMode::All,
                cx.listener(|this, _, _, cx| {
                    this.set_page_view(PageViewMode::All, cx);
                }),
            ));
            for p_idx in 0..page_count {
                pinned_controls = pinned_controls.child(print_page_chip(
                    format!("page-view-{p_idx}"),
                    format!("p.{}", p_idx + 1),
                    active_page == PageViewMode::Page(p_idx),
                    cx.listener(move |this, _, _, cx| {
                        this.set_page_view(PageViewMode::Page(p_idx), cx);
                    }),
                ));
            }
        }

        let tab_bar_row = h_flex()
            .w_full()
            .h(px(PAGE_TAB_HEIGHT))
            .px(px(SPACE_2_5))
            .gap(px(SPACE_1))
            .items_center()
            .bg(rgb(BACKGROUND))
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(tab_strip)
            .child(pinned_controls);

        let status_msg_el = (!msg_text.is_empty()).then(|| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(SPACE_3))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .line_height(px(TYPE_RIBBON_ITEM.line_height))
                .text_color(rgb(msg_color))
                .child(msg_text)
        });

        v_flex()
            .w_full()
            .bg(rgb(BACKGROUND))
            .child(tab_bar_row)
            .child(
                h_flex()
                    .w_full()
                    .h(px(STATUS_BAR_HEIGHT))
                    .px(px(SPACE_2_5))
                    .justify_between()
                    .items_center()
                    .bg(rgb(BACKGROUND))
                    .border_t_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap(px(SPACE_3_5))
                            .items_center()
                            .child(typeset(TYPE_NUMERIC, page_indicator))
                            .child(typeset(TYPE_NUMERIC, counts)),
                    )
                    .children(status_msg_el)
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap(px(SPACE_1_5))
                            .items_center()
                            .child(
                                div()
                                    .id("status-minimap")
                                    .w(px(22.0))
                                    .h(px(CTRL_XS))
                                    .rounded(px(RADIUS_XS))
                                    .bg(rgb(if show_minimap { ACCENT } else { BACKGROUND }))
                                    .hover(|s| s.bg(rgb(HOVER)))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tooltip(|window, cx| {
                                        Tooltip::new("Pan & Zoom").build(window, cx)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.action_toggle_minimap(&ToggleMinimap, window, cx);
                                    }))
                                    .child(svg_icon(
                                        ICON_MINIMAP,
                                        ICON_SM,
                                        if show_minimap {
                                            ACCENT_FOREGROUND
                                        } else {
                                            MUTED_FOREGROUND
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("status-fit")
                                    .w(px(22.0))
                                    .h(px(CTRL_XS))
                                    .rounded(px(RADIUS_XS))
                                    .hover(|s| s.bg(rgb(HOVER)))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tooltip(|window, cx| {
                                        Tooltip::new("Fit to Window").build(window, cx)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.action_zoom_fit(&ZoomFit, window, cx);
                                    }))
                                    .child(svg_icon(ICON_FIT, ICON_SM, MUTED_FOREGROUND)),
                            )
                            .child(
                                div()
                                    .id("status-zoom-out")
                                    .w(px(CTRL_XS))
                                    .h(px(CTRL_XS))
                                    .rounded(px(RADIUS_XS))
                                    .hover(|s| s.bg(rgb(HOVER)))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tooltip(|window, cx| {
                                        Tooltip::new("Zoom Out").build(window, cx)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.action_zoom_out(&ZoomOut, window, cx);
                                    }))
                                    .child(svg_icon(ICON_MINUS, ICON_SM, MUTED_FOREGROUND)),
                            )
                            .child(
                                div()
                                    .id("status-zoom-slider")
                                    .relative()
                                    .w(px(90.0))
                                    .h(px(14.0))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .tooltip(|window, cx| {
                                        Tooltip::new("Drag or click to zoom (25%-250%)")
                                            .build(window, cx)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                            let track_left =
                                                f64::from(this.zoom_slider_bounds.origin.x);
                                            let track_width =
                                                f64::from(this.zoom_slider_bounds.size.width)
                                                    .max(90.0);
                                            this.set_zoom_from_slider_x(
                                                f64::from(event.position.x),
                                                track_left,
                                                track_width,
                                            );
                                            this.mode = EditorMode::DraggingZoomSlider {
                                                track_left,
                                                track_width,
                                            };
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        canvas(
                                            move |bounds, _window, cx| {
                                                let _ = slider_entity.update(cx, |this, _cx| {
                                                    this.zoom_slider_bounds = bounds;
                                                });
                                            },
                                            |_, (), _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                    .child(div().w_full().h(px(2.0)).bg(rgb(SLIDER_TRACK)))
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(thumb_left))
                                            .top(px(2.0))
                                            .w(px(6.0))
                                            .h(px(10.0))
                                            .rounded(px(2.0))
                                            .bg(rgb(MUTED_FOREGROUND)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("status-zoom-in")
                                    .w(px(CTRL_XS))
                                    .h(px(CTRL_XS))
                                    .rounded(px(RADIUS_XS))
                                    .hover(|s| s.bg(rgb(HOVER)))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tooltip(|window, cx| Tooltip::new("Zoom In").build(window, cx))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.action_zoom_in(&ZoomIn, window, cx);
                                    }))
                                    .child(svg_icon(ICON_PLUS, ICON_SM, MUTED_FOREGROUND)),
                            )
                            .child(
                                div()
                                    .id("status-zoom-reset")
                                    .w(px(42.0))
                                    .h(px(CTRL_XS))
                                    .rounded(px(RADIUS_XS))
                                    .hover(|s| s.bg(rgb(HOVER)))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(TYPE_NUMERIC.size))
                                    .line_height(px(TYPE_NUMERIC.line_height))
                                    .font_features(font_features_tabular())
                                    .text_color(rgb(FOREGROUND))
                                    .tooltip(|window, cx| {
                                        Tooltip::new("Reset Zoom (100%)").build(window, cx)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let center = Point::new(
                                            f64::from(this.canvas_bounds.size.width) / 2.0,
                                            f64::from(this.canvas_bounds.size.height) / 2.0,
                                        );
                                        if this.camera.zoom > 0.0 {
                                            this.camera.zoom_at(center, 1.0 / this.camera.zoom);
                                        }
                                        cx.notify();
                                    }))
                                    .child(zoom_pct),
                            )
                            .child(div().w(px(1.0)).h(px(12.0)).mx(px(SPACE_1)).bg(rgb(BORDER)))
                            .child(
                                div()
                                    .id("status-app-version")
                                    .flex_shrink_0()
                                    .px(px(SPACE_1))
                                    .text_size(px(TYPE_NUMERIC.size))
                                    .line_height(px(TYPE_NUMERIC.line_height))
                                    .font_features(font_features_tabular())
                                    .text_color(rgb(MUTED_FOREGROUND))
                                    .tooltip(|window, cx| {
                                        Tooltip::new(concat!("Simpul v", env!("CARGO_PKG_VERSION")))
                                            .build(window, cx)
                                    })
                                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                            ),
                    ),
            )
    }
}

fn plural_count(n: usize, singular: &str, plural: &str) -> String {
    if n == 1 {
        format!("1 {singular}")
    } else {
        format!("{n} {plural}")
    }
}

fn sheet_tab_item(
    id: impl Into<SharedString>,
    label: String,
    active: bool,
    show_tooltip: bool,
    on_left_down: impl Fn(&MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    on_right_down: impl Fn(&MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let tooltip_text =
        format!("{label} · Click to switch · Double-click to rename · Right-click for options");
    let mut tab = v_flex()
        .id(ElementId::Name(id.into()))
        .flex_shrink_0()
        .max_w(px(180.0))
        .h(px(23.0))
        .px(px(SPACE_3))
        .bg(rgb(if active { CARD } else { BACKGROUND }))
        .border_x_1()
        .border_t_1()
        .border_color(rgb(if active { BORDER } else { BORDER_SUBTLE }))
        .justify_between()
        .items_center()
        .pt(px(3.0))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(if active { CARD } else { HOVER })))
        .on_mouse_down(MouseButton::Left, on_left_down)
        .on_mouse_down(MouseButton::Right, on_right_down)
        .child(
            div()
                .w_full()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .line_height(px(TYPE_RIBBON_ITEM.line_height))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if active {
                    CARD_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                }))
                .child(label),
        )
        .child(
            div()
                .w_full()
                .h(px(2.5))
                .bg(rgb(if active { PRIMARY } else { BACKGROUND })),
        );
    if show_tooltip {
        tab = tab.tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx));
    }
    tab
}

fn print_page_chip(
    id: impl Into<SharedString>,
    label: String,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(ElementId::Name(id.into()))
        .h(px(19.0))
        .mb(px(2.0))
        .px(px(SPACE_1_5))
        .rounded(px(RADIUS_XS))
        .bg(rgb(if active { ACCENT } else { BACKGROUND }))
        .border_1()
        .border_color(rgb(if active { ACCENT_BORDER } else { BORDER_SUBTLE }))
        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(10.5))
        .text_color(rgb(if active {
            ACCENT_FOREGROUND
        } else {
            MUTED_FOREGROUND
        }))
        .on_click(on_click)
        .child(label)
}
