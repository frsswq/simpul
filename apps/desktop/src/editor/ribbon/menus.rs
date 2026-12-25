//! Floating anchored popovers for the top ribbon: Export, Font Family & Size pickers,
//! and Connector Port Sides.

use std::sync::OnceLock;

use flow_core::{
    FONT_PRESETS, FONT_SIZE_PRESETS, Side, TextStylePatch, has_manual_routing, reset_line_routing,
    set_line_anchors, set_line_sides,
};
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text_input};

use super::{BOLD_BTN_W, FONT_TRIGGER_W, SIZE_BOX_W, ribbon_chip_btn, summarize_text_format};
use crate::editor::FlowchartEditor;
use crate::editor::icons::{
    ICON_CHECK, ICON_DRAWIO, ICON_EXPORT, ICON_IMAGE, ICON_PDF, ICON_ROTATE_CCW, ICON_SEARCH,
    svg_icon,
};
use crate::editor::state::ToolbarMenu;
use crate::theme::{
    ACCENT, ACCENT_FOREGROUND, BORDER, BORDER_SUBTLE, CARD, FOREGROUND, FORMAT_BAR_HEIGHT, HOVER,
    ICON_MD, ICON_SM, MUTED_FOREGROUND, RADIUS_MD, RADIUS_SM, SPACE_0_5, SPACE_1, SPACE_2, SPACE_3,
    TOOLBAR_HEIGHT, TYPE_CONTROL, TYPE_LABEL, TYPE_NUMERIC, WEIGHT_MEDIUM, WEIGHT_NORMAL,
    field_label, rgb, shadow_popover, typeset_with,
};

const RIBBON_POPOVER_TOP: f32 = TOOLBAR_HEIGHT + FORMAT_BAR_HEIGHT + 2.0;

static INSTALLED_FONTS: OnceLock<Vec<String>> = OnceLock::new();

/// Filter internal dot-prefixed macOS system names, deduplicate case-insensitively, and sort
/// alphabetically (falling back to `FONT_PRESETS` if no system fonts are reported).
pub(in crate::editor) fn normalize_installed_fonts(raw: Vec<String>) -> Vec<String> {
    let mut cleaned: Vec<String> = raw
        .into_iter()
        .map(|name| {
            name.chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .filter(|name| !name.is_empty() && !name.starts_with('.'))
        .collect();
    if cleaned.is_empty() {
        cleaned.extend(FONT_PRESETS.iter().map(|&preset| preset.to_owned()));
    }
    cleaned.sort_by(|a, b| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then_with(|| a.cmp(b))
    });
    cleaned.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    cleaned
}

fn cached_installed_fonts() -> &'static [String] {
    INSTALLED_FONTS
        .get_or_init(|| {
            let mut list: Vec<String> = FONT_PRESETS.iter().map(|&s| s.to_owned()).collect();
            for extra in [
                "Inter",
                "Arial",
                "Arial Narrow",
                "Calibri",
                "Cambria",
                "Consolas",
                "Courier New",
                "Georgia",
                "Helvetica",
                "Helvetica Neue",
                "Liberation Sans",
                "Liberation Serif",
                "Noto Sans",
                "Segoe UI",
                "Times New Roman",
                "Verdana",
            ] {
                list.push(extra.to_owned());
            }
            normalize_installed_fonts(list)
        })
        .as_slice()
}

fn filter_fonts<'a>(fonts: &'a [String], query: &str) -> Vec<&'a String> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return fonts.iter().collect();
    }
    fonts
        .iter()
        .filter(|font| font.to_ascii_lowercase().contains(&needle))
        .collect()
}

impl FlowchartEditor {
    pub(in crate::editor) fn toggle_font_family_menu(&mut self) {
        let opening = self.toolbar_menu() != ToolbarMenu::FontFamily;
        self.update_chrome(|c| c.toolbar_menu.toggle(ToolbarMenu::FontFamily));
        if opening {
            self.font_search_input.text.clear();
            self.font_search_input.set_caret(0);
        }
    }

    pub(super) fn toggle_font_family_menu_focus(&mut self, tx: &mut Tx) {
        self.toggle_font_family_menu();
        if self.toolbar_menu() == ToolbarMenu::FontFamily {
            tx.focus("font-picker-search", false);
        }
    }

