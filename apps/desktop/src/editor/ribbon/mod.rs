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
use gpui::{
    Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, img, px, rgb,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};

use super::icons::{
    ICON_CHEVRON_DOWN, ICON_COMPACT, ICON_EXPORT, ICON_GRID, ICON_NEW, ICON_NUMBER, ICON_OPEN,
    ICON_PAGE_BREAK, ICON_REDO, ICON_SAVE, ICON_SEARCH, ICON_TEXT, ICON_TRASH, ICON_UNDO,
    app_icon_image, svg_icon,
};
use super::state::{HeaderSelection, ToolbarMenu};
use super::{
    CompactGrid, DeleteSelected, EditSelectedStep, FlowchartEditor, NewFlow, OpenCommandPalette,
    OpenFlow, Redo, RenumberSteps, SaveFlow, Undo,
};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD,
    DISABLED_FOREGROUND, FOREGROUND, HOVER, ICON_APP, ICON_MD, ICON_SM, PRIMARY,
    PRIMARY_FOREGROUND, PRIMARY_HOVER, RADIUS_SM, SPACE_1, SPACE_1_5, SPACE_2, SPACE_2_5, SPACE_3,
    TOOLBAR_BTN_SIZE, TOOLBAR_HEIGHT, TYPE_CONTROL, TYPE_RIBBON_ITEM, toolbar_divider,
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

impl FlowchartEditor {
    pub(super) fn current_text_target(&self) -> Option<TextFormatTarget> {
        if !self.selection.is_empty() {
            return Some(TextFormatTarget::Items(self.selection.clone()));
        }
        if let Some(id) = self.selected_lane.as_ref() {
            return Some(TextFormatTarget::Lane(id.clone()));
        }
        self.selected_header().map(|hdr| match hdr {
            HeaderSelection::Title => TextFormatTarget::HeaderTitle,
            HeaderSelection::Code => TextFormatTarget::HeaderCode,
        })
    }

    pub(super) fn current_text_summary(&self) -> Option<TextFormatSummary> {
        let target = self.current_text_target()?;
        Some(summarize_text_format(self.flow(), &target))
    }

