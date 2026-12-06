//! Visio-inspired Shapes stencil pane, canvas viewport, page tab strip, and bottom status/zoom bar.

mod viewport;

use flow_core::{DEFAULT_MAX_COLS_PER_PAGE, Point, StepKind, split_flow_pages};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    canvas, div, px, rgb, svg,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::icons::{
    ICON_CHEVRON_LEFT, ICON_CHEVRON_RIGHT, ICON_FIT, ICON_LANE, ICON_MINIMAP, ICON_MINUS,
    ICON_PLUS, shape_icon_svg, svg_icon,
};
use super::state::{EditorMode, PageViewMode, PaneVisibility};
use super::{FlowchartEditor, ToggleMinimap, ZoomFit, ZoomIn, ZoomOut};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    CARD_FOREGROUND, CTRL_MD, CTRL_SM, CTRL_XS, DESTRUCTIVE, FOREGROUND, HOVER, ICON_MD, ICON_SM,
    ICON_STENCIL, MUTED_FOREGROUND, PAGE_TAB_HEIGHT, PANE_HEADER_HEIGHT, PRIMARY, RADIUS_SM,
    RADIUS_XS, SHAPES_PANE_WIDTH, SHAPES_RAIL_WIDTH, SIDEBAR, SIDEBAR_BORDER, SIDEBAR_FOREGROUND,
    SIDEBAR_HEADER, SLIDER_TRACK, SPACE_1, SPACE_1_5, SPACE_2, SPACE_2_5, SPACE_3,
    STATUS_BAR_HEIGHT, STENCIL_BANNER_HEIGHT, TYPE_NUMERIC, TYPE_PANE_TITLE, TYPE_RIBBON_ITEM,
    TYPE_SECTION, font_features_tabular, typeset,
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

    /// Render the collapsible Visio-style `Shapes` stencil pane on the left.
    pub(super) fn render_palette(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.shapes_pane().is_expanded() {
            return v_flex()
                .w(px(SHAPES_RAIL_WIDTH))
                .h_full()
                .py(px(SPACE_1_5))
                .gap(px(SPACE_1))
                .items_center()
                .bg(rgb(SIDEBAR))
                .border_r_1()
                .border_color(rgb(SIDEBAR_BORDER))
                .child(
                    div()
                        .id("shapes-expand-rail")
                        .w(px(36.0))
                        .h(px(28.0))
                        .rounded(px(RADIUS_XS))
                        .hover(|s| s.bg(rgb(HOVER)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .tooltip(|window, cx| Tooltip::new("Expand Shapes").build(window, cx))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update_chrome(|chrome| {
                                chrome.shapes_pane = PaneVisibility::Expanded;
                            });
                            cx.notify();
                        }))
                        .child(svg_icon(ICON_CHEVRON_RIGHT, ICON_MD, MUTED_FOREGROUND)),
                )
                .child(div().w(px(28.0)).h(px(1.0)).bg(rgb(BORDER_SUBTLE)))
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
                .into_any_element();
        }

        v_flex()
            .w(px(SHAPES_PANE_WIDTH))
            .h_full()
            .bg(rgb(SIDEBAR))
            .border_r_1()
            .border_color(rgb(SIDEBAR_BORDER))
            .child(
                h_flex()
                    .w_full()
                    .h(px(PANE_HEADER_HEIGHT))
                    .px(px(SPACE_3))
                    .items_center()
                    .justify_between()
                    .child(typeset(TYPE_PANE_TITLE, "Shapes"))
                    .child(
                        div()
                            .id("shapes-collapse-btn")
                            .w(px(CTRL_SM))
                            .h(px(CTRL_SM))
                            .rounded(px(RADIUS_XS))
                            .hover(|s| s.bg(rgb(HOVER)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(|window, cx| Tooltip::new("Collapse Shapes").build(window, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update_chrome(|chrome| {
                                    chrome.shapes_pane = PaneVisibility::Collapsed;
                                });
                                cx.notify();
                            }))
                            .child(svg_icon(ICON_CHEVRON_LEFT, ICON_MD, MUTED_FOREGROUND)),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(px(STENCIL_BANNER_HEIGHT))
                    .px(px(SPACE_3))
                    .items_center()
                    .bg(rgb(SIDEBAR_HEADER))
                    .border_y_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(typeset(TYPE_SECTION, "Basic Flowchart Shapes")),
            )
            .child(
                v_flex().p(px(SPACE_2)).gap(px(SPACE_1_5)).children(
                    StepKind::STENCIL
                        .chunks(2)
                        .enumerate()
                        .map(|(row_idx, pair)| {
                            h_flex()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "palette-row-{row_idx}"
                                ))))
                                .w_full()
                                .gap(px(SPACE_1_5))
                                .children(pair.iter().copied().map(|kind| {
                                    let is_active = self.quick_kind.is_same_shape(kind);
                                    let icon_svg = shape_icon_svg(kind);
                                    let tooltip = kind.label();
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "palette-{kind:?}"
                                        ))))
                                        .flex_1()
                                        .h(px(64.0))
                                        .px(px(SPACE_1_5))
                                        .py(px(SPACE_1_5))
                                        .rounded(px(RADIUS_SM))
                                        .border_1()
                                        .border_color(rgb(if is_active {
                                            ACCENT_BORDER
                                        } else {
                                            BORDER_SUBTLE
                                        }))
                                        .bg(rgb(if is_active { ACCENT } else { CARD }))
                                        .hover(move |s| {
                                            s.bg(rgb(if is_active { ACCENT } else { HOVER }))
                                        })
                                        .cursor_grab()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(SPACE_1))
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(tooltip).build(window, cx)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                move |this, event: &MouseDownEvent, window, cx| {
                                                    this.begin_palette_shape_drag(
                                                        kind, event, window, cx,
                                                    );
                                                },
                                            ),
                                        )
                                        .child(
                                            svg()
                                                .data(icon_svg.as_bytes())
                                                .size(px(28.0))
                                                .text_color(rgb(if is_active {
                                                    ACCENT_FOREGROUND
                                                } else {
                                                    SIDEBAR_FOREGROUND
                                                })),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(TYPE_RIBBON_ITEM.size))
                                                .line_height(px(TYPE_RIBBON_ITEM.line_height))
                                                .font_weight(if is_active {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(rgb(if is_active {
                                                    ACCENT_FOREGROUND
                                                } else {
                                                    SIDEBAR_FOREGROUND
                                                }))
                                                .child(kind.label()),
                                        )
                                }))
                        }),
                ),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(px(STENCIL_BANNER_HEIGHT))
                    .px(px(SPACE_3))
                    .items_center()
                    .bg(rgb(SIDEBAR_HEADER))
                    .border_y_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(typeset(TYPE_SECTION, "Cross-Functional Shapes")),
            )
            .child(
                v_flex().flex_1().p(px(SPACE_2)).gap(px(SPACE_1_5)).child(
                    div()
                        .id("palette-swimlane")
                        .w_full()
                        .h(px(46.0))
                        .px(px(SPACE_2_5))
                        .rounded(px(RADIUS_SM))
                        .border_1()
                        .border_color(rgb(BORDER_SUBTLE))
                        .bg(rgb(CARD))
                        .hover(|s| s.bg(rgb(HOVER)))
                        .cursor_grab()
                        .flex()
                        .items_center()
                        .gap(px(SPACE_2))
                        .tooltip(|window, cx| {
                            Tooltip::new("Drag between lanes or click to insert Swimlane")
                                .build(window, cx)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                this.begin_palette_lane_drag(event, window, cx);
                            }),
                        )
                        .child(svg_icon(ICON_LANE, 20.0, SIDEBAR_FOREGROUND))
                        .child(
                            div()
                                .text_size(px(TYPE_RIBBON_ITEM.size))
                                .line_height(px(TYPE_RIBBON_ITEM.line_height))
                                .text_color(rgb(SIDEBAR_FOREGROUND))
                                .child("Swimlane"),
                        ),
                ),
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
        let counts = format!(
            "{} swimlanes  ·  {} shapes  ·  {} connectors",
            self.flow().lanes.len(),
            self.flow().steps.len(),
            self.flow().lines.len(),
        );
        let zoom_pct = format!("{}%", (self.camera.zoom * 100.0).round() as i32);
        let slider_ratio = ((self.camera.zoom - 0.25) / 2.25).clamp(0.0, 1.0);
        let thumb_left = (slider_ratio * 84.0) as f32;
        let slider_entity = cx.entity().downgrade();
        let show_minimap = self.show_minimap();
        let page_count = split_flow_pages(self.flow(), DEFAULT_MAX_COLS_PER_PAGE)
            .len()
            .max(1);
        let active_page = self.page_view_mode();
        let page_indicator = match (page_count, active_page) {
            (1, _) => "Page 1 of 1".to_owned(),
            (n, PageViewMode::All) => format!("All ({n} pages)"),
            (n, PageViewMode::Page(idx)) => format!("Page {} of {n}", (idx + 1).min(n)),
        };

        let mut tabs = h_flex().h_full().items_end().gap(px(SPACE_1));
        if page_count <= 1 {
            tabs = tabs.child(page_tab_item(
                "page-tab-single",
                "Flowchart".to_owned(),
                true,
                cx.listener(|this, _, _, cx| {
                    this.set_page_view(PageViewMode::All, cx);
                }),
            ));
        } else {
            tabs = tabs.child(page_tab_item(
                "page-tab-all",
                "All".to_owned(),
                active_page == PageViewMode::All,
                cx.listener(|this, _, _, cx| {
                    this.set_page_view(PageViewMode::All, cx);
                }),
            ));
            for idx in 0..page_count {
                tabs = tabs.child(page_tab_item(
                    format!("page-tab-{idx}"),
                    format!("Page {}", idx + 1),
                    active_page == PageViewMode::Page(idx),
                    cx.listener(move |this, _, _, cx| {
                        this.set_page_view(PageViewMode::Page(idx), cx);
                    }),
                ));
            }
        }

        v_flex()
            .w_full()
            .bg(rgb(BACKGROUND))
            .child(
                h_flex()
                    .w_full()
                    .h(px(PAGE_TAB_HEIGHT))
                    .px(px(SPACE_2_5))
                    .items_center()
                    .justify_between()
                    .bg(rgb(BACKGROUND))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(tabs)
                    .child(
                        div()
                            .text_size(px(TYPE_RIBBON_ITEM.size))
                            .line_height(px(TYPE_RIBBON_ITEM.line_height))
                            .text_color(rgb(msg_color))
                            .child(msg_text),
                    ),
            )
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
                            .gap(px(SPACE_3_5_PX))
                            .items_center()
                            .child(typeset(TYPE_NUMERIC, page_indicator))
                            .child(typeset(TYPE_NUMERIC, counts)),
                    )
                    .child(
                        h_flex()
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
                            ),
                    ),
            )
    }
}

const SPACE_3_5_PX: f32 = crate::theme::SPACE_3_5;

fn page_tab_item(
    id: impl Into<SharedString>,
    label: String,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    v_flex()
        .id(ElementId::Name(id.into()))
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
        .on_click(on_click)
        .child(
            div()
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
        )
}
