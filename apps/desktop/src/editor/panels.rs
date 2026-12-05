//! Visio-inspired Shapes stencil pane, canvas viewport, page tab strip, and bottom status/zoom bar.

use flow_core::{Point, Rect, StepKind, step_toward};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    canvas, div, px, rgb, svg,
};
use gpui_component::input::Textarea;
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::icons::{
    ICON_CHEVRON_LEFT, ICON_CHEVRON_RIGHT, ICON_FIT, ICON_MINIMAP, ICON_MINUS, ICON_PLUS,
    ICON_SHAPES, shape_icon_svg, svg_icon,
};
use super::state::{EditorMode, PaneVisibility};
use super::{FlowchartEditor, ToggleMinimap, ZoomFit, ZoomIn, ZoomOut};
use crate::paint::{CanvasPaintState, paint_canvas};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    CARD_FOREGROUND, CTRL_SM, CTRL_XS, DESTRUCTIVE, FOREGROUND, HOVER, ICON_MD, ICON_SM,
    MUTED_FOREGROUND, PAGE_TAB_HEIGHT, PANE_HEADER_HEIGHT, PRIMARY, RADIUS_SM, RADIUS_XS, RING,
    SHAPES_PANE_WIDTH, SHAPES_RAIL_WIDTH, SIDEBAR, SIDEBAR_BORDER, SIDEBAR_FOREGROUND,
    SIDEBAR_HEADER, SLIDER_TRACK, SPACE_1, SPACE_1_5, SPACE_2, SPACE_2_5, SPACE_3,
    STATUS_BAR_HEIGHT, STENCIL_BANNER_HEIGHT, TYPE_CAPTION, TYPE_NUMERIC, TYPE_PANE_TITLE,
    TYPE_RIBBON_ITEM, TYPE_SECTION, font_features_tabular, shadow_popover, typeset,
};

