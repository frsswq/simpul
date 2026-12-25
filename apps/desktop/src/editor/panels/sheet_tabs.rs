//! Bottom multi-sheet tab strip with inline tab rename and horizontal drag-to-reorder.

use rune::{Cursor, Drag, El, Phase, PointerPress, ScrollSpec, Tx, el, row, text_input};
use simpul_kernel::Slot;

use super::super::FlowchartEditor;
use super::super::icons::{ICON_PLUS, svg_icon};
use super::super::state::{
    CONTEXT_MENU_SLOT, EditorMode, sheet_tab_drop_target_index, sheet_tab_insert_index_at,
    should_show_sheet_tab_tooltips,
};
use crate::theme::{
    ACCENT, BACKGROUND, BORDER, BORDER_SUBTLE, CARD, CARD_FOREGROUND, HOVER, ICON_SM,
    MUTED_FOREGROUND, PAGE_TAB_HEIGHT, PRIMARY, RADIUS_XS, RING, SPACE_1, SPACE_2_5, SPACE_3,
    TYPE_RIBBON_ITEM, WEIGHT_MEDIUM, WEIGHT_NORMAL, rgb, typeset_with,
};

const SHEET_TAB_EDIT_H: f32 = 22.0;

/// Sheet tab strip geometry cache for drag-to-reorder hit testing.
#[derive(Default)]
pub(in crate::editor) struct SheetTabScroll {
    pub strip_rect: [f32; 4],
    pub tab_rects: Vec<[f32; 4]>,
}

impl SheetTabScroll {
    pub(in crate::editor) fn reset_shown(&mut self) {
        self.tab_rects.clear();
    }

    pub(in crate::editor) fn drag_target(
        &self,
        sheet_count: usize,
        win: [f32; 2],
    ) -> Option<usize> {
        let [left, top, w, h] = self.strip_rect;
        if w <= 1.0 || h <= 1.0 {
            return None;
        }
        let right = left + w;
        let bottom = top + h;
        if win[0] < left - 24.0
            || win[0] > right + 24.0
            || win[1] < top - 18.0
            || win[1] > bottom + 18.0
        {
            return None;
        }
        if self.tab_rects.len() != sheet_count {
            let approx_w = (w / sheet_count.max(1) as f32).clamp(64.0, 128.0);
            let mids: Vec<f64> = (0..sheet_count)
                .map(|i| f64::from(left + approx_w * (i as f32 + 0.5)))
                .collect();
            return Some(sheet_tab_insert_index_at(&mids, f64::from(win[0])));
        }
        let mids: Vec<f64> = self
            .tab_rects
            .iter()
            .map(|r| f64::from(r[0] + r[2] * 0.5))
            .collect();
        Some(sheet_tab_insert_index_at(&mids, f64::from(win[0])))
    }
}

pub(in crate::editor) static SHEET_TAB_SCROLL_SLOT: Slot<SheetTabScroll> = Slot::new();

