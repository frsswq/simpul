//! Canvas right-click context menus for shapes, connectors, swimlane headers, and empty canvas.

use std::collections::HashSet;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, FlowLogo, Point, StepKind, frame_of, has_side_override,
    insert_lane_at, layout_flow, page_break_columns, place_step, place_step_in_new_column,
    place_step_in_new_track, remove_items, remove_lane, reset_line_routing, reset_line_sides,
    reset_line_via, reset_page_breaks, step_at_slot, toggle_page_break, update_step_kind,
};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, Point as GpuiPoint, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px, rgb,
};
use gpui_component::{h_flex, v_flex};

use super::FlowchartEditor;
use super::actions::{CopySelected, DuplicateSelected, PasteClipboard, StartConnectMode, ZoomFit};
use super::pointer::{CanvasHit, nearest_page_break_column};
use super::state::{
    CONTEXT_MENU_SLOT, ContextMenuState, ContextMenuTarget, PageViewMode, ToolbarMenu,
};
use crate::canvas_geom::{GridDropTarget, hit_drop_target};
use crate::theme::{
    ACCENT, ACCENT_FOREGROUND, BORDER, BORDER_SUBTLE, CARD, DESTRUCTIVE, FOREGROUND, HOVER,
    MUTED_FOREGROUND, RADIUS_MD, RADIUS_SM, SPACE_0_5, SPACE_1, SPACE_2, TYPE_CONTROL, TYPE_LABEL,
    shadow_popover,
};

const MENU_WIDTH: f32 = 216.0;

