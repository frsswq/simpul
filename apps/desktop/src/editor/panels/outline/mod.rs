//! Collapsible, resizable right outline sidebar listing the active sheet's flowchart steps
//! from start to finish in logical execution order, with live two-way sync against the canvas.

mod actions;
mod fields;
mod row;

use std::cell::RefCell;

use gpui::{
    AnyElement, AppContext as _, Context, CursorStyle, FontWeight, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, ParentElement as _, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px, rgb,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::icons::{ICON_CLOSE, ICON_OUTLINE, svg_icon};
use super::super::state::{
    EditorMode, OUTLINE_SIDEBAR_SLOT, OutlineInteraction, OutlineSidebarState,
};
use crate::theme::{
    ACCENT_BORDER, BACKGROUND, BORDER_SUBTLE, FOREGROUND, HOVER, ICON_SM, MUTED_FOREGROUND,
    RADIUS_SM, SIDEBAR, SIDEBAR_BORDER, SPACE_1, SPACE_1_5, SPACE_2, SPACE_3, TYPE_CAPTION,
    TYPE_CONTROL, TYPE_LABEL, TYPE_NUMERIC, font_features_tabular,
};

/// GPUI widgets for the right outline sidebar stored in `StateSlots` (zero flat fields on editor).
pub(in crate::editor) struct OutlineUiWidgets {
    pub input: gpui::Entity<InputState>,
    pub scroll: ScrollHandle,
    pub shown_step: RefCell<Option<String>>,
    /// Maps each rendered child index in `outline-list-scroll` to its `step_id` (`None` for section headers).
    pub row_items: RefCell<Vec<Option<String>>>,
    _subscription: Subscription,
}

impl OutlineUiWidgets {
    /// Resolve the outline row `step_id` under `screen_pos` during a vertical drag-to-swap,
    /// returning `None` when outside the list bounds or over `exclude_step_id`.
    pub(super) fn hit_swap_target(
        &self,
        screen_pos: gpui::Point<gpui::Pixels>,
        exclude_step_id: &str,
    ) -> Option<String> {
        let bounds = self.scroll.bounds();
        let left = f64::from(bounds.left());
        let right = f64::from(bounds.right());
        let top = f64::from(bounds.top());
        let bottom = f64::from(bounds.bottom());
        if right - left <= 1.0 || bottom - top <= 1.0 {
            return None;
        }
        let sx = f64::from(screen_pos.x);
        let sy = f64::from(screen_pos.y);
        if sx < left - 16.0 || sx > right + 16.0 || sy < top - 8.0 || sy > bottom + 8.0 {
            return None;
        }
        let content_y = sy - f64::from(self.scroll.offset().y);
        let items = self.row_items.borrow();
        for (idx, entry) in items.iter().enumerate() {
            let Some(step_id) = entry.as_deref() else {
                continue;
            };
            if let Some(item_bounds) = self.scroll.bounds_for_item(idx) {
                let iy0 = f64::from(item_bounds.top());
                let iy1 = f64::from(item_bounds.bottom());
                if content_y >= iy0 && content_y <= iy1 {
                    return (step_id != exclude_step_id).then(|| step_id.to_owned());
                }
            }
        }
        None
    }
}

pub(in crate::editor) static OUTLINE_UI_SLOT: Slot<OutlineUiWidgets> = Slot::new();

impl FlowchartEditor {
    /// Initialize outline sidebar state and GPUI widgets in `StateSlots`.
    pub(in crate::editor) fn init_outline_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots
            .insert(&OUTLINE_SIDEBAR_SLOT, OutlineSidebarState::default());
        let input = cx.new(|cx| InputState::new(window, cx));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if !this.outline_is_editing_text() {
                    return;
                }
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let val = state.read(cx).value().to_string();
                    this.commit_outline_text_edit(val, window, cx);
                }
            },
        );
        self.slots.insert(
            &OUTLINE_UI_SLOT,
            OutlineUiWidgets {
                input,
                scroll: ScrollHandle::new(),
                shown_step: RefCell::new(None),
                row_items: RefCell::new(Vec::new()),
                _subscription: subscription,
            },
        );
    }

    /// Render the collapsible, resizable right outline sidebar when expanded.
    pub(in crate::editor) fn render_outline_sidebar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.slots.get(&OUTLINE_SIDEBAR_SLOT)?;
        if !state.is_open() {
            return None;
        }
        let sidebar_width = state.width;
        let interaction = state.interaction.clone();
        let resizing = matches!(self.mode, EditorMode::ResizingOutlineSidebar { .. });
        let outline = self.cached_outline();
        let flow = self.flow();
        let total_steps = flow.steps.len();

        // Sync canvas selection -> sidebar scroll once per selection change.
        let active_step_id = self
            .single_selected_step_id()
            .or_else(|| self.selected_document());
        let mut list = v_flex()
            .id("outline-list-scroll")
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .overflow_y_scroll();

        if let Some(ui) = self.slots.get(&OUTLINE_UI_SLOT) {
            if let Some(ref sel_id) = active_step_id {
                let needs_scroll = ui.shown_step.borrow().as_deref() != Some(sel_id.as_str());
                if needs_scroll {
                    let child_idx = outline
                        .steps
                        .iter()
                        .position(|r| r.step_id == *sel_id)
                        .or_else(|| {
                            outline
                                .disconnected
                                .iter()
                                .position(|r| r.step_id == *sel_id)
                                .map(|j| outline.steps.len() + 1 + j)
                        });
                    if let Some(idx) = child_idx {
                        ui.scroll.scroll_to_item(idx);
                    }
                    *ui.shown_step.borrow_mut() = Some(sel_id.clone());
                }
            } else {
                *ui.shown_step.borrow_mut() = None;
            }
            list = list.track_scroll(&ui.scroll);
        }

        let mut rendered_items: Vec<Option<String>> = Vec::new();
        if total_steps == 0 {
            list = list.child(
                v_flex()
                    .w_full()
                    .py(px(24.0))
                    .px(px(SPACE_3))
                    .items_center()
                    .gap(px(SPACE_1))
                    .child(
                        div()
                            .text_size(px(TYPE_CONTROL.size))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(FOREGROUND))
                            .child("No steps yet"),
                    )
                    .child(
                        div()
                            .text_size(px(TYPE_LABEL.size))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child("Drag shapes onto the canvas to build this flowchart."),
                    ),
            );
        } else {
            for row_data in &outline.steps {
                if let Some(card) = self.render_outline_row(row_data, &interaction, false, cx) {
                    rendered_items.push(Some(row_data.step_id.clone()));
                    list = list.child(card);
                }
            }

            if !outline.disconnected.is_empty() {
                rendered_items.push(None);
                list = list.child(
                    h_flex()
                        .w_full()
                        .px(px(SPACE_2))
                        .py(px(SPACE_1))
                        .bg(rgb(BACKGROUND))
                        .border_b_1()
                        .border_color(rgb(BORDER_SUBTLE))
                        .items_center()
                        .gap(px(SPACE_1_5))
                        .child(
                            div()
                                .text_size(px(TYPE_CAPTION.size))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(MUTED_FOREGROUND))
                                .child(SharedString::from(format!(
                                    "DISCONNECTED ({})",
                                    outline.disconnected.len()
                                ))),
                        ),
                );
                for row_data in &outline.disconnected {
                    if let Some(card) = self.render_outline_row(row_data, &interaction, true, cx) {
                        rendered_items.push(Some(row_data.step_id.clone()));
                        list = list.child(card);
                    }
                }
            }
        }
        if let Some(ui) = self.slots.get(&OUTLINE_UI_SLOT) {
            *ui.row_items.borrow_mut() = rendered_items;
        }

        let header = h_flex()
            .w_full()
            .h(px(34.0))
            .flex_shrink_0()
            .px(px(SPACE_2))
            .bg(rgb(BACKGROUND))
            .border_b_1()
            .border_color(rgb(BORDER_SUBTLE))
            .items_center()
            .justify_between()
            .gap(px(SPACE_1_5))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1_5))
                    .child(svg_icon(ICON_OUTLINE, ICON_SM, MUTED_FOREGROUND))
                    .child(
                        div()
                            .text_size(px(TYPE_CONTROL.size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(FOREGROUND))
                            .child("Outline"),
                    )
                    .child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(RADIUS_SM))
                            .bg(rgb(SIDEBAR))
                            .border_1()
                            .border_color(rgb(BORDER_SUBTLE))
                            .text_size(px(TYPE_NUMERIC.size))
                            .font_features(font_features_tabular())
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child(SharedString::from(format!("{total_steps}"))),
                    ),
            )
            .child(
                div()
                    .id("outline-close-btn")
                    .w(px(22.0))
                    .h(px(22.0))
                    .rounded(px(RADIUS_SM))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .tooltip(|window, cx| Tooltip::new("Collapse Outline").build(window, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_outline_sidebar(window, cx);
                    }))
                    .child(svg_icon(ICON_CLOSE, 12.0, MUTED_FOREGROUND)),
            );

        let resize_handle = div()
            .id("outline-resize-handle")
            .w(px(5.0))
            .h_full()
            .flex_shrink_0()
            .cursor(CursorStyle::ResizeLeftRight)
            .bg(rgb(if resizing { ACCENT_BORDER } else { SIDEBAR }))
            .border_l_1()
            .border_color(rgb(if resizing {
                ACCENT_BORDER
            } else {
                SIDEBAR_BORDER
            }))
            .hover(|s| s.bg(rgb(ACCENT_BORDER)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    this.mode = EditorMode::ResizingOutlineSidebar {
                        start_screen_x: f64::from(event.position.x),
                        initial_width: sidebar_width,
                    };
                    cx.stop_propagation();
                    cx.notify();
                }),
            );

        let panel = h_flex()
            .id("outline-sidebar")
            .w(px(sidebar_width))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(SIDEBAR))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_popovers();
                    if matches!(
                        this.outline_interaction(),
                        OutlineInteraction::PickingRole { .. }
                            | OutlineInteraction::PickingType { .. }
                            | OutlineInteraction::AddingConnection { .. }
                    ) {
                        this.cancel_outline_interaction(window, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .child(resize_handle)
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .child(header)
                    .child(list),
            );

        Some(panel.into_any_element())
    }
}