impl FlowchartEditor {
    /// Render the bottom scrollable sheet tab bar with inline rename, drag reorder, and `+`.
    pub(in crate::editor) fn render_sheet_tab_bar(&self) -> El {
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
        let is_tab_drag = matches!(self.mode, EditorMode::DraggingSheetTab { .. });
        let show_tooltips =
            !is_tab_drag && should_show_sheet_tab_tooltips(self.slots.get(&CONTEXT_MENU_SLOT));
        let drop_gap = dragging_tab.and_then(|(from_idx, gap_opt)| {
            let gap = gap_opt?;
            sheet_tab_drop_target_index(self.sheets.len(), from_idx, gap).map(|_| gap)
        });

        let mut tabs_row = row().items_end().gap(SPACE_1).h_full();
        for (idx, sheet) in self.sheets.iter().enumerate() {
            if drop_gap == Some(idx) {
                tabs_row = tabs_row.child(el().w(2.0).h(20.0).mb(2.0).fill(rgb(PRIMARY)));
            }
            let is_active = idx == self.active_sheet;
            if editing_tab == Some(idx) {
                let edit_box = text_input(&self.inline_editor, TYPE_RIBBON_ITEM.to_rune())
                    .key("inline-editor")
                    .label("Sheet name")
                    .single_line()
                    .w_full()
                    .color(rgb(CARD_FOREGROUND))
                    .on_edit(|s: &mut FlowchartEditor| &mut s.inline_editor)
                    .on_submit(|s: &mut FlowchartEditor, tx: &mut Tx| {
                        let val = s.inline_editor.text.clone();
                        s.commit_inline_edit(Some(val), Some(tx));
                    });
                tabs_row = tabs_row.child(
                    row()
                        .key(format!("sheet-tab-edit-{idx}"))
                        .w(124.0)
                        .h(SHEET_TAB_EDIT_H)
                        .px(SPACE_1)
                        .items_center()
                        .radius(RADIUS_XS)
                        .fill(rgb(CARD))
                        .border(1.0, rgb(RING))
                        .child(edit_box),
                );
            } else {
                let is_dragged = dragging_tab.is_some_and(|(from, _)| from == idx);
                let mut tab = row()
                    .key(format!("sheet-tab-{idx}"))
                    .h(if is_active { 24.0 } else { 22.0 })
                    .px(SPACE_2_5)
                    .max_w(164.0)
                    .items_center()
                    .radius(RADIUS_XS)
                    .fill(rgb(if is_dragged {
                        ACCENT
                    } else if is_active {
                        CARD
                    } else {
                        BACKGROUND
                    }))
                    .border_sides(
                        if is_active {
                            [1.0, 1.0, 2.0, 1.0]
                        } else {
                            [1.0, 1.0, 0.0, 1.0]
                        },
                        rgb(if is_active { PRIMARY } else { BORDER_SUBTLE }),
                    )
                    .hover(rgb(if is_active { CARD } else { HOVER }))
                    .cursor(Cursor::Pointer)
                    .on_secondary_press(
                        move |s: &mut FlowchartEditor, at: PointerPress, _tx: &mut Tx| {
                            s.open_sheet_tab_context_menu(idx, at);
                        },
                    )
                    .on_drag(
                        move |s: &mut FlowchartEditor, drag: &mut Drag, tx: &mut Tx| match drag
                            .phase
                        {
                            Phase::Down => {
                                if drag.clicks >= 2 {
                                    s.begin_inline_sheet_rename(idx, tx);
                                } else {
                                    if s.active_sheet != idx {
                                        s.switch_sheet(idx, tx);
                                    }
                                    if s.sheets.len() > 1 {
                                        s.mode = EditorMode::DraggingSheetTab {
                                            from_index: idx,
                                            start_screen_x: f64::from(drag.window[0]),
                                            insert_index: None,
                                            moved: false,
                                        };
                                    }
                                }
                            }
                            Phase::Move => s.on_drag_move(drag.window, tx),
                            Phase::Up => {
                                if drag.cancelled() {
                                    s.mode = EditorMode::Idle;
                                } else {
                                    s.on_drag_up(drag.window, tx);
                                }
                            }
                        },
                    )
                    .child(
                        typeset_with(
                            TYPE_RIBBON_ITEM,
                            if is_active {
                                WEIGHT_MEDIUM
                            } else {
                                WEIGHT_NORMAL
                            },
                            if is_active {
                                CARD_FOREGROUND
                            } else {
                                MUTED_FOREGROUND
                            },
                            sheet.name.as_str(),
                        )
                        .truncate(),
                    );
                if show_tooltips {
                    tab = tab.help(sheet.name.clone());
                }
                tabs_row = tabs_row.child(tab);
            }
        }
        if drop_gap == Some(self.sheets.len()) {
            tabs_row = tabs_row.child(el().w(2.0).h(20.0).mb(2.0).fill(rgb(PRIMARY)));
        }

        let add_btn = el()
            .key("sheet-tab-add")
            .size(22.0, 22.0)
            .center()
            .radius(RADIUS_XS)
            .hover(rgb(HOVER))
            .cursor(Cursor::Pointer)
            .help("Add New Sheet")
            .on_press(|s: &mut FlowchartEditor, tx: &mut Tx| s.add_sheet(tx))
            .child(svg_icon(ICON_PLUS, ICON_SM, MUTED_FOREGROUND));

        row()
            .key("sheet-tab-bar")
            .w_full()
            .h(PAGE_TAB_HEIGHT)
            .px(SPACE_3)
            .gap(SPACE_1)
            .items_center()
            .fill(rgb(BACKGROUND))
            .border_sides([1.0, 0.0, 0.0, 0.0], rgb(BORDER))
            .child(
                row()
                    .key("sheet-tabs-scroll")
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .clip_x()
                    .scroll(ScrollSpec::default())
                    .child(tabs_row),
            )
            .child(add_btn)
    }
}
