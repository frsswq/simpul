//! Canvas right-click context menus for shapes, connectors, swimlane headers, logo, sheet tabs,
//! and empty canvas.

mod extra;

use std::collections::HashSet;

use flow_core::{
    Point, StepKind, expand_step_row_span, frame_of, has_side_override, insert_lane_at,
    ordered_flow_rows, remove_items, remove_lane, reset_line_routing, reset_line_sides,
    reset_line_via, set_document, set_line_label_offset, set_step_row_span, update_step_kind,
};
use rune::{El, PointerEvent, PointerPress, Tx, col, el};

use self::extra::{ctx_divider, ctx_item, ctx_kind_item, ctx_section_label};
use super::FlowchartEditor;
use super::pointer::CanvasHit;
use super::state::{
    CONTEXT_MENU_SLOT, ContextMenuState, ContextMenuTarget, ContextMenuVertical, HeaderSelection,
    PageViewMode, ToolbarMenu, compute_context_menu_placement,
};
use crate::theme::{BORDER, CARD, RADIUS_MD, SPACE_0_5, SPACE_1, rgb, shadow_popover};

const MENU_WIDTH: f32 = 224.0;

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
    /// Open the compact Logo menu anchored cleanly under the top-left header logo box.
    pub(super) fn open_logo_menu(&mut self) {
        if self.is_command_palette_open() {
            self.close_command_palette();
        }
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);

        let frame = frame_of(self.flow());
        let local = self
            .camera
            .world_to_local(Point::new(frame.logo.x, frame.logo.bottom() + 4.0));
        let screen_pos = Point::new(
            f64::from(self.canvas_rect[0]) + local.x,
            f64::from(self.canvas_rect[1]) + local.y,
        );
        self.slots.insert(
            &CONTEXT_MENU_SLOT,
            ContextMenuState::Open {
                screen_pos,
                target: ContextMenuTarget::Logo,
            },
        );
    }

    /// Open a context menu anchored above a right-clicked bottom Visio sheet tab.
    pub(super) fn open_sheet_tab_context_menu(&mut self, index: usize, at: PointerPress) {
        if self.is_command_palette_open() {
            self.close_command_palette();
        }
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        self.slots.insert(
            &CONTEXT_MENU_SLOT,
            ContextMenuState::Open {
                screen_pos: Point::new(f64::from(at.x), f64::from(at.y)),
                target: ContextMenuTarget::SheetTab { index },
            },
        );
    }

    /// Open the floating canvas context menu on right-click (`on_secondary_press_local`).
    pub(super) fn open_canvas_context_menu(&mut self, ev: PointerEvent, tx: &mut Tx) {
        tx.blur();
        if self.is_command_palette_open() {
            self.close_command_palette();
        }
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        if self.mode.is_editing() {
            let value = self.inline_editor.text.clone();
            self.commit_inline_edit(Some(value), Some(tx));
        }

        if self.page_view_mode() != PageViewMode::All {
            self.set_page_view_mode(PageViewMode::All);
            self.set_status(
                "Switched to All Pages view for editing. Right-click again to open menu.",
                false,
            );
            return;
        }

        let local = Point::new(f64::from(ev.x), f64::from(ev.y));
        let world_pt = self.camera.local_to_world(local);
        let screen_pos = Point::new(f64::from(ev.window_x), f64::from(ev.window_y));
        let target = match self.hit_canvas(local) {
            CanvasHit::Step(step_id) => {
                if !self.selection.contains(&step_id) {
                    self.selected_lane = None;
                    self.update_chrome(super::state::ChromeState::clear_aux_selections);
                    self.selection = HashSet::from([step_id.clone()]);
                    self.sync_inspector_inputs();
                }
                ContextMenuTarget::Step(step_id)
            }
            CanvasHit::StepDocument(step_id) => {
                self.selection.clear();
                self.selected_lane = None;
                self.update_chrome(|c| {
                    c.selected_header = None;
                    c.selected_document = Some(step_id.clone());
                });
                self.sync_inspector_inputs();
                ContextMenuTarget::StepDocument(step_id)
            }
            CanvasHit::Line(line_id) | CanvasHit::LineLabel(line_id) => {
                self.selected_lane = None;
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.selection = HashSet::from([line_id.clone()]);
                self.sync_inspector_inputs();
                ContextMenuTarget::Line(line_id)
            }
            CanvasHit::LaneHeader { lane_id, index } => {
                self.selection.clear();
                self.update_chrome(super::state::ChromeState::clear_aux_selections);
                self.selected_lane = Some(lane_id.clone());
                self.sync_inspector_inputs();
                ContextMenuTarget::Lane { lane_id, index }
            }
            CanvasHit::HeaderLogo => {
                if self.flow().logo.is_some() {
                    ContextMenuTarget::Logo
                } else {
                    self.action_replace_logo(tx);
                    return;
                }
            }
            CanvasHit::HeaderTitle => {
                self.selection.clear();
                self.selected_lane = None;
                self.update_chrome(|c| {
                    c.selected_document = None;
                    c.selected_header = Some(HeaderSelection::Title);
                });
                self.sync_inspector_inputs();
                ContextMenuTarget::Header(HeaderSelection::Title)
            }
            CanvasHit::HeaderCode => {
                self.selection.clear();
                self.selected_lane = None;
                self.update_chrome(|c| {
                    c.selected_document = None;
                    c.selected_header = Some(HeaderSelection::Code);
                });
                self.sync_inspector_inputs();
                ContextMenuTarget::Header(HeaderSelection::Code)
            }
            CanvasHit::PageBreak(col) => ContextMenuTarget::PageBreak { col },
            _ => ContextMenuTarget::Empty { world_pt },
        };

        self.slots.insert(
            &CONTEXT_MENU_SLOT,
            ContextMenuState::Open { screen_pos, target },
        );
    }

    pub(super) fn render_context_menu(&self) -> Option<El> {
        let (screen_pos, target) = match self.slots.get(&CONTEXT_MENU_SLOT) {
            Some(ContextMenuState::Open { screen_pos, target }) => (*screen_pos, target.clone()),
            _ => return None,
        };
        let items = match target {
            ContextMenuTarget::Step(ref step_id) => self.build_step_menu_items(step_id),
            ContextMenuTarget::StepDocument(ref step_id) => self.build_document_menu_items(step_id),
            ContextMenuTarget::Line(ref line_id) => self.build_line_menu_items(line_id),
            ContextMenuTarget::Lane { ref lane_id, index } => {
                self.build_lane_menu_items(lane_id, index)
            }
            ContextMenuTarget::Logo => self.build_logo_menu_items(),
            ContextMenuTarget::Header(hdr) => self.build_header_menu_items(hdr),
            ContextMenuTarget::PageBreak { col } => self.build_page_break_menu_items(col),
            ContextMenuTarget::SheetTab { index } => self.build_sheet_tab_menu_items(index),
            ContextMenuTarget::Empty { world_pt } => self.build_empty_menu_items(world_pt),
        };
        if items.is_empty() {
            return None;
        }
        let est_h = (items.len() as f32 * 28.0 + 16.0).min(420.0);
        let placement = compute_context_menu_placement(
            screen_pos.x as f32,
            screen_pos.y as f32,
            self.window_size.0,
            self.window_size.1,
            MENU_WIDTH,
            est_h,
            matches!(target, ContextMenuTarget::SheetTab { .. }),
        );
        let top_y = match placement.vertical {
            ContextMenuVertical::Top(y) => y,
            ContextMenuVertical::Bottom(bottom_margin) => {
                (self.window_size.1 - bottom_margin - est_h).max(8.0)
            }
        };

        let mut menu = col()
            .key("context-menu-card")
            .absolute(placement.left, top_y)
            .w(MENU_WIDTH)
            .padding(SPACE_1)
            .gap(SPACE_0_5)
            .radius(RADIUS_MD)
            .fill(rgb(CARD))
            .border(1.0, rgb(BORDER))
            .box_shadow(shadow_popover());
        for item in items {
            menu = menu.child(item);
        }

        Some(
            el().key("context-menu-backdrop")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .hit()
                .on_background_press(|s: &mut FlowchartEditor| {
                    s.slots.update(&CONTEXT_MENU_SLOT, ContextMenuState::close);
                })
                .child(menu),
        )
    }

    fn build_step_menu_items(&self, step_id: &str) -> Vec<El> {
        let Some(step) = self.flow().steps.iter().find(|s| s.id == step_id) else {
            return Vec::new();
        };
        let sid_edit = step_id.to_owned();
        let sid_doc = step_id.to_owned();
        let sid_del = step_id.to_owned();
        let mut items = vec![
            ctx_item(
                "ctx-step-edit".to_owned(),
                "Edit Text",
                Some("F2"),
                false,
                move |s, tx| {
                    s.begin_inline_edit(&sid_edit, tx);
                },
            ),
            ctx_item(
                "ctx-step-connect".to_owned(),
                "Connect to Shape...",
                Some("C"),
                false,
                Self::action_start_connect_mode,
            ),
        ];
        if step.kind.allows_document() {
            let doc_lbl = if step.document.is_some() {
                "Edit Document Callout"
            } else {
                "Attach Document Callout"
            };
            items.push(ctx_item(
                "ctx-step-doc".to_owned(),
                doc_lbl,
                None,
                false,
                move |s, tx| {
                    let needs_default = s
                        .flow()
                        .steps
                        .iter()
                        .find(|st| st.id == sid_doc)
                        .is_some_and(|st| st.document.is_none());
                    if needs_default {
                        let id = sid_doc.clone();
                        s.apply_edit_and_sync(
                            |f| set_document(f, &id, Some("Document".to_owned())),
                            Some(tx),
                        );
                    }
                    s.begin_inline_document_edit(&sid_doc, tx);
                },
            ));
        }
        items.push(ctx_divider());
        items.push(ctx_section_label("Change Shape"));
        for kind in StepKind::STENCIL {
            let sid = step_id.to_owned();
            let active = step.kind.is_same_shape(kind);
            items.push(ctx_kind_item(
                format!("ctx-kind-{kind:?}"),
                kind,
                active,
                move |s, tx| {
                    if !active {
                        s.apply_edit_and_sync(|f| update_step_kind(f, &sid, kind), Some(tx));
                    }
                },
            ));
        }

        if step.kind.allows_span() && ordered_flow_rows(self.flow()).len() >= 2 {
            items.push(ctx_divider());
            let sid_exp = step_id.to_owned();
            items.push(ctx_item(
                "ctx-span-expand".to_owned(),
                "Span Next Row",
                None,
                false,
                move |s, tx| {
                    s.apply_edit_and_sync(|f| expand_step_row_span(f, &sid_exp, 1), Some(tx));
                },
            ));
            if step.is_multi_row() {
                let sid_shr = step_id.to_owned();
                let orig_lane = step.lane.clone();
                let orig_track = step.track;
                items.push(ctx_item(
                    "ctx-span-reset".to_owned(),
                    "Reset to Single Row",
                    None,
                    false,
                    move |s, tx| {
                        s.apply_edit_and_sync(
                            |f| {
                                set_step_row_span(
                                    f, &sid_shr, &orig_lane, orig_track, &orig_lane, orig_track,
                                )
                            },
                            Some(tx),
                        );
                    },
                ));
            }
        }

        items.push(ctx_divider());
        items.push(ctx_item(
            "ctx-copy".to_owned(),
            "Copy",
            Some(mod_key!("C")),
            false,
            |s, tx| {
                s.action_copy(tx);
            },
        ));
        items.push(ctx_item(
            "ctx-cut".to_owned(),
            "Cut",
            Some(mod_key!("X")),
            false,
            |s, tx| {
                s.action_cut(tx);
            },
        ));
        items.push(ctx_item(
            "ctx-dup".to_owned(),
            "Duplicate",
            Some(mod_key!("D")),
            false,
            Self::action_duplicate,
        ));
        items.push(ctx_divider());
        items.push(ctx_item(
            "ctx-del".to_owned(),
            "Delete",
            Some("Del"),
            true,
            move |s, tx| {
                let mut ids = s.selection.clone();
                if ids.is_empty() {
                    ids.insert(sid_del.clone());
                }
                s.selection.clear();
                s.apply_edit_and_sync(|f| remove_items(f, &ids), Some(tx));
            },
        ));
        items
    }

    fn build_line_menu_items(&self, line_id: &str) -> Vec<El> {
        let Some(line) = self.flow().lines.iter().find(|l| l.id == line_id) else {
            return Vec::new();
        };
        let lid_edit = line_id.to_owned();
        let lid_del = line_id.to_owned();
        let mut items = vec![ctx_item(
            "ctx-line-edit".to_owned(),
            "Edit Connector Label",
            Some("F2"),
            false,
            move |s, tx| s.begin_inline_line_edit(&lid_edit, tx),
        )];
        if line.label_offset.is_some() {
            let lid_lbl = line_id.to_owned();
            items.push(ctx_item(
                "ctx-line-reset-lbl".to_owned(),
                "Reset Label Position",
                None,
                false,
                move |s, tx| {
                    s.apply_edit_and_sync(|f| set_line_label_offset(f, &lid_lbl, None), Some(tx));
                },
            ));
        }
        if !line.via.is_empty() {
            let lid_via = line_id.to_owned();
            items.push(ctx_item(
                "ctx-line-reset-via".to_owned(),
                "Reset Bends",
                None,
                false,
                move |s, tx| s.apply_edit_and_sync(|f| reset_line_via(f, &lid_via), Some(tx)),
            ));
        }
        if has_side_override(line) {
            let lid_sides = line_id.to_owned();
            items.push(ctx_item(
                "ctx-line-reset-sides".to_owned(),
                "Reset Port Sides",
                None,
                false,
                move |s, tx| s.apply_edit_and_sync(|f| reset_line_sides(f, &lid_sides), Some(tx)),
            ));
        }
        if !line.via.is_empty() || has_side_override(line) {
            let lid_all = line_id.to_owned();
            items.push(ctx_item(
                "ctx-line-reset-all".to_owned(),
                "Reset All Routing",
                None,
                false,
                move |s, tx| s.apply_edit_and_sync(|f| reset_line_routing(f, &lid_all), Some(tx)),
            ));
        }
        items.push(ctx_divider());
        items.push(ctx_item(
            "ctx-line-del".to_owned(),
            "Delete Connector",
            Some("Del"),
            true,
            move |s, tx| {
                let ids = HashSet::from([lid_del.clone()]);
                s.selection.clear();
                s.apply_edit_and_sync(|f| remove_items(f, &ids), Some(tx));
            },
        ));
        items
    }

    fn build_lane_menu_items(&self, lane_id: &str, index: usize) -> Vec<El> {
        let lid_ren = lane_id.to_owned();
        let lid_del = lane_id.to_owned();
        let mut items = vec![
            ctx_item(
                "ctx-lane-rename".to_owned(),
                "Rename Swimlane",
                Some("F2"),
                false,
                move |s, tx| {
                    s.begin_inline_lane_edit(&lid_ren, tx);
                },
            ),
            ctx_item(
                "ctx-lane-above".to_owned(),
                "Insert Swimlane Above",
                None,
                false,
                move |s, tx| {
                    let name = format!("Role {}", s.flow().lanes.len() + 1);
                    s.apply_edit_and_sync(|f| insert_lane_at(f, index, &name).0, Some(tx));
                },
            ),
            ctx_item(
                "ctx-lane-below".to_owned(),
                "Insert Swimlane Below",
                None,
                false,
                move |s, tx| {
                    let name = format!("Role {}", s.flow().lanes.len() + 1);
                    s.apply_edit_and_sync(|f| insert_lane_at(f, index + 1, &name).0, Some(tx));
                },
            ),
        ];
        if self.flow().lanes.len() > 1 {
            items.push(ctx_divider());
            items.push(ctx_item(
                "ctx-lane-del".to_owned(),
                "Delete Swimlane",
                Some("Del"),
                true,
                move |s, tx| {
                    s.selected_lane = None;
                    s.apply_edit_and_sync(|f| remove_lane(f, &lid_del), Some(tx));
                },
            ));
        }
        items
    }
}
