//! Row 2 Figma-style format & layout ribbon: Font Family, Bold, Font Size, Horizontal/Vertical
//! Spacing with scope indicator & Reset, and contextual selection controls.

use flow_core::{
    MAX_FONT_SIZE, MIN_FONT_SIZE, TextStylePatch, reset_layout_spacing, set_column_gap,
    set_layout_spacing, set_row_gap,
};
use rune::{Cursor, El, Tx, el, row, text_input};

use super::{
    BOLD_BTN_W, FONT_TRIGGER_W, RIBBON_CTRL_H, SIZE_BOX_W, SPACING_BOX_W, ribbon_chip_btn,
    summarize_text_format,
};
use crate::editor::FlowchartEditor;
use crate::editor::icons::{
    ICON_CHEVRON_DOWN, ICON_ROTATE_CCW, ICON_SPACING_H, ICON_SPACING_V, svg_icon,
};
use crate::editor::state::{HeaderSelection, ToolbarMenu};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, CARD, FOREGROUND,
    FORMAT_BAR_HEIGHT, HOVER, ICON_SM, MUTED_FOREGROUND, RADIUS_SM, SPACE_1, SPACE_1_5, SPACE_2,
    SPACE_3, TYPE_CAPTION, TYPE_NUMERIC, TYPE_RIBBON_ITEM, WEIGHT_BOLD, WEIGHT_NORMAL, rgb,
    toolbar_divider, typeset, typeset_with,
};

impl FlowchartEditor {
    pub(in crate::editor) fn selected_spacing_column(&self) -> Option<u16> {
        let step_id = self.single_selected_step_id()?;
        self.flow()
            .steps
            .iter()
            .find(|s| s.id == step_id)
            .map(|s| s.col)
    }

    pub(in crate::editor) fn selected_spacing_row(&self) -> Option<(String, u16)> {
        if let Some(step_id) = self.single_selected_step_id() {
            return self
                .flow()
                .steps
                .iter()
                .find(|s| s.id == step_id)
                .map(|s| (s.lane.clone(), s.track));
        }
        if let Some(ref lane_id) = self.selected_lane {
            let max_track = self
                .flow()
                .steps
                .iter()
                .filter(|s| s.lane == *lane_id)
                .map(|s| s.track)
                .max()
                .unwrap_or(0);
            return Some((lane_id.clone(), max_track));
        }
        None
    }

    pub(super) fn commit_font_size_input(&mut self, tx: &mut Tx) {
        let raw = self.font_size_input.text.trim().to_owned();
        if let Ok(parsed) = raw.parse::<u16>()
            && let Some(target) = self.current_text_target()
        {
            let clamped = parsed.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
            self.apply_text_patch(&target, TextStylePatch::Size(Some(clamped)), Some(tx));
        } else {
            self.sync_inspector_inputs();
        }
        tx.blur();
    }

    pub(super) fn commit_spacing_h_input(&mut self, tx: &mut Tx) {
        let raw = self.spacing_h_input.text.trim().to_owned();
        if let Ok(parsed) = raw.parse::<u16>() {
            if let Some(col) = self.selected_spacing_column() {
                self.apply_edit_and_sync(|f| set_column_gap(f, col, Some(parsed)), Some(tx));
            } else {
                let mut next_spacing = self.flow().spacing.clone();
                next_spacing.horizontal = Some(parsed);
                self.apply_edit_and_sync(|f| set_layout_spacing(f, next_spacing.clone()), Some(tx));
            }
        } else {
            self.sync_inspector_inputs();
        }
        tx.blur();
    }

    pub(super) fn commit_spacing_v_input(&mut self, tx: &mut Tx) {
        let raw = self.spacing_v_input.text.trim().to_owned();
        if let Ok(parsed) = raw.parse::<u16>() {
            if let Some((lane_id, track)) = self.selected_spacing_row() {
                self.apply_edit_and_sync(
                    |f| set_row_gap(f, &lane_id, track, Some(parsed)),
                    Some(tx),
                );
            } else {
                let mut next_spacing = self.flow().spacing.clone();
                next_spacing.vertical = Some(parsed);
                self.apply_edit_and_sync(|f| set_layout_spacing(f, next_spacing.clone()), Some(tx));
            }
        } else {
            self.sync_inspector_inputs();
        }
        tx.blur();
    }

    pub(super) fn reset_scoped_spacing(&mut self, tx: &mut Tx) {
        let sel_col = self.selected_spacing_column();
        let sel_row = self.selected_spacing_row();
        if sel_col.is_some() || sel_row.is_some() {
            self.apply_edit_and_sync(
                |f| {
                    let mut next = f.clone();
                    if let Some(c) = sel_col {
                        next = set_column_gap(&next, c, None);
                    }
                    if let Some((ref lid, tr)) = sel_row {
                        next = set_row_gap(&next, lid, tr, None);
                    }
                    next
                },
                Some(tx),
            );
            self.set_status("Reset local spacing override to global default.", false);
        } else {
            self.apply_edit_and_sync(reset_layout_spacing, Some(tx));
            self.set_status("Reset all spacing to defaults.", false);
        }
    }

