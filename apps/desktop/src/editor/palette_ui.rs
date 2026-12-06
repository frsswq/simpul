//! Searchable `CommandRegistry`-backed Command Palette overlay and local Drafts Library popover.

use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, rgb, rgba,
};
use gpui_component::input::Input;
use gpui_component::{h_flex, v_flex};
use simpul_kernel::CommandSpec;

use super::FlowchartEditor;
use super::icons::{ICON_LIBRARY, ICON_NEW, ICON_SEARCH, ICON_TRASH, svg_icon};
use super::state::{COMMAND_PALETTE_SLOT, CommandPaletteState, DRAFT_SLOT, ToolbarMenu};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD, DESTRUCTIVE,
    FOREGROUND, HOVER, ICON_MD, ICON_SM, MUTED_FOREGROUND, RADIUS_MD, RADIUS_SM, SPACE_0_5,
    SPACE_1, SPACE_1_5, SPACE_2, SPACE_2_5, TOOLBAR_HEIGHT, TYPE_CAPTION, TYPE_CONTROL, TYPE_LABEL,
    TYPE_SECTION, shadow_popover,
};

impl FlowchartEditor {
    /// Return commands from `CommandRegistry` filtered by the current palette search query.
    pub(super) fn filtered_commands(&self, cx: &Context<Self>) -> Vec<CommandSpec> {
        let query = self
            .palette_query_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let all = self.commands.all();
        if query.is_empty() {
            return all.to_vec();
        }
        all.iter()
            .copied()
            .filter(|spec| {
                spec.title.to_ascii_lowercase().contains(&query)
                    || spec.category.to_ascii_lowercase().contains(&query)
                    || spec.id.to_ascii_lowercase().contains(&query)
                    || spec
                        .shortcut
                        .is_some_and(|s| s.to_ascii_lowercase().contains(&query))
            })
            .collect()
    }

