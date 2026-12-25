//! Floating right-click context menu helpers and Logo / Header / Document / `PageBreak` /
//! `SheetTab` / Empty-canvas item builders.

use flow_core::{
    DEFAULT_LOGO_SCALE_PCT, DEFAULT_MAX_COLS_PER_PAGE, DocumentStyle, LOGO_SCALE_STEP_PCT,
    MAX_LOGO_SCALE_PCT, MIN_LOGO_SCALE_PCT, Point, StepKind, compact_grid, delete_column,
    insert_column, insert_lane_at, place_step, place_step_in_new_column, place_step_in_new_track,
    renumber, reset_page_breaks, set_document, set_document_style, step_at_slot, toggle_page_break,
};
use rune::{Cursor, El, Tx, el, row};

use super::super::FlowchartEditor;
use super::super::icons::{shape_icon_svg, svg_icon};
use super::super::pointer::nearest_page_break_column;
use super::super::state::{CONTEXT_MENU_SLOT, ContextMenuState, HeaderSelection};
use crate::canvas_geom::{GridDropTarget, hit_drop_target};
use crate::theme::{
    ACCENT, ACCENT_FOREGROUND, BORDER_SUBTLE, CARD, DESTRUCTIVE, FOREGROUND, HOVER, RADIUS_SM,
    SPACE_0_5, SPACE_1, SPACE_2, TYPE_CAPTION, TYPE_CONTROL, WEIGHT_MEDIUM, WEIGHT_NORMAL, rgb,
    typeset, typeset_with,
};

pub(super) fn ctx_divider() -> El {
    el().w_full().h(1.0).my(SPACE_0_5).fill(rgb(BORDER_SUBTLE))
}

pub(super) fn ctx_section_label(label: &str) -> El {
    el().w_full()
        .px(SPACE_2)
        .pt(SPACE_1)
        .pb(2.0)
        .child(typeset(TYPE_CAPTION, label))
}

pub(super) fn ctx_item(
    key: String,
    label: &str,
    shortcut: Option<&str>,
    destructive: bool,
    on_press: impl Fn(&mut FlowchartEditor, &mut Tx) + 'static,
) -> El {
    let color = if destructive { DESTRUCTIVE } else { FOREGROUND };
    let mut r = row()
        .key(key)
        .w_full()
        .h(26.0)
        .px(SPACE_2)
        .items_center()
        .justify_between()
        .radius(RADIUS_SM)
        .fill(rgb(CARD))
        .hover(rgb(HOVER))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
            s.slots.update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
            on_press(s, tx);
        })
        .child(typeset_with(TYPE_CONTROL, WEIGHT_NORMAL, color, label));
    if let Some(sc) = shortcut {
        r = r.child(typeset(TYPE_CAPTION, sc));
    }
    r
}

pub(super) fn ctx_kind_item(
    key: String,
    kind: StepKind,
    active: bool,
    on_press: impl Fn(&mut FlowchartEditor, &mut Tx) + 'static,
) -> El {
    let fg = if active {
        ACCENT_FOREGROUND
    } else {
        FOREGROUND
    };
    row()
        .key(key)
        .w_full()
        .h(26.0)
        .px(SPACE_2)
        .gap(SPACE_2)
        .items_center()
        .radius(RADIUS_SM)
        .fill(rgb(if active { ACCENT } else { CARD }))
        .hover(rgb(if active { ACCENT } else { HOVER }))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
            s.slots.update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
            on_press(s, tx);
        })
        .child(svg_icon(shape_icon_svg(kind), 15.0, fg))
        .child(typeset_with(
            TYPE_CONTROL,
            if active { WEIGHT_MEDIUM } else { WEIGHT_NORMAL },
            fg,
            kind.label(),
        ))
}

impl FlowchartEditor {
    pub(super) fn build_document_menu_items(&self, step_id: &str) -> Vec<El> {
        let Some(step) = self.flow().steps.iter().find(|s| s.id == step_id) else {
            return Vec::new();
        };
        let sid_edit = step_id.to_owned();
        let sid_single = step_id.to_owned();
        let sid_multi = step_id.to_owned();
        let sid_del = step_id.to_owned();
        let is_multi = step.document_style == DocumentStyle::Multiple;

        vec![
            ctx_item(
                "ctx-doc-edit".to_owned(),
                "Edit Document Text",
                Some("F2"),
                false,
                move |s, tx| {
                    s.begin_inline_document_edit(&sid_edit, tx);
                },
            ),
            ctx_divider(),
            ctx_item(
                "ctx-doc-single".to_owned(),
                if is_multi {
                    "Single Document"
                } else {
                    "Single Document (Active)"
                },
                None,
                false,
                move |s, tx| {
                    s.apply_edit_and_sync(
                        |f| set_document_style(f, &sid_single, DocumentStyle::Single),
                        Some(tx),
                    );
                },
            ),
            ctx_item(
                "ctx-doc-multi".to_owned(),
                if is_multi {
                    "Multiple Documents (Active)"
                } else {
                    "Multiple Documents"
                },
                None,
                false,
                move |s, tx| {
                    s.apply_edit_and_sync(
                        |f| set_document_style(f, &sid_multi, DocumentStyle::Multiple),
                        Some(tx),
                    );
                },
            ),
            ctx_divider(),
            ctx_item(
                "ctx-doc-del".to_owned(),
                "Remove Document",
                Some("Del"),
                true,
                move |s, tx| {
                    s.update_chrome(|c| c.selected_document = None);
                    s.apply_edit_and_sync(|f| set_document(f, &sid_del, None), Some(tx));
                },
            ),
        ]
    }