    pub(super) fn apply_text_patch(
        &mut self,
        target: &TextFormatTarget,
        patch: TextStylePatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            TextFormatTarget::Items(ids) => {
                let ids = ids.clone();
                self.apply_edit_and_sync(
                    |f| apply_text_style_to_items(f, &ids, &patch),
                    window,
                    cx,
                );
            }
            TextFormatTarget::Lane(lane_id) => {
                let lane_id = lane_id.clone();
                self.apply_edit_and_sync(
                    |f| apply_text_style_to_lane(f, &lane_id, &patch),
                    window,
                    cx,
                );
            }
            TextFormatTarget::HeaderTitle => {
                self.apply_edit_and_sync(|f| apply_text_style_to_title(f, &patch), window, cx);
            }
            TextFormatTarget::HeaderCode => {
                self.apply_edit_and_sync(|f| apply_text_style_to_code(f, &patch), window, cx);
            }
        }
    }

    /// Selected column index for per-column horizontal spacing editing, if a single step is selected.
    pub(super) fn selected_spacing_column(&self) -> Option<u16> {
        let step_id = self.single_selected_step_id()?;
        self.flow()
            .steps
            .iter()
            .find(|s| s.id == step_id)
            .map(|s| s.col)
    }

    /// Selected `(lane_id, track)` for per-row vertical spacing editing, if a step or swimlane is selected.
    pub(super) fn selected_spacing_row(&self) -> Option<(String, u16)> {
        if let Some(step_id) = self.single_selected_step_id() {
            return self
                .flow()
                .steps
                .iter()
                .find(|s| s.id == step_id)
                .map(|s| (s.lane.clone(), s.track));
        }
        if let Some(lane_id) = self.selected_lane.as_ref() {
            let last_track = self
                .flow()
                .steps
                .iter()
                .filter(|s| s.lane == *lane_id)
                .map(|s| s.track)
                .max()
                .unwrap_or(0);
            return Some((lane_id.clone(), last_track));
        }
        None
    }

    pub(super) fn sync_inspector_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.syncing_inputs = true;

        let flow = self.flow().clone();

        // Sync Figma-style Font Size input (empty -> "Mixed" placeholder when mixed or unselected).
        let size_text = self
            .current_text_summary()
            .and_then(|s| s.size)
            .map_or_else(String::new, |sz| sz.to_string());
        self.font_size_input.update(cx, |s, cx| {
            if s.value().as_ref() != size_text {
                s.set_value(size_text, window, cx);
            }
        });

        // Sync Horizontal & Vertical Margin Spacing inputs (per-column/row when selected, else global).
        let h_val = match self.selected_spacing_column() {
            Some(col) => flow.spacing.effective_col_gap_px(col),
            None => flow.spacing.effective_horizontal(),
        };
        let v_val = match self.selected_spacing_row() {
            Some((lane_id, track)) => flow.spacing.effective_row_gap_px(&lane_id, track),
            None => flow.spacing.effective_vertical(),
        };
        let h_text = h_val.to_string();
        let v_text = v_val.to_string();
        self.spacing_h_input.update(cx, |s, cx| {
            if s.value().as_ref() != h_text {
                s.set_value(h_text, window, cx);
            }
        });
        self.spacing_v_input.update(cx, |s, cx| {
            if s.value().as_ref() != v_text {
                s.set_value(v_text, window, cx);
            }
        });

        if let Some(step_id) = self.single_selected_step_id()
            && let Some(step) = flow.steps.iter().find(|s| s.id == step_id)
        {
            let num = step.number.clone();
            let doc = step.document.clone().unwrap_or_default();
            self.step_number_input.update(cx, |s, cx| {
                if s.value().as_ref() != num {
                    s.set_value(num, window, cx);
                }
            });
            self.step_doc_input.update(cx, |s, cx| {
                if s.value().as_ref() != doc {
                    s.set_value(doc, window, cx);
                }
            });
        }

        // Close contextual ribbon popovers when their selection target is no longer active.
        let active_menu = self.toolbar_menu();
        let menu_invalid = match active_menu {
            ToolbarMenu::FontFamily | ToolbarMenu::FontSize => self.current_text_target().is_none(),
            ToolbarMenu::DocumentCallout => self.single_selected_step_id().is_none(),
            ToolbarMenu::ConnectorPorts => self.single_selected_line_id().is_none(),
            ToolbarMenu::Closed | ToolbarMenu::Export => false,
        };
        if menu_invalid {
            self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        }

        self.syncing_inputs = false;
    }

    /// Render the two-row top ribbon (Row 1 primary toolbar + Row 2 format & spacing bar).
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .child(self.render_primary_toolbar_row(cx))
            .child(self.render_format_ribbon_row(cx))
    }

    fn render_primary_toolbar_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let can_undo = self.history().can_undo();
        let can_redo = self.history().can_redo();
        let has_selection = !self.selection.is_empty()
            || (self.selected_lane.is_some() && self.flow().lanes.len() > 1);
        let has_step_sel = self.single_selected_step_id().is_some()
            || self.selected_lane.is_some()
            || self.single_selected_line_id().is_some()
            || self.selected_header().is_some();
        let export_open = self.toolbar_menu() == ToolbarMenu::Export;
        let palette_open = self.is_command_palette_open();
        let split_pages_on = !page_break_columns(self.flow(), DEFAULT_MAX_COLS_PER_PAGE).is_empty();
        let split_tooltip = if split_pages_on {
            "Page Splitting: On (Click to Disable)"
        } else {
            "Page Splitting: Off (Click to Split Pages)"
        };

        h_flex()
            .w_full()
            .h(px(TOOLBAR_HEIGHT))
            .px(px(SPACE_3))
            .items_center()
            .justify_between()
            .bg(rgb(BACKGROUND))
            .border_b_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1))
                    .child(
                        div()
                            .id("toolbar-app-icon")
                            .h(px(TOOLBAR_BTN_SIZE))
                            .pr(px(SPACE_1_5))
                            .flex()
                            .items_center()
                            .tooltip(|window, cx| Tooltip::new("Simpul").build(window, cx))
                            .child(img(app_icon_image()).size(px(ICON_APP)).flex_shrink_0()),
                    )
                    .child(toolbar_divider())
                    .child(toolbar_icon_btn(
                        "tb-new",
                        ICON_NEW,
                        if cfg!(target_os = "macos") {
                            "New Flowchart (Cmd+N)"
                        } else {
                            "New Flowchart (Ctrl+N)"
                        },
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_new(&NewFlow, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-open",
                        ICON_OPEN,
                        if cfg!(target_os = "macos") {
                            "Open Flowchart (Cmd+O)"
                        } else {
                            "Open Flowchart (Ctrl+O)"
                        },
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_open(&OpenFlow, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-save",
                        ICON_SAVE,
                        if cfg!(target_os = "macos") {
                            "Save (Cmd+S)"
                        } else {
                            "Save (Ctrl+S)"
                        },
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_save(&SaveFlow, window, cx);
                        }),
                    ))
                    .child(toolbar_divider())
                    .child(toolbar_icon_btn(
                        "tb-undo",
                        ICON_UNDO,
                        if cfg!(target_os = "macos") {
                            "Undo (Cmd+Z)"
                        } else {
                            "Undo (Ctrl+Z)"
                        },
                        can_undo,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_undo(&Undo, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-redo",
                        ICON_REDO,
                        if cfg!(target_os = "macos") {
                            "Redo (Cmd+Shift+Z)"
                        } else {
                            "Redo (Ctrl+Y)"
                        },
                        can_redo,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_redo(&Redo, window, cx);
                        }),
                    ))
                    .child(toolbar_divider())
                    .child(toolbar_icon_btn(
                        "tb-edit-text",
                        ICON_TEXT,
                        "Edit Text (F2)",
                        has_step_sel,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_edit_selected(&EditSelectedStep, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-delete",
                        ICON_TRASH,
                        "Delete Selected (Delete)",
                        has_selection,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_delete(&DeleteSelected, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-renumber",
                        ICON_NUMBER,
                        "Number Shapes",
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_renumber(&RenumberSteps, window, cx);
                        }),
                    ))
                    .child(toolbar_divider())
                    .child(toolbar_icon_btn(
                        "tb-grid",
                        ICON_GRID,
                        "Toggle Alignment Guides",
                        true,
                        self.show_grid(),
                        cx.listener(|this, _, _, cx| {
                            this.update_chrome(|chrome| {
                                chrome.show_grid = !chrome.show_grid;
                            });
                            cx.notify();
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-compact",
                        ICON_COMPACT,
                        "Compact Grid (Remove Empty Columns & Rows)",
                        true,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.action_compact_grid(&CompactGrid, window, cx);
                        }),
                    ))
                    .child(toolbar_icon_btn(
                        "tb-page-breaks",
                        ICON_PAGE_BREAK,
                        split_tooltip,
                        true,
                        split_pages_on,
                        cx.listener(|this, _, window, cx| {
                            this.toggle_page_splitting(window, cx);
                        }),
                    )),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(SPACE_1_5))
                    .child(toolbar_icon_btn(
                        "tb-command-palette",
                        ICON_SEARCH,
                        if cfg!(target_os = "macos") {
                            "Command Palette (Cmd+K)"
                        } else {
                            "Command Palette (Ctrl+K)"
                        },
                        true,
                        palette_open,
                        cx.listener(|this, _, window, cx| {
                            this.action_toggle_command_palette(&OpenCommandPalette, window, cx);
                        }),
                    ))
                    .child(
                        div()
                            .id("tb-export-menu")
                            .h(px(TOOLBAR_BTN_SIZE))
                            .px(px(SPACE_2_5))
                            .rounded(px(RADIUS_SM))
                            .bg(rgb(if export_open { PRIMARY_HOVER } else { PRIMARY }))
                            .hover(|s| s.bg(rgb(PRIMARY_HOVER)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_1_5))
                            .tooltip(|window, cx| {
                                Tooltip::new("Export to Visio, draw.io, PDF, SVG, or PNG")
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update_chrome(|chrome| chrome.toolbar_menu.toggle_export());
                                cx.notify();
                            }))
                            .child(svg_icon(ICON_EXPORT, ICON_SM, PRIMARY_FOREGROUND))
                            .child(
                                div()
                                    .text_size(px(TYPE_CONTROL.size))
                                    .line_height(px(TYPE_CONTROL.line_height))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(PRIMARY_FOREGROUND))
                                    .child("Export"),
                            )
                            .child(svg_icon(ICON_CHEVRON_DOWN, ICON_SM, PRIMARY_FOREGROUND)),
                    ),
            )
    }
}

