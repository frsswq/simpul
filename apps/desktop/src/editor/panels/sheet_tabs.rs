//! Bottom multi-sheet tab strip with scroll tracking, inline tab rename, and drag-to-reorder.

use std::cell::Cell;

use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, point, px, rgb,
};
use gpui_component::Sizable as _;
use gpui_component::input::Textarea;
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::icons::{ICON_PLUS, svg_icon};
use super::super::state::{
    CONTEXT_MENU_SLOT, EditorMode, sheet_tab_drop_target_index, sheet_tab_edge_scroll_delta,
    sheet_tab_insert_index_at, should_show_sheet_tab_tooltips,
};
use crate::theme::{
    ACCENT, BACKGROUND, BORDER, BORDER_SUBTLE, CARD, CARD_FOREGROUND, HOVER, ICON_SM,
    MUTED_FOREGROUND, PAGE_TAB_HEIGHT, PRIMARY, RADIUS_XS, RING, SPACE_1, SPACE_2_5, SPACE_3,
    TYPE_RIBBON_ITEM,
};

/// Height of the inline sheet tab rename box (matches the tab height).
const SHEET_TAB_EDIT_H: f32 = 23.0;

/// Sheet tab strip scroll state: the scroll handle and the tab index last scrolled into view.
pub(in crate::editor) struct SheetTabScroll {
    handle: ScrollHandle,
    shown: Cell<Option<usize>>,
}

impl Default for SheetTabScroll {
    fn default() -> Self {
        Self {
            handle: ScrollHandle::new(),
            shown: Cell::new(None),
        }
    }
}

impl SheetTabScroll {
    pub(in crate::editor) fn reset_shown(&self) {
        self.shown.set(None);
    }

    /// Update edge auto-scroll and return the drop gap (`0..=sheet_count`) for `screen_pos`,
    /// or `None` when the pointer is outside the tab strip.
    pub(in crate::editor) fn update_drag_target(
        &self,
        sheet_count: usize,
        screen_pos: gpui::Point<gpui::Pixels>,
    ) -> Option<usize> {
        let bounds = self.handle.bounds();
        let left = f64::from(bounds.left());
        let right = f64::from(bounds.right());
        let top = f64::from(bounds.top());
        let bottom = f64::from(bounds.bottom());
        if right - left <= 1.0 || bottom - top <= 1.0 {
            return None;
        }
        let sx = f64::from(screen_pos.x);
        let sy = f64::from(screen_pos.y);
        if sx < left - 24.0 || sx > right + 24.0 || sy < top - 18.0 || sy > bottom + 18.0 {
            return None;
        }
        let max_x = f64::from(self.handle.max_offset().x).max(0.0);
        if max_x > 0.5 {
            let delta_x = sheet_tab_edge_scroll_delta(left, right, sx);
            if delta_x.abs() > 0.01 {
                let cur = self.handle.offset();
                let next_x = (f64::from(cur.x) + delta_x).clamp(-max_x, 0.0);
                self.handle.set_offset(point(px(next_x as f32), cur.y));
            }
        }
        let offset_x = f64::from(self.handle.offset().x);
        let content_x = sx - offset_x;
        let mids: Vec<f64> = (0..sheet_count)
            .filter_map(|i| {
                self.handle
                    .bounds_for_item(i)
                    .map(|b| f64::from(b.center().x))
            })
            .collect();
        if mids.len() != sheet_count {
            return None;
        }
        Some(sheet_tab_insert_index_at(&mids, content_x))
    }

    /// Compute the strip-local X coordinate for the vertical drop marker at gap `insert_index`.
    fn drop_marker_local_x(&self, sheet_count: usize, insert_index: usize) -> Option<f32> {
        let bounds = self.handle.bounds();
        let strip_left = f64::from(bounds.left());
        let strip_w = f64::from(bounds.size.width);
        if strip_w <= 2.0 || sheet_count == 0 || insert_index > sheet_count {
            return None;
        }
        let content_x = if insert_index == 0 {
            f64::from(self.handle.bounds_for_item(0)?.left())
        } else if insert_index == sheet_count {
            f64::from(self.handle.bounds_for_item(sheet_count - 1)?.right())
        } else {
            let prev = self.handle.bounds_for_item(insert_index - 1)?;
            let next = self.handle.bounds_for_item(insert_index)?;
            f64::midpoint(f64::from(prev.right()), f64::from(next.left()))
        };
        let screen_x = content_x + f64::from(self.handle.offset().x);
        let local_x = (screen_x - strip_left - 1.0).clamp(0.0, (strip_w - 2.0).max(0.0));
        Some(local_x as f32)
    }
}

/// Slot holding the sheet tab strip scroll state.
pub(in crate::editor) static SHEET_TAB_SCROLL_SLOT: Slot<SheetTabScroll> = Slot::new();