impl FlowchartEditor {
    /// Open the compact Logo menu anchored cleanly under the top-left header logo box.
    pub(super) fn open_logo_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        if self.is_command_palette_open() {
            self.close_command_palette(window, cx);
        }
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);

        let frame = frame_of(self.flow());
        let local = self
            .camera
            .world_to_local(Point::new(frame.logo.x, frame.logo.bottom() + 4.0));
        let screen_pos = Point::new(
            f64::from(self.canvas_bounds.origin.x) + local.x,
            f64::from(self.canvas_bounds.origin.y) + local.y,
        );
        self.slots.insert(
            &CONTEXT_MENU_SLOT,
            ContextMenuState::Open {
                screen_pos,
                target: ContextMenuTarget::Logo,
            },
        );
        cx.notify();
    }

    /// Open the floating canvas context menu on right-click (`MouseButton::Right`).
    pub(super) fn open_context_menu(
        &mut self,
        screen: GpuiPoint<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        if self.is_command_palette_open() {
            self.close_command_palette(window, cx);
        }
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);

        if self.mode.is_editing() {
            let value = self.inline_editor.read(cx).value().to_string();
            self.commit_inline_edit(Some(value), window, cx);
        }

        // Single-page view uses rebased page coordinates; switch to `All` before authoring.
        if self.page_view_mode() != PageViewMode::All {
            self.set_page_view(PageViewMode::All, cx);
            self.set_status(
                "Switched to All Pages view for editing. Right-click again to open menu.",
                false,
                cx,
            );
            return;
        }

        let world_pt = self.screen_to_world(screen);
        let target = match self.hit_canvas(screen) {
            CanvasHit::Step(id) => {
                self.selected_lane = None;
                if !self.selection.contains(&id) {
                    self.selection = HashSet::from([id.clone()]);
                    self.sync_inspector_inputs(window, cx);
                }
                ContextMenuTarget::Step(id)
            }
            CanvasHit::Line(id)
            | CanvasHit::LineSegmentHandle { line_id: id, .. }
            | CanvasHit::LineEndpoint { line_id: id, .. } => {
                self.selected_lane = None;
                if !self.selection.contains(&id) {
                    self.selection = HashSet::from([id.clone()]);
                    self.sync_inspector_inputs(window, cx);
                }
                ContextMenuTarget::Line(id)
            }
            CanvasHit::LaneHeader { lane_id, index } => {
                self.selection.clear();
                self.selected_lane = Some(lane_id.clone());
                self.sync_inspector_inputs(window, cx);
                ContextMenuTarget::Lane { lane_id, index }
            }
            CanvasHit::HeaderLogo => ContextMenuTarget::Logo,
            CanvasHit::HeaderTitle => {
                self.begin_inline_header_edit("title", window, cx);
                return;
            }
            CanvasHit::HeaderCode => {
                self.begin_inline_header_edit("code", window, cx);
                return;
            }
            CanvasHit::PageBreak(col) => ContextMenuTarget::PageBreak { col },
            _ => ContextMenuTarget::Empty { world_pt },
        };

        self.slots.insert(
            &CONTEXT_MENU_SLOT,
            ContextMenuState::Open {
                screen_pos: Point::new(f64::from(screen.x), f64::from(screen.y)),
                target,
            },
        );
        cx.notify();
    }

    /// Place a new shape at a world point triggered from the empty-canvas context menu.
    fn place_shape_from_context_menu(
        &mut self,
        kind: StepKind,
        world_pt: Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots
            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
        self.quick_kind = kind;
        let flow = self.flow().clone();
        let layout = layout_flow(&flow);
        let Some(target) = hit_drop_target(&flow, &layout, world_pt) else {
            self.set_status(
                "Right-click inside a swimlane to add a shape there.",
                false,
                cx,
            );
            return;
        };
        let (next, added) = match target {
            GridDropTarget::Cell(slot) => {
                if step_at_slot(&flow, &slot).is_some() {
                    place_step_in_new_column(&flow, kind, &slot.lane, slot.track, slot.col)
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
            && self.history.push(next)
        {
            self.selected_lane = None;
            self.selection = HashSet::from([new_id.clone()]);
            self.reconcile_after_flow_change(Some(window), cx);
            self.sync_inspector_inputs(window, cx);
            self.begin_inline_edit(&new_id, window, cx);
        }
    }

    /// Render the floating canvas context menu overlay when open.
    pub(super) fn render_context_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ContextMenuState::Open { screen_pos, target } =
            self.slots.get(&CONTEXT_MENU_SLOT).cloned()?
        else {
            return None;
        };

        let max_x = (f32::from(self.canvas_bounds.origin.x + self.canvas_bounds.size.width)
            - MENU_WIDTH
            - 12.0)
            .max(12.0);
        let max_y = (f32::from(self.canvas_bounds.origin.y + self.canvas_bounds.size.height)
            - 260.0)
            .max(52.0);
        let menu_x = (screen_pos.x as f32).clamp(12.0, max_x);
        let menu_y = (screen_pos.y as f32).clamp(48.0, max_y);

        let mut panel = v_flex()
            .id("canvas-context-menu")
            .absolute()
            .left(px(menu_x))
            .top(px(menu_y))
            .w(px(MENU_WIDTH))
            .p(px(SPACE_1))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(RADIUS_MD))
            .shadow(shadow_popover())
            .gap(px(SPACE_0_5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            });

        match target {
            ContextMenuTarget::Step(step_id) => {
                let current_kind = self
                    .flow()
                    .steps
                    .iter()
                    .find(|s| s.id == step_id)
                    .map(|s| s.kind);
                let id_edit = step_id.clone();
                let id_del = step_id.clone();
                panel = panel
                    .child(ctx_item(
                        "ctx-step-edit",
                        "Edit Text",
                        Some("F2"),
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.begin_inline_edit(&id_edit, window, cx);
                        }),
                    ))
                    .child(ctx_item(
                        "ctx-step-connect",
                        "Connect to Shape",
                        Some("Ctrl+3"),
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.action_start_connect(&StartConnectMode, window, cx);
                        }),
                    ))
                    .child(ctx_divider())
                    .child(ctx_section_label("Change Shape"))
                    .children(StepKind::STENCIL.into_iter().map(|kind| {
                        let active = current_kind.is_some_and(|k| k.is_same_shape(kind));
                        let id_kind = step_id.clone();
                        ctx_kind_item(
                            format!("ctx-kind-{kind:?}"),
                            kind.label(),
                            active,
                            cx.listener(move |this, _, window, cx| {
                                this.slots
                                    .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                                this.apply_edit_and_sync(
                                    |flow| update_step_kind(flow, &id_kind, kind),
                                    window,
                                    cx,
                                );
                            }),
                        )
                    }))
                    .child(ctx_divider())
                    .child(ctx_item(
                        "ctx-step-copy",
                        "Copy",
                        Some("Ctrl+C"),
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.action_copy(&CopySelected, window, cx);
                        }),
                    ))
                    .child(ctx_item(
                        "ctx-step-dup",
                        "Duplicate",
                        Some("Ctrl+D"),
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.action_duplicate(&DuplicateSelected, window, cx);
                        }),
                    ))
                    .child(ctx_divider())
                    .child(ctx_item(
                        "ctx-step-delete",
                        "Delete",
                        Some("Del"),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            let ids = if this.selection.contains(&id_del) {
                                this.selection.clone()
                            } else {
                                HashSet::from([id_del.clone()])
                            };
                            this.selection.clear();
                            this.apply_edit_and_sync(|flow| remove_items(flow, &ids), window, cx);
                        }),
                    ));
            }
            ContextMenuTarget::Line(line_id) => {
                let line_opt = self.flow().lines.iter().find(|l| l.id == line_id);
                let has_override = line_opt.is_some_and(has_side_override);
                let has_via = line_opt.is_some_and(|l| !l.via.is_empty());
                let id_edit = line_id.clone();
                let id_reset_via = line_id.clone();
                let id_reset_sides = line_id.clone();
                let id_reset_all = line_id.clone();
                let id_del = line_id;
                panel = panel.child(ctx_item(
                    "ctx-line-edit",
                    "Edit Label",
                    Some("F2"),
                    false,
                    cx.listener(move |this, _, window, cx| {
                        this.slots
                            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                        this.begin_inline_line_edit(&id_edit, window, cx);
                    }),
                ));
                if has_via {
                    panel = panel.child(ctx_item(
                        "ctx-line-reset-via",
                        "Reset Routing",
                        None,
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.apply_edit_and_sync(
                                |flow| reset_line_via(flow, &id_reset_via),
                                window,
                                cx,
                            );
                        }),
                    ));
                }
                if has_override {
                    panel = panel.child(ctx_item(
                        "ctx-line-reset-sides",
                        "Reset Sides to Auto",
                        None,
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.apply_edit_and_sync(
                                |flow| reset_line_sides(flow, &id_reset_sides),
                                window,
                                cx,
                            );
                        }),
                    ));
                }
                if has_via && has_override {
                    panel = panel.child(ctx_item(
                        "ctx-line-reset-all",
                        "Reset Connector",
                        None,
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.apply_edit_and_sync(
                                |flow| reset_line_routing(flow, &id_reset_all),
                                window,
                                cx,
                            );
                        }),
                    ));
                }
                panel = panel.child(ctx_divider()).child(ctx_item(
                    "ctx-line-delete",
                    "Delete Connector",
                    Some("Del"),
                    true,
                    cx.listener(move |this, _, window, cx| {
                        this.slots
                            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                        let ids = HashSet::from([id_del.clone()]);
                        this.selection.clear();
                        this.apply_edit_and_sync(|flow| remove_items(flow, &ids), window, cx);
                    }),
                ));
            }
            ContextMenuTarget::Lane { lane_id, index } => {
                let can_delete = self.flow().lanes.len() > 1;
                let id_edit = lane_id.clone();
                let id_del = lane_id;
                panel = panel
                    .child(ctx_item(
                        "ctx-lane-edit",
                        "Edit Swimlane Name",
                        Some("F2"),
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.begin_inline_lane_edit(&id_edit, window, cx);
                        }),
                    ))
                    .child(ctx_divider())
                    .child(ctx_item(
                        "ctx-lane-above",
                        "Insert Swimlane Above",
                        None,
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            let (next, new_lane_id) =
                                insert_lane_at(this.flow(), index, "New Role");
                            if this.history.push(next) {
                                this.selection.clear();
                                this.selected_lane = Some(new_lane_id.clone());
                                this.reconcile_after_flow_change(Some(window), cx);
                                this.sync_inspector_inputs(window, cx);
                                this.begin_inline_lane_edit(&new_lane_id, window, cx);
                            }
                        }),
                    ))
                    .child(ctx_item(
                        "ctx-lane-below",
                        "Insert Swimlane Below",
                        None,
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            let (next, new_lane_id) =
                                insert_lane_at(this.flow(), index + 1, "New Role");
                            if this.history.push(next) {
                                this.selection.clear();
                                this.selected_lane = Some(new_lane_id.clone());
                                this.reconcile_after_flow_change(Some(window), cx);
                                this.sync_inspector_inputs(window, cx);
                                this.begin_inline_lane_edit(&new_lane_id, window, cx);
                            }
                        }),
                    ));
                if can_delete {
                    panel = panel.child(ctx_divider()).child(ctx_item(
                        "ctx-lane-delete",
                        "Delete Swimlane",
                        Some("Del"),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.selected_lane = None;
                            this.apply_edit_and_sync(|flow| remove_lane(flow, &id_del), window, cx);
                        }),
                    ));
                }
            }
            ContextMenuTarget::Logo => {
                let is_custom_or_hidden = self.flow().logo.is_some();
                let is_hidden = self.flow().logo == Some(FlowLogo::Hidden);
                panel = panel
                    .child(ctx_section_label("Flowchart Logo"))
                    .child(ctx_item(
                        "ctx-logo-replace",
                        "Replace Logo Image...",
                        None,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.action_replace_logo(cx);
                        }),
                    ));
                if is_custom_or_hidden {
                    panel = panel.child(ctx_item(
                        "ctx-logo-reset",
                        "Reset to Default Logo",
                        None,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.action_reset_logo(cx);
                        }),
                    ));
                }
                if !is_hidden {
                    panel = panel.child(ctx_divider()).child(ctx_item(
                        "ctx-logo-hide",
                        "Hide Logo",
                        None,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.action_hide_logo(cx);
                        }),
                    ));
                }
            }
            ContextMenuTarget::PageBreak { col } => {
                let col_display = usize::from(col) + 1;
                panel = panel
                    .child(ctx_section_label("Page Break"))
                    .child(ctx_item(
                        "ctx-pb-remove",
                        format!("Remove Page Break (Col {col_display})"),
                        None,
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.apply_edit_and_sync(
                                |flow| toggle_page_break(flow, col, DEFAULT_MAX_COLS_PER_PAGE),
                                window,
                                cx,
                            );
                            this.set_status(
                                format!("Removed page break before column {col_display}."),
                                false,
                                cx,
                            );
                        }),
                    ))
                    .child(ctx_divider())
                    .child(ctx_item(
                        "ctx-pb-reset",
                        "Reset to Automatic Breaks",
                        None,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.apply_edit_and_sync(reset_page_breaks, window, cx);
                            this.set_status("Reset page breaks to automatic.", false, cx);
                        }),
                    ));
            }
            ContextMenuTarget::Empty { world_pt } => {
                let layout = layout_flow(self.flow());
                let nearest_col = nearest_page_break_column(&layout, world_pt.x);
                let active_breaks = page_break_columns(self.flow(), DEFAULT_MAX_COLS_PER_PAGE);
                let has_custom_breaks = self.flow().page_breaks.is_some();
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
                if has_custom_breaks {
                    panel = panel.child(ctx_item(
                        "ctx-empty-reset-pb",
                        "Reset to Automatic Breaks",
                        None,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.apply_edit_and_sync(reset_page_breaks, window, cx);
                            this.set_status("Reset page breaks to automatic.", false, cx);
                        }),
                    ));
                }
                if nearest_col.is_some() || has_custom_breaks {
                    panel = panel.child(ctx_divider());
                }
                if self.has_clipboard() {
                    panel = panel.child(ctx_item(
                        "ctx-empty-paste",
                        "Paste",
                        Some("Ctrl+V"),
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.action_paste(&PasteClipboard, window, cx);
                        }),
                    ));
                }
                panel = panel.child(ctx_item(
                    "ctx-empty-fit",
                    "Fit to Window",
                    Some("Ctrl+0"),
                    false,
                    cx.listener(|this, _, window, cx| {
                        this.slots
                            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                        this.action_zoom_fit(&ZoomFit, window, cx);
                    }),
                ));
            }
        }

        Some(
            div()
                .id("canvas-context-menu-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.slots
                            .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                        this.open_context_menu(event.position, window, cx);
                    }),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}

fn ctx_divider() -> impl IntoElement {
    div()
        .w_full()
        .h(px(1.0))
        .my(px(SPACE_1))
        .bg(rgb(BORDER_SUBTLE))
}

fn ctx_section_label(label: &'static str) -> impl IntoElement {
    div()
        .px(px(SPACE_2))
        .py(px(SPACE_0_5))
        .text_size(px(TYPE_LABEL.size))
        .line_height(px(TYPE_LABEL.line_height))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(MUTED_FOREGROUND))
        .child(label)
}

fn ctx_item(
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

fn ctx_kind_item(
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
