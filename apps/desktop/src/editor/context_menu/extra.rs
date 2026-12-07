//! Context menu builders for Logo (including size scaling), attached Document callouts,
//! bottom Visio Sheet tabs, empty canvas (shapes, columns, page breaks), and shared row widgets.

use flow_core::{
    DEFAULT_LOGO_SCALE_PCT, DEFAULT_MAX_COLS_PER_PAGE, DocumentStyle, LOGO_SCALE_STEP_PCT,
    MAX_LOGO_SCALE_PCT, MIN_LOGO_SCALE_PCT, Point, StepKind, delete_column, insert_column,
    page_break_columns, set_document, set_document_style, toggle_page_break,
};
use gpui::{
    Context, Div, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, px, rgb,
};
use gpui_component::h_flex;

use super::super::FlowchartEditor;
use super::super::actions::{PasteClipboard, ZoomFit};
use super::super::pointer::nearest_page_break_column;
use super::super::state::{
    CONTEXT_MENU_SLOT, ContextMenuState, ContextMenuTarget, HeaderSelection,
};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BORDER, BORDER_SUBTLE, CARD, DESTRUCTIVE, FOREGROUND,
    HOVER, MUTED_FOREGROUND, RADIUS_SM, SPACE_0_5, SPACE_1, SPACE_2, TYPE_CONTROL, TYPE_LABEL,
    font_features_tabular,
};

macro_rules! mod_key {
    ($suffix:literal) => {{
        #[cfg(target_os = "macos")]
        {
            concat!("Cmd+", $suffix)
        }
        #[cfg(not(target_os = "macos"))]
        {
            concat!("Ctrl+", $suffix)
        }
    }};
}

