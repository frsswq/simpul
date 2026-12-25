//! Two-row top ribbon: Row 1 unified app toolbar and Row 2 Figma-style Typography,
//! Horizontal/Vertical Spacing, and contextual Shape/Connector formatting bar.

mod format_bar;
mod menus;
mod selection;

pub(in crate::editor) use self::menus::normalize_installed_fonts;

use std::collections::HashSet;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, Flow, TextStylePatch, apply_text_style_to_code,
    apply_text_style_to_items, apply_text_style_to_lane, apply_text_style_to_title,
    page_break_columns,
};
use rune::{Cursor, El, SurfaceFit, Tx, col, el, row};

use super::FlowchartEditor;
use super::icons::{
    ICON_CHEVRON_DOWN, ICON_COMPACT, ICON_EXPORT, ICON_GRID, ICON_NEW, ICON_NUMBER, ICON_OPEN,
    ICON_OUTLINE, ICON_PAGE_BREAK, ICON_REDO, ICON_SAVE, ICON_SEARCH, ICON_UNDO, app_icon_pixels,
    svg_icon,
};
use super::state::{HeaderSelection, ToolbarMenu};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    DISABLED_FOREGROUND, FOREGROUND, HOVER, ICON_APP, ICON_MD, ICON_SM, PRIMARY,
    PRIMARY_FOREGROUND, PRIMARY_HOVER, RADIUS_SM, SPACE_1, SPACE_1_5, SPACE_2, SPACE_2_5, SPACE_3,
    TOOLBAR_BTN_SIZE, TOOLBAR_HEIGHT, TYPE_CONTROL, TYPE_RIBBON_ITEM, WEIGHT_MEDIUM, WEIGHT_NORMAL,
    rgb, toolbar_divider, typeset_with,
};

pub(super) const RIBBON_CTRL_H: f32 = 26.0;
pub(super) const FONT_TRIGGER_W: f32 = 134.0;
pub(super) const BOLD_BTN_W: f32 = 26.0;
pub(super) const SIZE_BOX_W: f32 = 64.0;
pub(super) const SPACING_BOX_W: f32 = 66.0;

#[derive(Debug, Clone)]
pub(super) enum TextFormatTarget {
    Items(HashSet<String>),
    Lane(String),
    HeaderTitle,
    HeaderCode,
}

pub(super) struct TextFormatSummary {
    pub font: Option<String>,
    pub size: Option<u16>,
    pub bold: Option<bool>,
    #[allow(dead_code)]
    pub has_override: bool,
}

pub(super) fn summarize_text_format(flow: &Flow, target: &TextFormatTarget) -> TextFormatSummary {
    let mut entries: Vec<(&str, u16, bool, bool)> = Vec::new();
    match target {
        TextFormatTarget::Items(ids) => {
            for step in &flow.steps {
                if ids.contains(&step.id) {
                    entries.push((
                        step.effective_font(),
                        step.effective_font_size().round() as u16,
                        step.effective_bold(),
                        !step.style.is_default(),
                    ));
                }
            }
            for line in &flow.lines {
                if ids.contains(&line.id) {
                    entries.push((
                        line.effective_font(),
                        line.effective_font_size().round() as u16,
                        line.effective_bold(),
                        !line.style.is_default(),
                    ));
                }
            }
        }
        TextFormatTarget::Lane(lane_id) => {
            if let Some(lane) = flow.lanes.iter().find(|l| l.id == *lane_id) {
                entries.push((
                    lane.effective_font(),
                    lane.effective_font_size().round() as u16,
                    lane.effective_bold(),
                    !lane.style.is_default(),
                ));
            }
        }
        TextFormatTarget::HeaderTitle => {
            entries.push((
                flow.effective_title_font(),
                flow.effective_title_font_size().round() as u16,
                flow.effective_title_bold(),
                !flow.title_style.is_default(),
            ));
        }
        TextFormatTarget::HeaderCode => {
            entries.push((
                flow.effective_code_font(),
                flow.effective_code_font_size().round() as u16,
                flow.effective_code_bold(),
                !flow.code_style.is_default(),
            ));
        }
    }

    let Some(&(first_font, first_size, first_bold, _)) = entries.first() else {
        return TextFormatSummary {
            font: None,
            size: None,
            bold: None,
            has_override: false,
        };
    };
    let same_font = entries.iter().all(|(f, _, _, _)| *f == first_font);
    let same_size = entries.iter().all(|(_, s, _, _)| *s == first_size);
    let same_bold = entries.iter().all(|(_, _, b, _)| *b == first_bold);
    let has_override = entries.iter().any(|(_, _, _, ov)| *ov);
    TextFormatSummary {
        font: same_font.then(|| first_font.to_owned()),
        size: same_size.then_some(first_size),
        bold: same_bold.then_some(first_bold),
        has_override,
    }
}