impl FlowchartEditor {
    /// Render the collapsible Visio-style `Shapes` stencil pane on the left.
    pub(super) fn render_palette(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.shapes_pane().is_expanded() {
            return v_flex()
                .w(px(SHAPES_RAIL_WIDTH))
                .h_full()
                .py(px(SPACE_1_5))
                .gap(px(SPACE_1_5))
                .items_center()
                .bg(rgb(BACKGROUND))
                .border_r_1()
                .border_color(rgb(SIDEBAR_BORDER))
                .child(
                    div()
                        .id("shapes-expand-rail")
                        .w(px(CTRL_SM))
                        .h(px(CTRL_SM))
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
                .child(
                    div()
                        .id("shapes-expand-icon")
                        .w(px(CTRL_SM))
                        .h(px(CTRL_SM))
                        .rounded(px(RADIUS_XS))
                        .hover(|s| s.bg(rgb(HOVER)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .tooltip(|window, cx| Tooltip::new("Shapes").build(window, cx))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update_chrome(|chrome| {
                                chrome.shapes_pane = PaneVisibility::Expanded;
                            });
                            cx.notify();
                        }))
                        .child(svg_icon(ICON_SHAPES, ICON_MD, PRIMARY)),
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
                v_flex()
                    .flex_1()
                    .p(px(SPACE_2))
                    .gap(px(SPACE_1_5))
                    .children(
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
                                                    if this.mode.is_editing() {
                                                        let value = this
                                                            .inline_editor
                                                            .read(cx)
                                                            .value()
                                                            .to_string();
                                                        this.commit_inline_edit(
                                                            Some(value),
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                    this.quick_kind = kind;
                                                    this.mode = EditorMode::DraggingPaletteShape {
                                                        kind,
                                                        start_screen: Point::new(
                                                            f64::from(event.position.x),
                                                            f64::from(event.position.y),
                                                        ),
                                                        cursor_world: None,
                                                        dragged: false,
                                                    };
                                                    cx.notify();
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
                div()
                    .w_full()
                    .px(px(SPACE_3))
                    .py(px(SPACE_2))
                    .border_t_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(typeset(
                        TYPE_CAPTION,
                        "Drag onto page or hover for AutoConnect.",
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_canvas_viewport(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let live = self.live_flow();
        let camera = self.camera;
        let selection = self.selection.clone();
        let editing_step = self.mode.editing_step_id().map(str::to_owned);
        let hovered_step = self.hover.step_id().map(str::to_owned);
        let hovered_arrow = self.hover.arrow().map(|(id, side)| (id.to_owned(), side));
        let autoconnect_target = hovered_arrow
            .as_ref()
            .and_then(|(step_id, side)| step_toward(&live, step_id, *side).map(|s| s.id.clone()));
        let connection_preview = self.build_connection_preview(&live);
        let marquee_world = match &self.mode {
            EditorMode::MarqueeSelect {
                start_world,
                current_world,
                ..
            } => Some(Rect::new(
                start_world.x.min(current_world.x),
                start_world.y.min(current_world.y),
                (start_world.x - current_world.x).abs(),
                (start_world.y - current_world.y).abs(),
            )),
            _ => None,
        };
        let palette_ghost = match &self.mode {
            EditorMode::DraggingPaletteShape {
                kind,
                cursor_world: Some(pt),
                dragged: true,
                ..
            } => Some((*kind, *pt)),
            _ => None,
        };
        let live_bend_drag = match &self.mode {
            EditorMode::DraggingBend {
                line_id, live_path, ..
            } => Some((line_id.clone(), live_path.clone())),
            _ => None,
        };
        let show_minimap = self.show_minimap();
        let show_rulers = self.show_rulers();
        let show_grid = self.show_grid();
        let view_entity = cx.entity().downgrade();

        let inline_overlay = editing_step.as_deref().and_then(|step_id| {
            let step = live.steps.iter().find(|s| s.id == step_id)?;
            Some(camera.world_rect_to_local(step.rect()))
        });

        div()
            .id("flowchart-canvas-viewport")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_canvas_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_canvas_mouse_down))
            .on_scroll(cx.listener(Self::on_canvas_scroll_wheel))
            .child(
                canvas(
                    move |bounds, _window, cx| {
                        let _ = view_entity.update(cx, |this, _cx| {
                            this.canvas_bounds = bounds;
                            if this.needs_initial_fit
                                && f64::from(bounds.size.width) > 40.0
                                && f64::from(bounds.size.height) > 40.0
                            {
                                this.needs_initial_fit = false;
                                this.fit_view();
                            }
                        });
                        bounds
                    },
                    move |bounds, _, window, cx| {
                        let paint_state = CanvasPaintState {
                            flow: &live,
                            camera,
                            selection: &selection,
                            editing_step: editing_step.as_deref(),
                            hovered_step: hovered_step.as_deref(),
                            hovered_arrow: hovered_arrow
                                .as_ref()
                                .map(|(id, side)| (id.as_str(), *side)),
                            autoconnect_target: autoconnect_target.as_deref(),
                            connection_preview: connection_preview.clone(),
                            marquee_world,
                            palette_ghost,
                            live_bend_drag: live_bend_drag
                                .as_ref()
                                .map(|(id, path)| (id.as_str(), path.clone())),
                            show_minimap,
                            show_rulers,
                            show_grid,
                        };
                        paint_canvas(bounds, &paint_state, window, cx);
                    },
                )
                .size_full(),
            )
            .children(inline_overlay.map(|rect| {
                let pad = f64::from(SPACE_1);
                div()
                    .absolute()
                    .left(px((rect.x + pad) as f32))
                    .top(px((rect.y + pad) as f32))
                    .w(px((rect.width - pad * 2.0).max(80.0) as f32))
                    .h(px((rect.height - pad * 2.0).max(36.0) as f32))
                    .bg(rgb(CARD))
                    .rounded(px(RADIUS_SM))
                    .border_2()
                    .border_color(rgb(RING))
                    .shadow(shadow_popover())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        Textarea::new(&self.inline_editor)
                            .appearance(false)
                            .h_full(),
                    )
            }))
    }

    /// Render the Visio-style bottom page tab strip and status/zoom bar.
    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (msg_text, msg_color) = match self.status() {
            Some(s) if s.is_error => (s.text.clone(), DESTRUCTIVE),
            Some(s) => (s.text.clone(), MUTED_FOREGROUND),
            None => (
                "Space+Drag to pan  ·  Scroll to zoom  ·  Double-click shape to edit".to_owned(),
                MUTED_FOREGROUND,
            ),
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
        let show_minimap = self.show_minimap();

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
                    .child(
                        h_flex().h_full().items_end().gap(px(SPACE_1)).child(
                            v_flex()
                                .h(px(23.0))
                                .px(px(SPACE_3))
                                .bg(rgb(CARD))
                                .border_x_1()
                                .border_t_1()
                                .border_color(rgb(BORDER))
                                .justify_between()
                                .items_center()
                                .pt(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(TYPE_RIBBON_ITEM.size))
                                        .line_height(px(TYPE_RIBBON_ITEM.line_height))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(CARD_FOREGROUND))
                                        .child("Flowchart"),
                                )
                                .child(div().w_full().h(px(2.5)).bg(rgb(PRIMARY))),
                        ),
                    )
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
                            .child(typeset(TYPE_NUMERIC, "Page 1 of 1"))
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
                                    .relative()
                                    .w(px(90.0))
                                    .h(px(14.0))
                                    .flex()
                                    .items_center()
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