impl FlowchartEditor {
    /// Select the header title or code under a right-click and target it with the menu.
    pub(super) fn select_header_for_menu(
        &mut self,
        field: HeaderSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ContextMenuTarget {
        self.selection.clear();
        self.selected_lane = None;
        self.update_chrome(|chrome| {
            chrome.selected_header = Some(field);
            chrome.selected_document = None;
        });
        self.sync_inspector_inputs(window, cx);
        ContextMenuTarget::Header(field)
    }

    pub(super) fn populate_header_menu(
        panel: Stateful<Div>,
        field: HeaderSelection,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (label, key) = match field {
            HeaderSelection::Title => ("Flowchart Title", "title"),
            HeaderSelection::Code => ("Flowchart Code", "code"),
        };
        panel.child(ctx_section_label(label)).child(ctx_item(
            "ctx-header-edit",
            "Edit Text",
            Some("F2"),
            false,
            cx.listener(move |this, _, window, cx| {
                this.slots
                    .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                this.begin_inline_header_edit(key, window, cx);
            }),
        ))
    }

    pub(super) fn populate_logo_menu(
        &self,
        mut panel: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let has_logo = self.flow().logo.is_some();
        let pct = self.flow().effective_logo_scale_pct();
        let can_shrink = pct > MIN_LOGO_SCALE_PCT;
        let can_grow = pct < MAX_LOGO_SCALE_PCT;

        panel = panel.child(ctx_section_label("Flowchart Logo"));

        if has_logo {
            let smaller_pct = pct
                .saturating_sub(LOGO_SCALE_STEP_PCT)
                .max(MIN_LOGO_SCALE_PCT);
            let larger_pct = pct
                .saturating_add(LOGO_SCALE_STEP_PCT)
                .min(MAX_LOGO_SCALE_PCT);
            panel = panel
                .child(
                    h_flex()
                        .w_full()
                        .h(px(30.0))
                        .px(px(SPACE_2))
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(TYPE_CONTROL.size))
                                .text_color(rgb(FOREGROUND))
                                .child("Size"),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(SPACE_1))
                                .child(size_step_btn(
                                    "ctx-logo-smaller",
                                    "-",
                                    can_shrink,
                                    cx.listener(move |this, _, _, cx| {
                                        this.action_set_logo_scale_pct(Some(smaller_pct), cx);
                                    }),
                                ))
                                .child(
                                    div()
                                        .id("ctx-logo-reset-size")
                                        .w(px(42.0))
                                        .h(px(22.0))
                                        .rounded(px(RADIUS_SM))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(HOVER)))
                                        .font_features(font_features_tabular())
                                        .text_size(px(TYPE_LABEL.size))
                                        .text_color(rgb(if pct == DEFAULT_LOGO_SCALE_PCT {
                                            MUTED_FOREGROUND
                                        } else {
                                            ACCENT_FOREGROUND
                                        }))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.action_set_logo_scale_pct(None, cx);
                                        }))
                                        .child(format!("{pct}%")),
                                )
                                .child(size_step_btn(
                                    "ctx-logo-larger",
                                    "+",
                                    can_grow,
                                    cx.listener(move |this, _, _, cx| {
                                        this.action_set_logo_scale_pct(Some(larger_pct), cx);
                                    }),
                                )),
                        ),
                )
                .child(ctx_divider())
                .child(ctx_item(
                    "ctx-logo-replace",
                    "Replace Logo Image...",
                    None,
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.action_replace_logo(cx);
                    }),
                ))
                .child(ctx_divider())
                .child(ctx_item(
                    "ctx-logo-remove",
                    "Remove Logo",
                    None,
                    true,
                    cx.listener(|this, _, _, cx| {
                        this.action_remove_logo(cx);
                    }),
                ));
        } else {
            panel = panel.child(ctx_item(
                "ctx-logo-add",
                "Add Logo Image...",
                None,
                false,
                cx.listener(|this, _, _, cx| {
                    this.action_replace_logo(cx);
                }),
            ));
        }
        panel
    }

    pub(super) fn populate_document_menu(
        &self,
        mut panel: Stateful<Div>,
        step_id: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let doc_style = self
            .flow()
            .steps
            .iter()
            .find(|s| s.id == step_id)
            .map_or(DocumentStyle::Single, |s| s.document_style);
        let id_edit = step_id.clone();
        let id_single = step_id.clone();
        let id_multi = step_id.clone();
        let id_remove = step_id;

        panel = panel
            .child(ctx_section_label("Document"))
            .child(ctx_item(
                "ctx-doc-edit",
                "Edit Document Text",
                Some("F2"),
                false,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.begin_inline_document_edit(&id_edit, window, cx);
                }),
            ))
            .child(ctx_divider())
            .child(ctx_kind_item(
                "ctx-doc-single",
                "Single Document",
                doc_style == DocumentStyle::Single,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.apply_edit_and_sync(
                        |f| set_document_style(f, &id_single, DocumentStyle::Single),
                        window,
                        cx,
                    );
                }),
            ))
            .child(ctx_kind_item(
                "ctx-doc-multi",
                "Multiple Documents",
                doc_style == DocumentStyle::Multiple,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.apply_edit_and_sync(
                        |f| set_document_style(f, &id_multi, DocumentStyle::Multiple),
                        window,
                        cx,
                    );
                }),
            ))
            .child(ctx_divider())
            .child(ctx_item(
                "ctx-doc-remove",
                "Delete Document",
                Some("Del"),
                true,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.update_chrome(|chrome| chrome.selected_document = None);
                    this.apply_edit_and_sync(|f| set_document(f, &id_remove, None), window, cx);
                }),
            ));
        panel
    }

    pub(super) fn populate_sheet_tab_menu(
        &self,
        mut panel: Stateful<Div>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let sheet_count = self.sheets.len();
        let can_delete = sheet_count > 1;
        let can_left = index > 0;
        let can_right = index + 1 < sheet_count;

        panel = panel
            .child(ctx_section_label("Sheet"))
            .child(ctx_item(
                "ctx-sheet-rename",
                "Rename Sheet",
                None,
                false,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.switch_sheet(index, window, cx);
                    this.begin_inline_sheet_rename(index, window, cx);
                }),
            ))
            .child(ctx_item(
                "ctx-sheet-duplicate",
                "Duplicate Sheet",
                None,
                false,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.duplicate_sheet(index, window, cx);
                }),
            ));

        if can_left || can_right {
            panel = panel.child(ctx_divider());
            if can_left {
                panel = panel.child(ctx_item(
                    "ctx-sheet-left",
                    "Move Left",
                    None,
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.slots
                            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                        this.move_sheet(index, -1, cx);
                    }),
                ));
            }
            if can_right {
                panel = panel.child(ctx_item(
                    "ctx-sheet-right",
                    "Move Right",
                    None,
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.slots
                            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                        this.move_sheet(index, 1, cx);
                    }),
                ));
            }
        }

        if can_delete {
            panel = panel.child(ctx_divider()).child(ctx_item(
                "ctx-sheet-delete",
                "Delete Sheet",
                None,
                true,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.delete_sheet(index, window, cx);
                }),
            ));
        }

        panel
    }

    pub(super) fn populate_empty_menu(
        &self,
        mut panel: Stateful<Div>,
        world_pt: Point,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let cached = self.cached_full_layout();
        let layout = &*cached.layout;
        let nearest_col = nearest_page_break_column(layout, world_pt.x);
        let active_breaks = page_break_columns(self.flow(), DEFAULT_MAX_COLS_PER_PAGE);
        let clicked_col: Option<u16> = layout
            .columns
            .iter()
            .enumerate()
            .find(|(_, band)| world_pt.x >= band.x && world_pt.x <= band.right())
            .and_then(|(idx, _)| u16::try_from(idx).ok());

        panel = panel
            .child(ctx_section_label("Add Shape Here"))
            .children(StepKind::STENCIL.into_iter().map(|kind| {
                ctx_item(
                    format!("ctx-add-{kind:?}"),
                    format!("Add {}", kind.label()),
                    None,
                    false,
                    cx.listener(move |this, _, window, cx| {
                        this.place_shape_from_context_menu(kind, world_pt, window, cx);
                    }),
                )
            }))
            .child(ctx_divider());

        let insert_col_at = clicked_col.or(nearest_col);
        if let Some(col_at) = insert_col_at {
            let col_display = usize::from(col_at) + 1;
            panel = panel.child(ctx_item(
                "ctx-empty-insert-col",
                format!("Insert Column Before Col {col_display}"),
                None,
                false,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.apply_edit_and_sync(|flow| insert_column(flow, col_at), window, cx);
                    this.set_status(
                        format!("Inserted empty column before column {col_display}."),
                        false,
                        cx,
                    );
                }),
            ));
        }
        if let Some(del_col) = clicked_col
            && layout.columns.len() > 1
        {
            let col_display = usize::from(del_col) + 1;
            panel = panel.child(ctx_item(
                "ctx-empty-delete-col",
                format!("Delete Column {col_display}"),
                None,
                true,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.apply_edit_and_sync(|flow| delete_column(flow, del_col), window, cx);
                    this.set_status(format!("Deleted column {col_display}."), false, cx);
                }),
            ));
        }
        if insert_col_at.is_some() {
            panel = panel.child(ctx_divider());
        }

        if let Some(seam_col) = nearest_col {
            let col_display = usize::from(seam_col) + 1;
            let exists = active_breaks.contains(&seam_col);
            let label = if exists {
                format!("Remove Page Break (Col {col_display})")
            } else {
                format!("Insert Page Break Before Col {col_display}")
            };
            panel = panel.child(ctx_item(
                "ctx-empty-toggle-pb",
                label,
                None,
                false,
                cx.listener(move |this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.apply_edit_and_sync(
                        |flow| toggle_page_break(flow, seam_col, DEFAULT_MAX_COLS_PER_PAGE),
                        window,
                        cx,
                    );
                    this.set_status(
                        if exists {
                            format!("Removed page break before column {col_display}.")
                        } else {
                            format!("Inserted page break before column {col_display}.")
                        },
                        false,
                        cx,
                    );
                }),
            ));
        }
        if nearest_col.is_some() {
            panel = panel.child(ctx_divider());
        }
        if self.has_clipboard(cx) {
            panel = panel.child(ctx_item(
                "ctx-empty-paste",
                "Paste",
                Some(mod_key!("V")),
                false,
                cx.listener(|this, _, window, cx| {
                    this.slots
                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                    this.action_paste(&PasteClipboard, window, cx);
                }),
            ));
        }
        panel.child(ctx_item(
            "ctx-empty-fit",
            "Fit to Window",
            Some(mod_key!("0")),
            false,
            cx.listener(|this, _, window, cx| {
                this.slots
                    .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                this.action_zoom_fit(&ZoomFit, window, cx);
            }),
        ))
    }
}