    pub(super) fn render_format_bar(&self) -> El {
        let mut bar = row()
            .key("format-bar")
            .w_full()
            .h(FORMAT_BAR_HEIGHT)
            .px(SPACE_3)
            .gap(SPACE_1_5)
            .items_center()
            .fill(rgb(CARD))
            .border_sides([0.0, 0.0, 1.0, 0.0], rgb(BORDER));

        // 1. Typography group (when any text target is selected)
        if let Some(target) = self.current_text_target() {
            let summary = summarize_text_format(self.flow(), &target);
            let font_label = summary.font.as_deref().unwrap_or("Mixed");
            let font_open = self.toolbar_menu() == ToolbarMenu::FontFamily;
            let size_open = self.toolbar_menu() == ToolbarMenu::FontSize;
            let is_bold = summary.bold == Some(true);
            let bold_target = target.clone();

            let font_trigger = row()
                .key("rb-font-family")
                .w(FONT_TRIGGER_W)
                .h(RIBBON_CTRL_H)
                .px(SPACE_2)
                .items_center()
                .justify_between()
                .radius(RADIUS_SM)
                .fill(rgb(if font_open { ACCENT } else { CARD }))
                .border(1.0, rgb(if font_open { ACCENT_BORDER } else { BORDER }))
                .hover(rgb(if font_open { ACCENT } else { HOVER }))
                .cursor(Cursor::Pointer)
                .help("Font Family")
                .on_press(|s: &mut FlowchartEditor, tx: &mut Tx| {
                    s.toggle_font_family_menu_focus(tx);
                })
                .child(
                    typeset_with(TYPE_RIBBON_ITEM, WEIGHT_NORMAL, FOREGROUND, font_label)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(svg_icon(ICON_CHEVRON_DOWN, 11.0, MUTED_FOREGROUND));

            let bold_btn = el()
                .key("rb-bold")
                .size(BOLD_BTN_W, RIBBON_CTRL_H)
                .center()
                .radius(RADIUS_SM)
                .fill(rgb(if is_bold { ACCENT } else { CARD }))
                .border(1.0, rgb(if is_bold { ACCENT_BORDER } else { BORDER }))
                .hover(rgb(if is_bold { ACCENT } else { HOVER }))
                .cursor(Cursor::Pointer)
                .help("Toggle Bold")
                .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                    s.apply_text_patch(
                        &bold_target,
                        TextStylePatch::Bold(Some(!is_bold)),
                        Some(tx),
                    );
                })
                .child(typeset_with(
                    TYPE_RIBBON_ITEM,
                    WEIGHT_BOLD,
                    if is_bold {
                        ACCENT_FOREGROUND
                    } else {
                        FOREGROUND
                    },
                    "B",
                ));

            let size_input = text_input(&self.font_size_input, TYPE_NUMERIC.to_rune())
                .key("rb-font-size-input")
                .label("Font size")
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .color(rgb(FOREGROUND))
                .placeholder("Mix", rgb(MUTED_FOREGROUND))
                .on_edit(|s: &mut FlowchartEditor| &mut s.font_size_input)
                .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| s.commit_font_size_input(tx));