impl FlowchartEditor {
    /// Render the bottom scrollable sheet tab bar with inline rename, drag drop marker, and `+`.
    pub(super) fn render_sheet_tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let editing_tab = self.mode.editing_sheet_tab();
        let dragging_tab = match self.mode {
            EditorMode::DraggingSheetTab {
                from_index,
                insert_index,
                moved: true,
                ..
            } => Some((from_index, insert_index)),
            _ => None,
        };
        let is_tab_drag_mode = matches!(self.mode, EditorMode::DraggingSheetTab { .. });
        let show_tab_tooltips =
            !is_tab_drag_mode && should_show_sheet_tab_tooltips(self.slots.get(&CONTEXT_MENU_SLOT));
        let mut tab_strip = h_flex()
            .id("sheet-tabs-scroll")
            .w_full()
            .h_full()
            .overflow_x_scroll()
            .items_end()
            .gap(px(SPACE_1));
        let mut drop_marker_x: Option<f32> = None;
        // Keep the active tab in view when it changes (switch, add, duplicate, move, startup),
        // without fighting manual edge auto-scroll during a sheet tab drag.
        if let Some(scroll) = self.slots.get(&SHEET_TAB_SCROLL_SLOT) {
            if !is_tab_drag_mode && scroll.shown.get() != Some(self.active_sheet) {
                scroll.handle.scroll_to_item(self.active_sheet);
                scroll.shown.set(Some(self.active_sheet));
            }
            if let Some((from_idx, Some(gap))) = dragging_tab
                && sheet_tab_drop_target_index(self.sheets.len(), from_idx, gap).is_some()
            {
                drop_marker_x = scroll.drop_marker_local_x(self.sheets.len(), gap);
            }
            tab_strip = tab_strip.track_scroll(&scroll.handle);
        }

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
                        .h(px(SHEET_TAB_EDIT_H))
                        .bg(rgb(CARD))
                        .border_1()
                        .border_color(rgb(RING))
                        .rounded(px(RADIUS_XS))
                        .relative()
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            // The small editor puts its first line at its top edge and reserves
                            // 16 px below, so place it to center one line in the box and let the
                            // box clip the unused reserve.
                            Textarea::new(&self.inline_editor)
                                .xsmall()
                                .appearance(false)
                                .text_size(px(TYPE_RIBBON_ITEM.size))
                                .line_height(px(TYPE_RIBBON_ITEM.line_height))
                                .absolute()
                                .left(px(SPACE_1))
                                .right(px(SPACE_1))
                                .top(px(
                                    (SHEET_TAB_EDIT_H - 2.0 - TYPE_RIBBON_ITEM.line_height) * 0.5
                                ))
                                .h(px(TYPE_RIBBON_ITEM.line_height + 16.0)),
                        ),
                );
            } else {
                let is_dragged = dragging_tab.is_some_and(|(from, _)| from == idx);
                tab_strip = tab_strip.child(sheet_tab_item(
                    format!("sheet-tab-{idx}"),
                    sheet.name.clone(),
                    is_active,
                    is_dragged,
                    show_tab_tooltips,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.switch_sheet(idx, window, cx);
                            this.begin_inline_sheet_rename(idx, window, cx);
                        } else {
                            this.switch_sheet(idx, window, cx);
                            if this.sheets.len() >= 2 {
                                this.mode = EditorMode::DraggingSheetTab {
                                    from_index: idx,
                                    start_screen_x: f64::from(event.position.x),
                                    insert_index: None,
                                    moved: false,
                                };
                                cx.notify();
                            }
                        }
                    }),
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.open_sheet_tab_context_menu(idx, event.position, window, cx);
                    }),
                ));
            }
        }

        let tab_strip_shell = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(tab_strip)
            .children(drop_marker_x.map(|marker_x| {
                div()
                    .absolute()
                    .left(px(marker_x))
                    .top(px(2.0))
                    .bottom(px(2.0))
                    .w(px(2.5))
                    .rounded(px(1.0))
                    .bg(rgb(PRIMARY))
            }));

        let pinned_controls = h_flex()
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

        h_flex()
            .w_full()
            .h(px(PAGE_TAB_HEIGHT))
            .px(px(SPACE_2_5))
            .gap(px(SPACE_1))
            .items_center()
            .bg(rgb(BACKGROUND))
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(tab_strip_shell)
            .child(pinned_controls)
            .into_any_element()
    }
}

fn sheet_tab_item(
    id: impl Into<SharedString>,
    label: String,
    active: bool,
    dragged: bool,
    show_tooltip: bool,
    on_left_down: impl Fn(&MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    on_right_down: impl Fn(&MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let tooltip_text = format!(
        "{label} · Click to switch · Drag to reorder · Double-click to rename · Right-click for options"
    );
    let mut tab = v_flex()
        .id(ElementId::Name(id.into()))
        .flex_shrink_0()
        .max_w(px(180.0))
        .h(px(23.0))
        .px(px(SPACE_3))
        .bg(rgb(if dragged {
            ACCENT
        } else if active {
            CARD
        } else {
            BACKGROUND
        }))
        .border_x_1()
        .border_t_1()
        .border_color(rgb(if dragged {
            RING
        } else if active {
            BORDER
        } else {
            BORDER_SUBTLE
        }))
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