fn size_step_btn(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let mut el = div()
        .id(id)
        .w(px(22.0))
        .h(px(22.0))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(rgb(if enabled { BORDER } else { BORDER_SUBTLE }))
        .bg(rgb(CARD))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(TYPE_CONTROL.size))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(if enabled {
            FOREGROUND
        } else {
            MUTED_FOREGROUND
        }))
        .child(label);
    if enabled {
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)).border_color(rgb(ACCENT_BORDER)))
            .on_click(on_click);
    }
    el
}

pub(super) fn ctx_divider() -> impl IntoElement {
    div()
        .w_full()
        .h(px(1.0))
        .my(px(SPACE_1))
        .bg(rgb(BORDER_SUBTLE))
}

pub(super) fn ctx_section_label(label: &'static str) -> impl IntoElement {
    div()
        .px(px(SPACE_2))
        .py(px(SPACE_0_5))
        .text_size(px(TYPE_LABEL.size))
        .line_height(px(TYPE_LABEL.line_height))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(MUTED_FOREGROUND))
        .child(label)
}

pub(super) fn ctx_item(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    shortcut: Option<&'static str>,
    danger: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let fg = if danger { DESTRUCTIVE } else { FOREGROUND };
    let mut row = h_flex()
        .id(ElementId::Name(id.into()))
        .w_full()
        .h(px(28.0))
        .px(px(SPACE_2))
        .rounded(px(RADIUS_SM))
        .items_center()
        .justify_between()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)))
        .on_click(on_click)
        .child(
            div()
                .text_size(px(TYPE_CONTROL.size))
                .line_height(px(TYPE_CONTROL.line_height))
                .text_color(rgb(fg))
                .child(label.into()),
        );
    if let Some(sc) = shortcut {
        row = row.child(
            div()
                .text_size(px(TYPE_LABEL.size))
                .line_height(px(TYPE_LABEL.line_height))
                .text_color(rgb(MUTED_FOREGROUND))
                .child(sc),
        );
    }
    row
}

pub(super) fn ctx_kind_item(
    id: impl Into<SharedString>,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(ElementId::Name(id.into()))
        .w_full()
        .h(px(26.0))
        .px(px(SPACE_2))
        .rounded(px(RADIUS_SM))
        .bg(rgb(if active { ACCENT } else { CARD }))
        .items_center()
        .justify_between()
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(if active { ACCENT } else { HOVER })))
        .on_click(on_click)
        .child(
            div()
                .text_size(px(TYPE_CONTROL.size))
                .line_height(px(TYPE_CONTROL.line_height))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if active {
                    ACCENT_FOREGROUND
                } else {
                    FOREGROUND
                }))
                .child(label),
        )
        .children(active.then(|| {
            div()
                .text_size(px(TYPE_LABEL.size))
                .text_color(rgb(ACCENT_FOREGROUND))
                .child("Current")
        }))
}