    /// Render whichever ribbon popover is currently open (Export, Font Family, Font Size, or Ports).
    pub(in crate::editor) fn render_ribbon_popover(&self) -> Option<El> {
        let menu = self.toolbar_menu();
        if menu == ToolbarMenu::Closed {
            return None;
        }
        let panel = match menu {
            ToolbarMenu::Closed => return None,
            ToolbarMenu::Export => self.render_export_popover(),
            ToolbarMenu::FontFamily => self.render_font_family_popover()?,
            ToolbarMenu::FontSize => self.render_font_size_popover()?,
            ToolbarMenu::ConnectorPorts => self.render_ports_popover()?,
        };
        Some(
            el().key("ribbon-popover-backdrop")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .hit()
                .on_background_press(|s: &mut FlowchartEditor| {
                    s.update_chrome(|c| c.toolbar_menu = ToolbarMenu::Closed);
                })
                .child(panel),
        )
    }

    fn render_export_popover(&self) -> El {
        let item = |key: &'static str,
                    icon: &'static str,
                    title: &'static str,
                    subtitle: &'static str,
                    action: fn(&mut FlowchartEditor, &mut Tx)| {
            row()
                .key(key)
                .w_full()
                .px(SPACE_2)
                .py(6.0)
                .gap(SPACE_2)
                .items_center()
                .radius(RADIUS_SM)
                .hover(rgb(HOVER))
                .cursor(Cursor::Pointer)
                .on_press(action)
                .child(svg_icon(icon, ICON_MD, FOREGROUND))
                .child(
                    col()
                        .gap(1.0)
                        .child(typeset_with(TYPE_CONTROL, WEIGHT_MEDIUM, FOREGROUND, title))
                        .child(typeset_with(
                            TYPE_LABEL,
                            WEIGHT_NORMAL,
                            MUTED_FOREGROUND,
                            subtitle,
                        )),
                )
        };

        let left = (self.window_size.0 - 252.0).max(12.0);
        col()
            .key("export-popover")
            .absolute(left, TOOLBAR_HEIGHT + 2.0)
            .w(240.0)
            .padding(SPACE_1)
            .gap(SPACE_0_5)
            .radius(RADIUS_MD)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .box_shadow(shadow_popover())
            .child(item(
                "exp-vsdx",
                ICON_EXPORT,
                "Visio (.vsdx)",
                "Editable multi-sheet workbook",
                Self::action_export_vsdx,
            ))
            .child(item(
                "exp-drawio",
                ICON_DRAWIO,
                "draw.io (.drawio)",
                "Editable multi-sheet diagram",
                Self::action_export_drawio,
            ))
            .child(item(
                "exp-json",
                ICON_EXPORT,
                "jalur JSON (.json)",
                "ISO 5807 diagram-as-code spec",
                Self::action_export_json,
            ))
            .child(el().w_full().h(1.0).my(SPACE_0_5).fill(rgb(BORDER_SUBTLE)))
            .child(item(
                "exp-pdf",
                ICON_PDF,
                "PDF Document (.pdf)",
                "All sheets ready for review",
                Self::action_export_pdf,
            ))
            .child(item(
                "exp-svg",
                ICON_IMAGE,
                "SVG Vector (.svg)",
                "Active sheet vector graphic",
                Self::action_export_svg,
            ))
            .child(item(
                "exp-png",
                ICON_IMAGE,
                "PNG Image (.png)",
                "Active sheet high-DPI image",
                Self::action_export_png,
            ))
    }

    fn render_font_family_popover(&self) -> Option<El> {
        let target = self.current_text_target()?;
        let summary = summarize_text_format(self.flow(), &target);
        let fonts = filter_fonts(cached_installed_fonts(), &self.font_search_input.text);
        let first_choice = fonts.first().map(|s| (*s).clone());
        let submit_target = target.clone();

        let search = text_input(&self.font_search_input, TYPE_CONTROL.to_rune())
            .key("font-picker-search")
            .label("Search fonts")
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .color(rgb(FOREGROUND))
            .placeholder("Search fonts...", rgb(MUTED_FOREGROUND))
            .on_edit(|s: &mut FlowchartEditor| &mut s.font_search_input)
            .on_submit(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                if let Some(ref chosen) = first_choice {
                    s.apply_text_patch(
                        &submit_target,
                        TextStylePatch::Font(Some(chosen.clone())),
                        Some(tx),
                    );
                    s.update_chrome(|c| c.toolbar_menu = ToolbarMenu::Closed);
                }
            });