pub(super) fn ribbon_chip_btn(
    id: impl Into<ElementId>,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(RIBBON_CTRL_H))
        .px(px(SPACE_2))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(rgb(if active { ACCENT_BORDER } else { BORDER }))
        .bg(rgb(if active { ACCENT } else { CARD }))
        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .on_click(on_click)
        .child(
            div()
                .text_size(px(TYPE_RIBBON_ITEM.size))
                .text_color(rgb(if active {
                    ACCENT_FOREGROUND
                } else {
                    FOREGROUND
                }))
                .child(label),
        )
}

fn toolbar_icon_btn(
    id: &'static str,
    icon_data: &'static str,
    tooltip: &'static str,
    enabled: bool,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let fg = if !enabled {
        DISABLED_FOREGROUND
    } else if active {
        ACCENT_FOREGROUND
    } else {
        FOREGROUND
    };
    let mut base = div()
        .id(id)
        .w(px(TOOLBAR_BTN_SIZE))
        .h(px(TOOLBAR_BTN_SIZE))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(rgb(if active { ACCENT_BORDER } else { BACKGROUND }))
        .bg(rgb(if active { ACCENT } else { BACKGROUND }))
        .flex()
        .items_center()
        .justify_center()
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .child(svg_icon(icon_data, ICON_MD, fg));

    if enabled {
        base = base
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
            .on_click(on_click);
    }
    base
}