    pub(super) fn build_logo_menu_items(&self) -> Vec<El> {
        let cur_pct = self.flow().effective_logo_scale_pct();
        let smaller = cur_pct
            .saturating_sub(LOGO_SCALE_STEP_PCT)
            .max(MIN_LOGO_SCALE_PCT);
        let larger = cur_pct
            .saturating_add(LOGO_SCALE_STEP_PCT)
            .min(MAX_LOGO_SCALE_PCT);
        let scale_row = row()
            .w_full()
            .h(28.0)
            .px(SPACE_2)
            .items_center()
            .justify_between()
            .child(typeset(TYPE_CAPTION, format!("Size: {cur_pct}%")))
            .child(
                row()
                    .gap(SPACE_1)
                    .child(
                        el().key("ctx-logo-minus")
                            .size(22.0, 22.0)
                            .center()
                            .radius(RADIUS_SM)
                            .hover(rgb(HOVER))
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                                s.action_set_logo_scale_pct(Some(smaller), tx);
                            })
                            .child(typeset_with(TYPE_CONTROL, WEIGHT_MEDIUM, FOREGROUND, "-")),
                    )
                    .child(
                        el().key("ctx-logo-reset")
                            .px(6.0)
                            .h(22.0)
                            .center()
                            .radius(RADIUS_SM)
                            .hover(rgb(HOVER))
                            .cursor(Cursor::Pointer)
                            .on_press(|s: &mut FlowchartEditor, tx: &mut Tx| {
                                s.action_set_logo_scale_pct(None, tx);
                            })
                            .child(typeset(TYPE_CAPTION, format!("{DEFAULT_LOGO_SCALE_PCT}%"))),
                    )
                    .child(
                        el().key("ctx-logo-plus")
                            .size(22.0, 22.0)
                            .center()
                            .radius(RADIUS_SM)
                            .hover(rgb(HOVER))
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut FlowchartEditor, tx: &mut Tx| {
                                s.action_set_logo_scale_pct(Some(larger), tx);
                            })
                            .child(typeset_with(TYPE_CONTROL, WEIGHT_MEDIUM, FOREGROUND, "+")),
                    ),
            );
        vec![
            scale_row,
            ctx_divider(),
            ctx_item(
                "ctx-logo-replace".to_owned(),
                "Replace Logo Image...",
                None,
                false,
                Self::action_replace_logo,
            ),
            ctx_item(
                "ctx-logo-remove".to_owned(),
                "Remove Logo",
                None,
                true,
                |s, tx| {
                    s.action_remove_logo(tx);
                },
            ),
        ]
    }

    #[allow(clippy::unused_self)]
    pub(super) fn build_header_menu_items(&self, hdr: HeaderSelection) -> Vec<El> {
        let key = match hdr {
            HeaderSelection::Title => "title",
            HeaderSelection::Code => "code",
        };
        let label = match hdr {
            HeaderSelection::Title => "Edit Title Text",
            HeaderSelection::Code => "Edit Code Text",
        };
        vec![ctx_item(
            "ctx-header-edit".to_owned(),
            label,
            Some("F2"),
            false,
            move |s, tx| s.begin_inline_header_edit(key, tx),
        )]
    }

    #[allow(clippy::unused_self)]
    pub(super) fn build_page_break_menu_items(&self, col: u16) -> Vec<El> {
        vec![
            ctx_item(
                "ctx-pb-remove".to_owned(),
                &format!("Remove Page Break (Before Col {})", usize::from(col) + 1),
                None,
                false,
                move |s, tx| {
                    s.apply_edit_and_sync(
                        |f| toggle_page_break(f, col, DEFAULT_MAX_COLS_PER_PAGE),
                        Some(tx),
                    );
                },
            ),
            ctx_item(
                "ctx-pb-reset".to_owned(),
                "Turn Off Page Splitting",
                None,
                true,
                |s, tx| {
                    s.apply_edit_and_sync(reset_page_breaks, Some(tx));
                },
            ),
        ]
    }

    pub(super) fn build_sheet_tab_menu_items(&self, index: usize) -> Vec<El> {
        let count = self.sheets.len();
        let mut items = vec![
            ctx_item(
                "ctx-tab-rename".to_owned(),
                "Rename Sheet",
                None,
                false,
                move |s, tx| {
                    s.begin_inline_sheet_rename(index, tx);
                },
            ),
            ctx_item(
                "ctx-tab-dup".to_owned(),
                "Duplicate Sheet",
                None,
                false,
                move |s, tx| s.duplicate_sheet(index, tx),
            ),
        ];
        if index > 0 {
            items.push(ctx_item(
                "ctx-tab-left".to_owned(),
                "Move Left",
                None,
                false,
                move |s, tx| s.move_sheet(index, -1, tx),
            ));
        }
        if index + 1 < count {
            items.push(ctx_item(
                "ctx-tab-right".to_owned(),
                "Move Right",
                None,
                false,
                move |s, tx| s.move_sheet(index, 1, tx),
            ));
        }
        if count > 1 {
            items.push(ctx_divider());
            items.push(ctx_item(
                "ctx-tab-del".to_owned(),
                "Delete Sheet",
                None,
                true,
                move |s, tx| s.delete_sheet(index, tx),
            ));
        }
        items
    }

    pub(super) fn build_empty_menu_items(&self, world_pt: Point) -> Vec<El> {
        let mut items = vec![ctx_section_label("Insert Shape Here")];
        for kind in StepKind::STENCIL {
            items.push(ctx_kind_item(
                format!("ctx-ins-{kind:?}"),
                kind,
                false,
                move |s, tx| {
                    let cached = s.cached_full_layout();
                    let flow = s.flow().clone();
                    if let Some(target) = hit_drop_target(&flow, &cached.layout, world_pt) {
                        let (next, added) = match target {
                            GridDropTarget::Cell(slot) => {
                                if step_at_slot(&flow, &slot).is_some() {
                                    place_step_in_new_column(
                                        &flow, kind, &slot.lane, slot.track, slot.col,
                                    )
                                } else {
                                    place_step(&flow, kind, slot)
                                }
                            }
                            GridDropTarget::InsertColumn { lane, track, col } => {
                                place_step_in_new_column(&flow, kind, &lane, track, col)
                            }
                            GridDropTarget::InsertTrack {
                                lane,
                                insert_track,
                                col,
                            } => place_step_in_new_track(&flow, kind, &lane, insert_track, col),
                        };
                        if let Some(new_id) = added
                            && s.history_mut().push(next)
                        {
                            s.selection.clear();
                            s.selection.insert(new_id.clone());
                            s.reconcile_after_flow_change(Some(tx));
                            s.sync_inspector_inputs();
                            s.begin_inline_edit(&new_id, tx);
                        }
                    }
                },
            ));
        }
        items.push(ctx_divider());
        items.push(ctx_item(
            "ctx-paste".to_owned(),
            "Paste",
            None,
            false,
            |s, tx| {
                s.action_paste(tx);
            },
        ));
        items.push(ctx_item(
            "ctx-add-lane".to_owned(),
            "Add Swimlane",
            None,
            false,
            |s, tx| {
                let idx = s.flow().lanes.len();
                let name = format!("Role {}", idx + 1);
                s.apply_edit_and_sync(|f| insert_lane_at(f, idx, &name).0, Some(tx));
            },
        ));
        let cached = self.cached_full_layout();
        let clicked_col = cached
            .layout
            .columns
            .iter()
            .find(|c| world_pt.x >= c.x && world_pt.x <= c.x + c.width)
            .map(|c| c.col);
        let nearest_col = nearest_page_break_column(&cached.layout, world_pt.x);
        if let Some(col_at) = clicked_col.or(nearest_col) {
            let col_display = usize::from(col_at) + 1;
            items.push(ctx_item(
                "ctx-empty-insert-col".to_owned(),
                &format!("Insert Column Before Col {col_display}"),
                None,
                false,
                move |s, tx| {
                    s.apply_edit_and_sync(|f| insert_column(f, col_at), Some(tx));
                    s.set_status(
                        format!("Inserted empty column before column {col_display}."),
                        false,
                    );
                },
            ));
        }
        if let Some(del_col) = clicked_col
            && cached.layout.columns.len() > 1
        {
            let col_display = usize::from(del_col) + 1;
            items.push(ctx_item(
                "ctx-empty-delete-col".to_owned(),
                &format!("Delete Column {col_display}"),
                None,
                true,
                move |s, tx| {
                    s.apply_edit_and_sync(|f| delete_column(f, del_col), Some(tx));
                    s.set_status(format!("Deleted column {col_display}."), false);
                },
            ));
        }
        if let Some(pb_col) = nearest_col {
            items.push(ctx_item(
                "ctx-pb-toggle".to_owned(),
                &format!("Toggle Page Break (Col {})", usize::from(pb_col) + 1),
                None,
                false,
                move |s, tx| {
                    s.apply_edit_and_sync(
                        |f| toggle_page_break(f, pb_col, DEFAULT_MAX_COLS_PER_PAGE),
                        Some(tx),
                    );
                },
            ));
        }
        items.push(ctx_divider());
        items.push(ctx_item(
            "ctx-renumber".to_owned(),
            "Number Shapes",
            None,
            false,
            |s, tx| s.apply_edit_and_sync(renumber, Some(tx)),
        ));
        items.push(ctx_item(
            "ctx-compact".to_owned(),
            "Compact Grid",
            None,
            false,
            |s, tx| s.apply_edit_and_sync(compact_grid, Some(tx)),
        ));
        items
    }
}
