//! Canvas right-click context menus for shapes, connectors, swimlane headers, logo, sheet tabs,
//! and empty canvas.

mod extra;

use std::collections::HashSet;

use flow_core::{
    DEFAULT_MAX_COLS_PER_PAGE, Point, StepKind, expand_step_lane_span, frame_of, has_side_override,
    insert_lane_at, page_break_columns, place_step, place_step_in_new_column,
    place_step_in_new_track, remove_items, remove_lane, reset_line_routing, reset_line_sides,
    reset_line_via, reset_page_breaks, set_step_end_lane, step_at_slot, toggle_page_break,
    update_step_kind,
};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Pixels, Point as GpuiPoint, Styled as _, Window, div, px, rgb,
};
use gpui_component::v_flex;

use self::extra::{ctx_divider, ctx_item, ctx_kind_item, ctx_section_label};
use super::FlowchartEditor;
use super::actions::{CopySelected, DuplicateSelected, PasteClipboard, StartConnectMode, ZoomFit};
use super::pointer::{CanvasHit, nearest_page_break_column};
use super::state::{
    CONTEXT_MENU_SLOT, ContextMenuState, ContextMenuTarget, HeaderSelection, PageViewMode,
    ToolbarMenu,
};
use crate::canvas_geom::{GridDropTarget, hit_drop_target};
use crate::theme::{BORDER, CARD, RADIUS_MD, SPACE_0_5, SPACE_1, shadow_popover};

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

    /// Open a context menu anchored above a right-clicked bottom Visio sheet tab.
    pub(super) fn open_sheet_tab_context_menu(
        &mut self,
        index: usize,
        screen: GpuiPoint<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        if self.is_command_palette_open() {
            self.close_command_palette(window, cx);
        }
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        self.slots.insert(
            &CONTEXT_MENU_SLOT,
            ContextMenuState::Open {
                screen_pos: Point::new(f64::from(screen.x), f64::from(screen.y) - 150.0),
                target: ContextMenuTarget::SheetTab { index },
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
            CanvasHit::StepDocument(id) => {
                self.selected_lane = None;
                self.update_chrome(|chrome| chrome.selected_header = None);
                self.selection = HashSet::from([id.clone()]);
                self.sync_inspector_inputs(window, cx);
                ContextMenuTarget::StepDocument(id)
            }
            CanvasHit::Step(id) => {
                self.selected_lane = None;
                self.update_chrome(|chrome| chrome.selected_header = None);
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
                self.update_chrome(|chrome| chrome.selected_header = None);
                if !self.selection.contains(&id) {
                    self.selection = HashSet::from([id.clone()]);
                    self.sync_inspector_inputs(window, cx);
                }
                ContextMenuTarget::Line(id)
            }
            CanvasHit::LaneHeader { lane_id, index } => {
                self.selection.clear();
                self.update_chrome(|chrome| chrome.selected_header = None);
                self.selected_lane = Some(lane_id.clone());
                self.sync_inspector_inputs(window, cx);
                ContextMenuTarget::Lane { lane_id, index }
            }
            CanvasHit::HeaderLogo => ContextMenuTarget::Logo,
            CanvasHit::HeaderTitle => {
                self.selection.clear();
                self.selected_lane = None;
                self.update_chrome(|chrome| chrome.selected_header = Some(HeaderSelection::Title));
                self.sync_inspector_inputs(window, cx);
                self.begin_inline_header_edit("title", window, cx);
                return;
            }
            CanvasHit::HeaderCode => {
                self.selection.clear();
                self.selected_lane = None;
                self.update_chrome(|chrome| chrome.selected_header = Some(HeaderSelection::Code));
                self.sync_inspector_inputs(window, cx);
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
        let cached = self.cached_full_layout();
        let Some(target) = hit_drop_target(&flow, &cached.layout, world_pt) else {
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
            && self.history_mut().push(next)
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
                let flow = self.flow();
                let step_ref = flow.steps.iter().find(|s| s.id == step_id);
                let current_kind = step_ref.map(|s| s.kind);
                let can_expand_span = step_ref.is_some_and(|s| {
                    s.kind.allows_document()
                        && s.spanned_lane_range(&flow.lanes)
                            .is_some_and(|(_, e)| e + 1 < flow.lanes.len())
                });
                let is_multi_lane = step_ref.is_some_and(flow_core::Step::is_multi_lane);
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
                    .child(ctx_divider());
                if can_expand_span || is_multi_lane {
                    panel = panel.child(ctx_section_label("Swimlane Span"));
                    if can_expand_span {
                        let id_exp = step_id.clone();
                        panel = panel.child(ctx_item(
                            "ctx-step-span-expand",
                            "Extend to Next Lane",
                            None,
                            false,
                            cx.listener(move |this, _, window, cx| {
                                this.slots
                                    .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                                let before = this.flow().clone();
                                this.apply_edit_and_sync(
                                    |flow| expand_step_lane_span(flow, &id_exp, 1),
                                    window,
                                    cx,
                                );
                                if this.flow() == &before {
                                    this.set_status(
                                        "Cannot extend span: another shape occupies the next lane in this column.",
                                        false,
                                        cx,
                                    );
                                }
                            }),
                        ));
                    }
                    if is_multi_lane {
                        let id_shk = step_id.clone();
                        let id_rst = step_id.clone();
                        panel = panel
                            .child(ctx_item(
                                "ctx-step-span-shrink",
                                "Shrink Lane Span",
                                None,
                                false,
                                cx.listener(move |this, _, window, cx| {
                                    this.slots
                                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                                    this.apply_edit_and_sync(
                                        |flow| expand_step_lane_span(flow, &id_shk, -1),
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(ctx_item(
                                "ctx-step-span-reset",
                                "Reset to Single Lane",
                                None,
                                false,
                                cx.listener(move |this, _, window, cx| {
                                    this.slots
                                        .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                                    this.apply_edit_and_sync(
                                        |flow| set_step_end_lane(flow, &id_rst, None),
                                        window,
                                        cx,
                                    );
                                }),
                            ));
                    }
                    panel = panel.child(ctx_divider());
                }
                panel = panel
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
                            if this.history_mut().push(next) {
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
                            if this.history_mut().push(next) {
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
            ContextMenuTarget::StepDocument(step_id) => {
                panel = self.populate_document_menu(panel, step_id, cx);
            }
            ContextMenuTarget::Logo => {
                panel = self.populate_logo_menu(panel, cx);
            }
            ContextMenuTarget::SheetTab { index } => {
                panel = self.populate_sheet_tab_menu(panel, index, cx);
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
                        "Disable Page Splitting",
                        None,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.apply_edit_and_sync(reset_page_breaks, window, cx);
                            this.set_status("Page splitting disabled.", false, cx);
                        }),
                    ));
            }
            ContextMenuTarget::Empty { world_pt } => {
                let cached = self.cached_full_layout();
                let nearest_col = nearest_page_break_column(&cached.layout, world_pt.x);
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
                        "Disable Page Splitting",
                        None,
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.slots
                                .update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                            this.apply_edit_and_sync(reset_page_breaks, window, cx);
                            this.set_status("Page splitting disabled.", false, cx);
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