    /// Handle Up/Down/Escape navigation while the Command Palette is open.
    pub(super) fn handle_palette_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.filtered_commands(cx).len();
        match event.keystroke.key.as_str() {
            "escape" => {
                self.close_command_palette(window, cx);
                cx.stop_propagation();
            }
            "down" if count > 0 => {
                self.slots.update(&COMMAND_PALETTE_SLOT, |state| {
                    if let CommandPaletteState::Open { selected_index } = state {
                        *selected_index = (*selected_index + 1) % count;
                    }
                });
                cx.notify();
                cx.stop_propagation();
            }
            "up" if count > 0 => {
                self.slots.update(&COMMAND_PALETTE_SLOT, |state| {
                    if let CommandPaletteState::Open { selected_index } = state {
                        *selected_index = if *selected_index == 0 {
                            count - 1
                        } else {
                            *selected_index - 1
                        };
                    }
                });
                cx.notify();
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    /// Execute the currently highlighted command in the open Command Palette.
    pub(super) fn run_selected_palette_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filtered = self.filtered_commands(cx);
        let idx = match self.slots.get(&COMMAND_PALETTE_SLOT) {
            Some(CommandPaletteState::Open { selected_index }) => *selected_index,
            _ => 0,
        };
        if let Some(spec) = filtered.get(idx).or_else(|| filtered.first()) {
            let id = spec.id;
            self.execute_command(id, window, cx);
        } else {
            self.close_command_palette(window, cx);
        }
    }

    /// Render the floating searchable Command Palette modal (`Ctrl+K` / `Ctrl+Shift+P`).
    pub(super) fn render_command_palette(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let selected_index = match self.slots.get(&COMMAND_PALETTE_SLOT) {
            Some(CommandPaletteState::Open { selected_index }) => *selected_index,
            _ => return None,
        };
        let filtered = self.filtered_commands(cx);
        let clamped_selected = if filtered.is_empty() {
            0
        } else {
            selected_index.min(filtered.len() - 1)
        };

        let mut list = v_flex()
            .id("command-palette-list")
            .w_full()
            .max_h(px(340.0))
            .overflow_y_scroll()
            .p(px(SPACE_1))
            .gap(px(SPACE_0_5));

        if filtered.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .py(px(20.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(TYPE_CONTROL.size))
                    .text_color(rgb(MUTED_FOREGROUND))
                    .child("No matching commands"),
            );
        } else {
            for (idx, spec) in filtered.iter().enumerate() {
                let is_selected = idx == clamped_selected;
                let cmd_id = spec.id;
                let mut row = h_flex()
                    .id(ElementId::Name(SharedString::from(format!("cmd-{cmd_id}"))))
                    .w_full()
                    .h(px(32.0))
                    .px(px(SPACE_2))
                    .rounded(px(RADIUS_SM))
                    .bg(rgb(if is_selected { ACCENT } else { CARD }))
                    .border_1()
                    .border_color(rgb(if is_selected { ACCENT_BORDER } else { CARD }))
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(if is_selected { ACCENT } else { HOVER })))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.execute_command(cmd_id, window, cx);
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(SPACE_2))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(rgb(if is_selected { CARD } else { BACKGROUND }))
                                    .text_size(px(TYPE_CAPTION.size))
                                    .line_height(px(TYPE_CAPTION.line_height))
                                    .text_color(rgb(MUTED_FOREGROUND))
                                    .child(spec.category),
                            )
                            .child(
                                div()
                                    .text_size(px(TYPE_CONTROL.size))
                                    .line_height(px(TYPE_CONTROL.line_height))
                                    .font_weight(if is_selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(rgb(if is_selected {
                                        ACCENT_FOREGROUND
                                    } else {
                                        FOREGROUND
                                    }))
                                    .child(spec.title),
                            ),
                    );
                if let Some(sc) = spec.shortcut {
                    row = row.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(RADIUS_SM))
                            .bg(rgb(BACKGROUND))
                            .border_1()
                            .border_color(rgb(BORDER_SUBTLE))
                            .text_size(px(TYPE_LABEL.size))
                            .line_height(px(TYPE_LABEL.line_height))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child(sc),
                    );
                }
                list = list.child(row);
            }
        }

        let modal = v_flex()
            .id("command-palette-modal")
            .w(px(460.0))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(RADIUS_MD))
            .shadow(shadow_popover())
            .on_key_down(cx.listener(Self::handle_palette_key_down))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                h_flex()
                    .w_full()
                    .px(px(SPACE_2_5))
                    .py(px(SPACE_2))
                    .gap(px(SPACE_2))
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(svg_icon(ICON_SEARCH, ICON_MD, MUTED_FOREGROUND))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.palette_query_input).appearance(false)),
                    )
                    .child(
                        div()
                            .text_size(px(TYPE_CAPTION.size))
                            .text_color(rgb(MUTED_FOREGROUND))
                            .child("Esc"),
                    ),
            )
            .child(list);

        Some(
            div()
                .id("command-palette-backdrop")
                .absolute()
                .inset_0()
                .bg(rgba(0x0F172A33))
                .flex()
                .justify_center()
                .items_start()
                .pt(px(68.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.close_command_palette(window, cx);
                    }),
                )
                .child(modal)
                .into_any_element(),
        )
    }

    /// Render the floating local Drafts Library popover anchored under the top toolbar.
    pub(super) fn render_library_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toolbar_menu() != ToolbarMenu::Library {
            return None;
        }
        let draft_state = self.slots.get(&DRAFT_SLOT).cloned().unwrap_or_default();

        let mut list = v_flex()
            .id("draft-library-list")
            .w_full()
            .max_h(px(300.0))
            .overflow_y_scroll()
            .gap(px(SPACE_0_5));

        if draft_state.drafts.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .px(px(SPACE_2))
                    .py(px(14.0))
                    .text_size(px(TYPE_LABEL.size))
                    .text_color(rgb(MUTED_FOREGROUND))
                    .child("Edits auto-save here as local drafts."),
            );
        } else {
            for meta in &draft_state.drafts {
                let is_active = draft_state.active_draft_id.as_deref() == Some(meta.id.as_str());
                let open_id = meta.id.clone();
                let del_id = meta.id.clone();
                let subtitle = meta
                    .file_path
                    .as_deref()
                    .and_then(|p| std::path::Path::new(p).file_name())
                    .and_then(|n| n.to_str())
                    .map_or_else(|| format!("Local draft · {}", meta.id), ToOwned::to_owned);
                list = list.child(
                    h_flex()
                        .id(ElementId::Name(SharedString::from(format!(
                            "draft-row-{}",
                            meta.id
                        ))))
                        .w_full()
                        .px(px(SPACE_2))
                        .py(px(SPACE_1_5))
                        .rounded(px(RADIUS_SM))
                        .bg(rgb(if is_active { ACCENT } else { CARD }))
                        .border_1()
                        .border_color(rgb(if is_active { ACCENT_BORDER } else { CARD }))
                        .items_center()
                        .justify_between()
                        .gap(px(SPACE_1_5))
                        .hover(move |s| s.bg(rgb(if is_active { ACCENT } else { HOVER })))
                        .child(
                            v_flex()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "draft-open-{}",
                                    meta.id
                                ))))
                                .flex_1()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_draft_by_id(&open_id, window, cx);
                                }))
                                .child(
                                    div()
                                        .text_size(px(TYPE_CONTROL.size))
                                        .line_height(px(TYPE_CONTROL.line_height))
                                        .font_weight(if is_active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(rgb(if is_active {
                                            ACCENT_FOREGROUND
                                        } else {
                                            FOREGROUND
                                        }))
                                        .child(meta.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(TYPE_CAPTION.size))
                                        .line_height(px(TYPE_CAPTION.line_height))
                                        .text_color(rgb(MUTED_FOREGROUND))
                                        .child(subtitle),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "draft-del-{}",
                                    meta.id
                                ))))
                                .w(px(24.0))
                                .h(px(24.0))
                                .rounded(px(RADIUS_SM))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(HOVER)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.delete_draft_by_id(&del_id, cx);
                                }))
                                .child(svg_icon(ICON_TRASH, ICON_SM, DESTRUCTIVE)),
                        ),
                );
            }
        }

        let panel = v_flex()
            .id("draft-library-popover")
            .absolute()
            .top(px(TOOLBAR_HEIGHT + 2.0))
            .left(px(52.0))
            .w(px(280.0))
            .p(px(SPACE_1_5))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(RADIUS_MD))
            .shadow(shadow_popover())
            .gap(px(SPACE_1_5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                h_flex()
                    .w_full()
                    .px(px(SPACE_1))
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(SPACE_1_5))
                            .child(svg_icon(ICON_LIBRARY, ICON_MD, FOREGROUND))
                            .child(
                                div()
                                    .text_size(px(TYPE_SECTION.size))
                                    .line_height(px(TYPE_SECTION.line_height))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(FOREGROUND))
                                    .child("Draft Library"),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("draft-new-btn")
                            .h(px(24.0))
                            .px(px(SPACE_2))
                            .rounded(px(RADIUS_SM))
                            .bg(rgb(BACKGROUND))
                            .border_1()
                            .border_color(rgb(BORDER_SUBTLE))
                            .items_center()
                            .gap(px(SPACE_1))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(HOVER)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.create_new_draft(window, cx);
                            }))
                            .child(svg_icon(ICON_NEW, ICON_SM, FOREGROUND))
                            .child(
                                div()
                                    .text_size(px(TYPE_LABEL.size))
                                    .text_color(rgb(FOREGROUND))
                                    .child("New Draft"),
                            ),
                    ),
            )
            .child(div().w_full().h(px(1.0)).bg(rgb(BORDER_SUBTLE)))
            .child(list)
            .child(
                div()
                    .w_full()
                    .px(px(SPACE_1))
                    .pt(px(SPACE_0_5))
                    .border_t_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .text_size(px(TYPE_CAPTION.size))
                    .text_color(rgb(MUTED_FOREGROUND))
                    .child(format!(
                        "{} saved draft{} · auto-saved on edit",
                        draft_state.drafts.len(),
                        if draft_state.drafts.len() == 1 {
                            ""
                        } else {
                            "s"
                        }
                    )),
            );

        Some(
            div()
                .id("draft-library-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
                        cx.notify();
                    }),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}
