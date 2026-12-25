//! Searchable `CommandRegistry`-backed Command Palette overlay (`Ctrl+K` / `Cmd+K`).

use rune::{Cursor, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text_input};
use simpul_kernel::CommandSpec;

use super::FlowchartEditor;
use super::icons::{ICON_SEARCH, svg_icon};
use super::state::{COMMAND_PALETTE_SLOT, CommandPaletteState};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD, FOREGROUND,
    HOVER, ICON_MD, MUTED_FOREGROUND, OVERLAY_BACKDROP, RADIUS_MD, RADIUS_SM, SPACE_0_5, SPACE_1,
    SPACE_2, SPACE_2_5, TYPE_CAPTION, TYPE_CONTROL, TYPE_LABEL, WEIGHT_MEDIUM, WEIGHT_NORMAL, rgb,
    rgba, shadow_popover, typeset, typeset_with,
};

impl FlowchartEditor {
    /// Return commands from `CommandRegistry` filtered by the current palette search query.
    pub(super) fn filtered_commands(&self) -> Vec<CommandSpec> {
        let query = self.palette_query.text.trim().to_ascii_lowercase();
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

    /// Handle Up/Down/Enter/Escape navigation while the Command Palette is open.
    pub(super) fn handle_palette_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if !self.is_command_palette_open() {
            return false;
        }
        let count = self.filtered_commands().len();
        match ev.key {
            Key::Escape => {
                self.close_command_palette();
                true
            }
            Key::Down if count > 0 => {
                self.slots.update(&COMMAND_PALETTE_SLOT, |state| {
                    if let CommandPaletteState::Open { selected_index } = state {
                        *selected_index = (*selected_index + 1) % count;
                    }
                });
                true
            }
            Key::Up if count > 0 => {
                self.slots.update(&COMMAND_PALETTE_SLOT, |state| {
                    if let CommandPaletteState::Open { selected_index } = state {
                        *selected_index = if *selected_index == 0 {
                            count - 1
                        } else {
                            *selected_index - 1
                        };
                    }
                });
                true
            }
            Key::Enter => {
                self.run_selected_palette_command(tx);
                true
            }
            _ => false,
        }
    }

    pub(super) fn run_selected_palette_command(&mut self, tx: &mut Tx) {
        let filtered = self.filtered_commands();
        let idx = match self.slots.get(&COMMAND_PALETTE_SLOT) {
            Some(CommandPaletteState::Open { selected_index }) => *selected_index,
            _ => 0,
        };
        if let Some(spec) = filtered.get(idx).or_else(|| filtered.first()) {
            let id = spec.id;
            self.execute_command(id, tx);
        } else {
            self.close_command_palette();
        }
    }

    /// Render the floating searchable Command Palette modal (`Ctrl+K` / `Ctrl+Shift+P`).
    pub(super) fn render_command_palette(&self) -> Option<El> {
        let selected_index = match self.slots.get(&COMMAND_PALETTE_SLOT) {
            Some(CommandPaletteState::Open { selected_index }) => *selected_index,
            _ => return None,
        };
        let filtered = self.filtered_commands();
        let clamped_selected = if filtered.is_empty() {
            0
        } else {
            selected_index.min(filtered.len() - 1)
        };

        let mut list = col().w_full().padding(SPACE_1).gap(SPACE_0_5);
        if filtered.is_empty() {
            list = list.child(el().w_full().py(20.0).center().child(typeset_with(
                TYPE_CONTROL,
                WEIGHT_NORMAL,
                MUTED_FOREGROUND,
                "No matching commands",
            )));
        } else {
            for (idx, spec) in filtered.iter().enumerate() {
                let is_selected = idx == clamped_selected;
                let cmd_id = spec.id;
                let mut item = row()
                    .key(format!("cmd-{cmd_id}"))
                    .w_full()
                    .h(32.0)
                    .px(SPACE_2)
                    .radius(RADIUS_SM)
                    .fill(rgb(if is_selected { ACCENT } else { CARD }))
                    .border(1.0, rgb(if is_selected { ACCENT_BORDER } else { CARD }))
                    .items_center()
                    .justify_between()
                    .cursor(Cursor::Pointer)
                    .hover(rgb(if is_selected { ACCENT } else { HOVER }))
                    .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                        s.execute_command(cmd_id, tx);
                    })
                    .child(
                        row()
                            .items_center()
                            .gap(SPACE_2)
                            .child(
                                el().w(52.0)
                                    .py(1.0)
                                    .center()
                                    .radius(RADIUS_SM)
                                    .fill(rgb(if is_selected { CARD } else { BACKGROUND }))
                                    .child(typeset(TYPE_CAPTION, spec.category)),
                            )
                            .child(typeset_with(
                                TYPE_CONTROL,
                                if is_selected {
                                    WEIGHT_MEDIUM
                                } else {
                                    WEIGHT_NORMAL
                                },
                                if is_selected {
                                    ACCENT_FOREGROUND
                                } else {
                                    FOREGROUND
                                },
                                spec.title,
                            )),
                    );
                if let Some(sc) = spec.shortcut {
                    item = item.child(
                        el().px(6.0)
                            .py(1.0)
                            .radius(RADIUS_SM)
                            .fill(rgb(BACKGROUND))
                            .border(1.0, rgb(BORDER_SUBTLE))
                            .child(typeset(TYPE_CAPTION, sc)),
                    );
                }
                list = list.child(item);
            }
        }

        let search_input = text_input(&self.palette_query, TYPE_CONTROL.to_rune())
            .key("command-palette-input")
            .label("Command palette search")
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .color(rgb(FOREGROUND))
            .placeholder("Type a command or shortcut...", rgb(MUTED_FOREGROUND))
            .on_edit(|s: &mut FlowchartEditor| {
                s.slots.update(&COMMAND_PALETTE_SLOT, |st| {
                    if let CommandPaletteState::Open { selected_index } = st {
                        *selected_index = 0;
                    }
                });
                &mut s.palette_query
            })
            .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| {
                s.run_selected_palette_command(tx);
            });

        let modal = col()
            .key("command-palette-modal")
            .w(500.0)
            .max_h(410.0)
            .radius(RADIUS_MD)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .box_shadow(shadow_popover())
            .child(
                row()
                    .w_full()
                    .h(40.0)
                    .px(SPACE_2_5)
                    .gap(SPACE_2)
                    .items_center()
                    .border_sides([0.0, 0.0, 1.0, 0.0], rgb(BORDER_SUBTLE))
                    .child(svg_icon(ICON_SEARCH, ICON_MD, MUTED_FOREGROUND))
                    .child(search_input),
            )
            .child(
                col()
                    .key("command-palette-list")
                    .w_full()
                    .max_h(314.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(list),
            )
            .child(
                row()
                    .w_full()
                    .h(26.0)
                    .px(SPACE_2_5)
                    .items_center()
                    .justify_between()
                    .fill(rgb(BACKGROUND))
                    .border_sides([1.0, 0.0, 0.0, 0.0], rgb(BORDER_SUBTLE))
                    .child(typeset(
                        TYPE_LABEL,
                        "Up/Down to move, Enter to run, Esc to close",
                    )),
            );

        Some(
            col()
                .key("command-palette-backdrop")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .items_center()
                .pt(76.0)
                .fill(rgba(OVERLAY_BACKDROP))
                .hit()
                .on_background_press(|s: &mut FlowchartEditor| {
                    s.close_command_palette();
                })
                .child(modal),
        )
    }
}