            let size_box = row()
                .key("rb-font-size")
                .w(SIZE_BOX_W)
                .h(RIBBON_CTRL_H)
                .pl(SPACE_1_5)
                .pr(SPACE_1)
                .items_center()
                .radius(RADIUS_SM)
                .fill(rgb(CARD))
                .border(1.0, rgb(if size_open { ACCENT_BORDER } else { BORDER }))
                .help("Font Size (px)")
                .child(size_input)
                .child(
                    el().key("rb-font-size-drop")
                        .size(16.0, 20.0)
                        .center()
                        .radius(3.0)
                        .hover(rgb(HOVER))
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut FlowchartEditor| {
                            s.update_chrome(|c| c.toolbar_menu.toggle(ToolbarMenu::FontSize));
                        })
                        .child(svg_icon(ICON_CHEVRON_DOWN, 10.0, MUTED_FOREGROUND)),
                );

            bar = bar
                .child(font_trigger)
                .child(bold_btn)
                .child(size_box)
                .child(toolbar_divider());
        }

        // 2. Spacing group with scope chip, H/V numeric inputs, and Reset button
        let sel_col = self.selected_spacing_column();
        let sel_row = self.selected_spacing_row();
        let spacing = &self.flow().spacing;
        let h_override = sel_col.map_or(
            spacing.horizontal.is_some()
                || !spacing.col_gaps.is_empty()
                || spacing.left_margin.is_some()
                || spacing.right_margin.is_some(),
            |c| spacing.col_gaps.contains_key(&c),
        );
        let v_override = sel_row.as_ref().map_or(
            spacing.vertical.is_some() || !spacing.row_gaps.is_empty(),
            |(lid, tr)| {
                spacing
                    .row_gaps
                    .get(lid)
                    .is_some_and(|tracks| tracks.contains_key(tr))
            },
        );
        let scope_label = match (sel_col, &sel_row) {
            (Some(c), Some((_, tr))) => format!("Col {} · R{}", c + 1, tr + 1),
            (Some(c), None) => format!("Col {}", c + 1),
            (None, Some(_)) => "All + Lane".to_owned(),
            (None, None) => "All".to_owned(),
        };

        let h_input = text_input(&self.spacing_h_input, TYPE_NUMERIC.to_rune())
            .key("rb-spacing-h-input")
            .label("Horizontal spacing")
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .color(rgb(FOREGROUND))
            .on_edit(|s: &mut FlowchartEditor| &mut s.spacing_h_input)
            .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| s.commit_spacing_h_input(tx));

        let v_input = text_input(&self.spacing_v_input, TYPE_NUMERIC.to_rune())
            .key("rb-spacing-v-input")
            .label("Vertical spacing")
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .color(rgb(FOREGROUND))
            .on_edit(|s: &mut FlowchartEditor| &mut s.spacing_v_input)
            .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| s.commit_spacing_v_input(tx));

        let spacing_h_box = row()
            .key("rb-spacing-h")
            .w(SPACING_BOX_W)
            .h(RIBBON_CTRL_H)
            .px(SPACE_1_5)
            .gap(SPACE_1)
            .items_center()
            .radius(RADIUS_SM)
            .fill(rgb(if h_override { ACCENT } else { CARD }))
            .border(1.0, rgb(if h_override { ACCENT_BORDER } else { BORDER }))
            .help("Horizontal Spacing (px)")
            .child(svg_icon(
                ICON_SPACING_H,
                ICON_SM,
                if h_override {
                    ACCENT_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                },
            ))
            .child(h_input);

        let spacing_v_box = row()
            .key("rb-spacing-v")
            .w(SPACING_BOX_W)
            .h(RIBBON_CTRL_H)
            .px(SPACE_1_5)
            .gap(SPACE_1)
            .items_center()
            .radius(RADIUS_SM)
            .fill(rgb(if v_override { ACCENT } else { CARD }))
            .border(1.0, rgb(if v_override { ACCENT_BORDER } else { BORDER }))
            .help("Vertical Spacing (px)")
            .child(svg_icon(
                ICON_SPACING_V,
                ICON_SM,
                if v_override {
                    ACCENT_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                },
            ))
            .child(v_input);

        let any_spacing_override = h_override || v_override;
        let reset_btn = el()
            .key("rb-spacing-reset")
            .size(RIBBON_CTRL_H, RIBBON_CTRL_H)
            .center()
            .radius(RADIUS_SM)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .hover(rgb(HOVER))
            .cursor(Cursor::Pointer)
            .help(if sel_col.is_some() || sel_row.is_some() {
                "Reset Selected Spacing Override"
            } else {
                "Reset All Spacing to Defaults"
            })
            .on_press(|s: &mut FlowchartEditor, tx: &mut Tx| s.reset_scoped_spacing(tx))
            .child(svg_icon(
                ICON_ROTATE_CCW,
                ICON_SM,
                if any_spacing_override {
                    ACCENT_FOREGROUND
                } else {
                    MUTED_FOREGROUND
                },
            ));

        bar = bar
            .child(
                el().px(6.0)
                    .h(20.0)
                    .center()
                    .radius(3.0)
                    .fill(rgb(BACKGROUND))
                    .child(typeset(TYPE_CAPTION, scope_label)),
            )
            .child(spacing_h_box)
            .child(spacing_v_box)
            .child(reset_btn);

        // 3. Contextual selection controls
        if let Some(step_id) = self.single_selected_step_id()
            && let Some(step) = self.flow().steps.iter().find(|s| s.id == step_id)
        {
            bar = bar
                .child(toolbar_divider())
                .child(self.render_step_ribbon_controls(step));
        } else if let Some(line_id) = self.single_selected_line_id()
            && let Some(line) = self.flow().lines.iter().find(|l| l.id == line_id)
        {
            bar = bar
                .child(toolbar_divider())
                .child(self.render_line_ribbon_controls(line));
        } else if self.selection.len() > 1 {
            bar = bar
                .child(toolbar_divider())
                .child(self.render_multi_step_ribbon_controls());
        } else if let Some(ref lane_id) = self.selected_lane {
            let lid = lane_id.clone();
            bar = bar.child(toolbar_divider()).child(ribbon_chip_btn(
                "rb-rename-lane",
                "Rename Swimlane",
                false,
                "Rename selected swimlane (F2)",
                move |s, tx| s.begin_inline_lane_edit(&lid, tx),
            ));
        } else if let Some(hdr) = self.selected_header() {
            let key = match hdr {
                HeaderSelection::Title => "title",
                HeaderSelection::Code => "code",
            };
            bar = bar.child(toolbar_divider()).child(ribbon_chip_btn(
                "rb-edit-header",
                "Edit Text",
                false,
                "Edit selected header text (F2)",
                move |s, tx| s.begin_inline_header_edit(key, tx),
            ));
        }

        bar
    }
}