pub(super) fn ribbon_chip_btn(
    key: &'static str,
    label: &str,
    active: bool,
    tooltip: &str,
    on_press: impl Fn(&mut FlowchartEditor, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .h(RIBBON_CTRL_H)
        .px(SPACE_2)
        .center()
        .radius(RADIUS_SM)
        .fill(rgb(if active { ACCENT } else { CARD }))
        .border(1.0, rgb(if active { ACCENT_BORDER } else { BORDER }))
        .hover(rgb(if active { ACCENT } else { HOVER }))
        .cursor(Cursor::Pointer)
        .help(tooltip)
        .on_press(on_press)
        .child(typeset_with(
            TYPE_RIBBON_ITEM,
            if active { WEIGHT_MEDIUM } else { WEIGHT_NORMAL },
            if active {
                ACCENT_FOREGROUND
            } else {
                FOREGROUND
            },
            label,
        ))
}

fn toolbar_icon_btn(
    key: &'static str,
    icon_svg: &'static str,
    tooltip: &str,
    enabled: bool,
    active: bool,
    on_press: impl Fn(&mut FlowchartEditor, &mut Tx) + 'static,
) -> El {
    let fg = if !enabled {
        DISABLED_FOREGROUND
    } else if active {
        ACCENT_FOREGROUND
    } else {
        FOREGROUND
    };
    let bg = if active { ACCENT } else { BACKGROUND };
    let border_col = if active { ACCENT_BORDER } else { BACKGROUND };
    let mut btn = el()
        .key(key)
        .size(TOOLBAR_BTN_SIZE, TOOLBAR_BTN_SIZE)
        .center()
        .radius(RADIUS_SM)
        .fill(rgb(bg))
        .border(1.0, rgb(border_col))
        .help(tooltip)
        .child(svg_icon(icon_svg, ICON_MD, fg));
    if enabled {
        btn = btn
            .hover(rgb(if active { ACCENT } else { HOVER }))
            .cursor(Cursor::Pointer)
            .on_press(on_press);
    }
    btn
}

impl FlowchartEditor {
    pub(super) fn current_text_target(&self) -> Option<TextFormatTarget> {
        if !self.selection.is_empty() {
            Some(TextFormatTarget::Items(self.selection.clone()))
        } else if let Some(ref lane_id) = self.selected_lane {
            Some(TextFormatTarget::Lane(lane_id.clone()))
        } else {
            self.selected_header().map(|hdr| match hdr {
                HeaderSelection::Title => TextFormatTarget::HeaderTitle,
                HeaderSelection::Code => TextFormatTarget::HeaderCode,
            })
        }
    }

    pub(super) fn apply_text_patch(
        &mut self,
        target: &TextFormatTarget,
        patch: TextStylePatch,
        tx: Option<&mut Tx>,
    ) {
        match target {
            TextFormatTarget::Items(ids) => {
                let ids = ids.clone();
                self.apply_edit_and_sync(|f| apply_text_style_to_items(f, &ids, &patch), tx);
            }
            TextFormatTarget::Lane(lane_id) => {
                let lid = lane_id.clone();
                self.apply_edit_and_sync(|f| apply_text_style_to_lane(f, &lid, &patch), tx);
            }
            TextFormatTarget::HeaderTitle => {
                self.apply_edit_and_sync(|f| apply_text_style_to_title(f, &patch), tx);
            }
            TextFormatTarget::HeaderCode => {
                self.apply_edit_and_sync(|f| apply_text_style_to_code(f, &patch), tx);
            }
        }
    }

    /// Render the two-row top ribbon (Row 1 primary toolbar + Row 2 format/spacing ribbon).
    pub(in crate::editor) fn render_top_ribbon(&self) -> El {
        col()
            .key("top-ribbon")
            .w_full()
            .child(self.render_primary_toolbar())
            .child(self.render_format_bar())
    }

    fn render_primary_toolbar(&self) -> El {
        let can_undo = self.history().can_undo();
        let can_redo = self.history().can_redo();
        let show_grid = self.show_grid();
        let page_splitting = self.flow().page_breaks.is_some();
        let break_count = page_break_columns(self.flow(), DEFAULT_MAX_COLS_PER_PAGE).len();
        let outline_open = self.is_outline_open();
        let export_open = self.toolbar_menu() == ToolbarMenu::Export;
        let version_tip = format!("Simpul v{}", env!("CARGO_PKG_VERSION"));
        let app_px = app_icon_pixels();

        let page_split_tip = if page_splitting {
            if break_count > 0 {
                format!("Turn Off Page Splitting ({break_count} breaks)")
            } else {
                "Turn Off Page Splitting".to_owned()
            }
        } else {
            "Enable Multi-Page Print Splitting".to_owned()
        };

        let left_group = row()
            .items_center()
            .gap(SPACE_1)
            .child(
                el().key("tb-app-icon")
                    .size(ICON_APP, ICON_APP)
                    .mr(SPACE_1_5)
                    .help(version_tip)
                    .pixels_fit(&app_px, SurfaceFit::Fit),
            )
            .child(toolbar_icon_btn(
                "tb-new",
                ICON_NEW,
                "New Flowchart (Ctrl+N)",
                true,
                false,
                Self::action_new,
            ))
            .child(toolbar_icon_btn(
                "tb-open",
                ICON_OPEN,
                "Open Flowchart (Ctrl+O)",
                true,
                false,
                Self::action_open,
            ))
            .child(toolbar_icon_btn(
                "tb-save",
                ICON_SAVE,
                "Save Flowchart (Ctrl+S)",
                true,
                false,
                Self::action_save,
            ))
            .child(toolbar_divider())
            .child(toolbar_icon_btn(
                "tb-undo",
                ICON_UNDO,
                "Undo (Ctrl+Z)",
                can_undo,
                false,
                Self::action_undo,
            ))
            .child(toolbar_icon_btn(
                "tb-redo",
                ICON_REDO,
                "Redo (Ctrl+Y)",
                can_redo,
                false,
                Self::action_redo,
            ))
            .child(toolbar_divider())
            .child(toolbar_icon_btn(
                "tb-renumber",
                ICON_NUMBER,
                "Number Shapes in Flow Order",
                true,
                false,
                Self::action_renumber,
            ))
            .child(toolbar_icon_btn(
                "tb-grid",
                ICON_GRID,
                "Toggle Alignment Guides",
                true,
                show_grid,
                |s, _| s.update_chrome(|c| c.show_grid = !c.show_grid),
            ))
            .child(toolbar_icon_btn(
                "tb-compact",
                ICON_COMPACT,
                "Compact Empty Grid Columns & Rows",
                true,
                false,
                Self::action_compact_grid,
            ))
            .child(toolbar_icon_btn(
                "tb-page-split",
                ICON_PAGE_BREAK,
                &page_split_tip,
                true,
                page_splitting,
                Self::toggle_page_splitting,
            ));

        let outline_btn = row()
            .key("tb-outline")
            .h(TOOLBAR_BTN_SIZE)
            .px(SPACE_2)
            .gap(SPACE_1_5)
            .items_center()
            .radius(RADIUS_SM)
            .fill(rgb(if outline_open { ACCENT } else { CARD }))
            .border(1.0, rgb(if outline_open { ACCENT_BORDER } else { BORDER }))
            .hover(rgb(if outline_open { ACCENT } else { HOVER }))
            .cursor(Cursor::Pointer)
            .help("Toggle Outline Sidebar (Ctrl+Shift+O)")
            .on_press(|s: &mut FlowchartEditor| s.toggle_outline_sidebar())
            .child(svg_icon(
                ICON_OUTLINE,
                ICON_SM,
                if outline_open {
                    ACCENT_FOREGROUND
                } else {
                    FOREGROUND
                },
            ))
            .child(typeset_with(
                TYPE_RIBBON_ITEM,
                WEIGHT_MEDIUM,
                if outline_open {
                    ACCENT_FOREGROUND
                } else {
                    FOREGROUND
                },
                "Outline",
            ));

        let cmd_btn = row()
            .key("tb-palette")
            .h(TOOLBAR_BTN_SIZE)
            .px(SPACE_2)
            .gap(SPACE_1_5)
            .items_center()
            .radius(RADIUS_SM)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .hover(rgb(HOVER))
            .cursor(Cursor::Pointer)
            .help("Command Palette (Ctrl+K)")
            .on_press(|s: &mut FlowchartEditor, tx: &mut Tx| s.toggle_command_palette(tx))
            .child(svg_icon(ICON_SEARCH, ICON_SM, FOREGROUND))
            .child(typeset_with(
                TYPE_RIBBON_ITEM,
                WEIGHT_NORMAL,
                FOREGROUND,
                "Commands",
            ));

        let export_btn = row()
            .key("tb-export")
            .h(TOOLBAR_BTN_SIZE)
            .px(SPACE_2_5)
            .gap(SPACE_1_5)
            .items_center()
            .radius(RADIUS_SM)
            .fill(rgb(if export_open { PRIMARY_HOVER } else { PRIMARY }))
            .hover(rgb(PRIMARY_HOVER))
            .cursor(Cursor::Pointer)
            .help("Export Visio, draw.io, PDF, SVG, or PNG")
            .on_press(|s: &mut FlowchartEditor| {
                s.update_chrome(|c| c.toolbar_menu.toggle_export());
            })
            .child(svg_icon(ICON_EXPORT, ICON_SM, PRIMARY_FOREGROUND))
            .child(typeset_with(
                TYPE_CONTROL,
                WEIGHT_MEDIUM,
                PRIMARY_FOREGROUND,
                "Export",
            ))
            .child(svg_icon(ICON_CHEVRON_DOWN, 11.0, PRIMARY_FOREGROUND));

        row()
            .key("primary-toolbar")
            .w_full()
            .h(TOOLBAR_HEIGHT)
            .px(SPACE_3)
            .items_center()
            .justify_between()
            .fill(rgb(BACKGROUND))
            .border_sides([0.0, 0.0, 1.0, 0.0], rgb(BORDER_SUBTLE))
            .child(left_group)
            .child(
                row()
                    .items_center()
                    .gap(SPACE_2)
                    .child(outline_btn)
                    .child(cmd_btn)
                    .child(export_btn),
            )
    }
}