        let mut list = col().w_full().gap(1.0);
        for font_name in fonts {
            let active = summary
                .font
                .as_deref()
                .is_some_and(|cur| cur.eq_ignore_ascii_case(font_name));
            let chosen = font_name.clone();
            let item_target = target.clone();
            list = list.child(
                row()
                    .key(format!("font-opt-{font_name}"))
                    .w_full()
                    .h(28.0)
                    .px(SPACE_2)
                    .items_center()
                    .justify_between()
                    .radius(RADIUS_SM)
                    .fill(rgb(if active { ACCENT } else { CARD }))
                    .hover(rgb(if active { ACCENT } else { HOVER }))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                        s.apply_text_patch(
                            &item_target,
                            TextStylePatch::Font(Some(chosen.clone())),
                            Some(tx),
                        );
                        s.update_chrome(|c| c.toolbar_menu = ToolbarMenu::Closed);
                    })
                    .child(typeset_with(
                        TYPE_CONTROL,
                        if active { WEIGHT_MEDIUM } else { WEIGHT_NORMAL },
                        if active {
                            ACCENT_FOREGROUND
                        } else {
                            FOREGROUND
                        },
                        font_name.as_str(),
                    ))
                    .child(if active {
                        svg_icon(ICON_CHECK, ICON_SM, ACCENT_FOREGROUND)
                    } else {
                        el().size(ICON_SM, ICON_SM)
                    }),
            );
        }

        Some(
            col()
                .key("font-family-popover")
                .absolute(SPACE_3, RIBBON_POPOVER_TOP)
                .w(232.0)
                .max_h(320.0)
                .padding(SPACE_1)
                .gap(SPACE_1)
                .radius(RADIUS_MD)
                .fill(rgb(CARD))
                .border(1.0, rgb(BORDER))
                .box_shadow(shadow_popover())
                .child(
                    row()
                        .w_full()
                        .h(28.0)
                        .px(SPACE_2)
                        .gap(SPACE_1)
                        .items_center()
                        .radius(RADIUS_SM)
                        .border(1.0, rgb(BORDER_SUBTLE))
                        .child(svg_icon(ICON_SEARCH, ICON_SM, MUTED_FOREGROUND))
                        .child(search),
                )
                .child(
                    col()
                        .key("font-family-list")
                        .w_full()
                        .max_h(260.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(list),
                ),
        )
    }

    fn render_font_size_popover(&self) -> Option<El> {
        let target = self.current_text_target()?;
        let summary = summarize_text_format(self.flow(), &target);
        let left = SPACE_3 + FONT_TRIGGER_W + 6.0 + BOLD_BTN_W + 6.0;
        let mut list = col()
            .key("font-size-popover")
            .absolute(left, RIBBON_POPOVER_TOP)
            .w(SIZE_BOX_W + 16.0)
            .padding(SPACE_1)
            .gap(1.0)
            .radius(RADIUS_MD)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .box_shadow(shadow_popover());
        for sz in FONT_SIZE_PRESETS {
            let active = summary.size == Some(sz);
            let item_target = target.clone();
            list = list.child(
                row()
                    .key(format!("font-sz-{sz}"))
                    .w_full()
                    .h(24.0)
                    .px(SPACE_2)
                    .items_center()
                    .justify_between()
                    .radius(RADIUS_SM)
                    .fill(rgb(if active { ACCENT } else { CARD }))
                    .hover(rgb(if active { ACCENT } else { HOVER }))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                        s.apply_text_patch(&item_target, TextStylePatch::Size(Some(sz)), Some(tx));
                        s.update_chrome(|c| c.toolbar_menu = ToolbarMenu::Closed);
                    })
                    .child(typeset_with(
                        TYPE_NUMERIC,
                        if active { WEIGHT_MEDIUM } else { WEIGHT_NORMAL },
                        if active {
                            ACCENT_FOREGROUND
                        } else {
                            FOREGROUND
                        },
                        sz.to_string(),
                    )),
            );
        }
        Some(list)
    }

    fn render_ports_popover(&self) -> Option<El> {
        let line_id = self.single_selected_line_id()?;
        let line = self.flow().lines.iter().find(|l| l.id == line_id)?;
        let from_side = line.from.side;
        let to_side = line.to.side;
        let from_anchor = line.from.anchor;
        let to_anchor = line.to.anchor;
        let manual = has_manual_routing(line);

        let side_row = |prefix: &'static str, is_from: bool, current: Option<Side>| {
            let mut r = row().gap(SPACE_1).items_center();
            let lid_auto = line_id.clone();
            r = r.child(ribbon_chip_btn(
                if is_from {
                    "port-from-auto"
                } else {
                    "port-to-auto"
                },
                "Auto",
                current.is_none(),
                "Automatic port side",
                move |s, tx| {
                    let (f, t) = if is_from {
                        (None, to_side)
                    } else {
                        (from_side, None)
                    };
                    s.apply_edit_and_sync(
                        |flow| {
                            let step1 = set_line_sides(flow, &lid_auto, f, t);
                            if is_from {
                                set_line_anchors(&step1, &lid_auto, None, to_anchor)
                            } else {
                                set_line_anchors(&step1, &lid_auto, from_anchor, None)
                            }
                        },
                        Some(tx),
                    );
                },
            ));
            for (side, lbl, key_suffix) in [
                (Side::Left, "L", "l"),
                (Side::Right, "R", "r"),
                (Side::Top, "T", "t"),
                (Side::Bottom, "B", "b"),
            ] {
                let lid = line_id.clone();
                let key: &'static str = match (prefix, key_suffix) {
                    ("from", "l") => "port-from-l",
                    ("from", "r") => "port-from-r",
                    ("from", "t") => "port-from-t",
                    ("from", "b") => "port-from-b",
                    (_, "l") => "port-to-l",
                    (_, "r") => "port-to-r",
                    (_, "t") => "port-to-t",
                    _ => "port-to-b",
                };
                r = r.child(ribbon_chip_btn(
                    key,
                    lbl,
                    current == Some(side),
                    side.as_str(),
                    move |s, tx| {
                        let (f, t) = if is_from {
                            (Some(side), to_side)
                        } else {
                            (from_side, Some(side))
                        };
                        s.apply_edit_and_sync(|flow| set_line_sides(flow, &lid, f, t), Some(tx));
                    },
                ));
            }
            r
        };

        let mut card = col()
            .key("ports-popover")
            .absolute(
                460.0_f32.min((self.window_size.0 - 260.0).max(12.0)),
                RIBBON_POPOVER_TOP,
            )
            .w(248.0)
            .padding(SPACE_2)
            .gap(SPACE_2)
            .radius(RADIUS_MD)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .box_shadow(shadow_popover())
            .child(
                col()
                    .gap(SPACE_1)
                    .child(field_label("Start Side"))
                    .child(side_row("from", true, from_side)),
            )
            .child(
                col()
                    .gap(SPACE_1)
                    .child(field_label("End Side"))
                    .child(side_row("to", false, to_side)),
            );

        if manual {
            let lid_reset = line_id;
            card = card.child(
                row()
                    .key("port-reset-all")
                    .w_full()
                    .h(28.0)
                    .px(SPACE_2)
                    .gap(SPACE_1)
                    .items_center()
                    .radius(RADIUS_SM)
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                        s.apply_edit_and_sync(|f| reset_line_routing(f, &lid_reset), Some(tx));
                        s.update_chrome(|c| c.toolbar_menu = ToolbarMenu::Closed);
                    })
                    .child(svg_icon(ICON_ROTATE_CCW, ICON_SM, FOREGROUND))
                    .child(typeset_with(
                        TYPE_CONTROL,
                        WEIGHT_NORMAL,
                        FOREGROUND,
                        "Reset Routing",
                    )),
            );
        }
        Some(card)
    }
}
