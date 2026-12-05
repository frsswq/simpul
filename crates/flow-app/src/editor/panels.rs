//! Toolbar, stencil palette, canvas viewport, inspector panel, and status bar rendering.

use std::collections::HashSet;

use flow_core::{
    Point, Rect, StepKind, add_lane, move_lane, remove_items, remove_lane, step_toward, unpin,
    update_step_kind,
};
use gpui::{
    Context, ElementId, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, canvas, div,
    px, rgb, rgba, svg,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, Textarea};
use gpui_component::{Disableable as _, Sizable as _, h_flex, v_flex};

use super::state::EditorMode;
use super::{
    DeleteSelected, ExportDrawio, ExportVsdx, FlowchartEditor, NewFlow, OpenFlow, Redo,
    RenumberSteps, SaveFlow, ToggleMinimap, Undo, ZoomFit, ZoomIn, ZoomOut,
};
use crate::paint::{CanvasPaintState, paint_canvas};

impl FlowchartEditor {
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let can_undo = self.history.can_undo();
        let can_redo = self.history.can_redo();
        let zoom_pct = format!("{}%", (self.camera.zoom * 100.0).round() as i32);

        h_flex()
            .w_full()
            .h(px(44.0))
            .px(px(12.0))
            .gap(px(6.0))
            .items_center()
            .bg(rgb(0xFFFFFF))
            .border_b_1()
            .border_color(rgb(0xE2E8F0))
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(0x0F172A))
                    .pr(px(8.0))
                    .child("Flowchart Editor"),
            )
            .child(toolbar_divider())
            .child(
                Button::new("btn-new")
                    .ghost()
                    .small()
                    .label("New")
                    .tooltip("New SOP flowchart (Ctrl+N)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_new(&NewFlow, window, cx);
                    })),
            )
            .child(
                Button::new("btn-open")
                    .ghost()
                    .small()
                    .label("Open .json")
                    .tooltip("Open flowchart JSON (Ctrl+O)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_open(&OpenFlow, window, cx);
                    })),
            )
            .child(
                Button::new("btn-save")
                    .ghost()
                    .small()
                    .label("Save .json")
                    .tooltip("Save flowchart JSON (Ctrl+S)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_save_json(&SaveFlow, window, cx);
                    })),
            )
            .child(
                Button::new("btn-drawio")
                    .outline()
                    .small()
                    .label("Export .drawio")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_export_drawio(&ExportDrawio, window, cx);
                    })),
            )
            .child(
                Button::new("btn-vsdx")
                    .primary()
                    .small()
                    .label("Export .vsdx")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_export_vsdx(&ExportVsdx, window, cx);
                    })),
            )
            .child(toolbar_divider())
            .child(
                Button::new("btn-undo")
                    .ghost()
                    .small()
                    .label("Undo")
                    .tooltip("Undo (Ctrl+Z)")
                    .disabled(!can_undo)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_undo(&Undo, window, cx);
                    })),
            )
            .child(
                Button::new("btn-redo")
                    .ghost()
                    .small()
                    .label("Redo")
                    .tooltip("Redo (Ctrl+Y)")
                    .disabled(!can_redo)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_redo(&Redo, window, cx);
                    })),
            )
            .child(toolbar_divider())
            .child(
                Button::new("btn-zoom-out")
                    .ghost()
                    .small()
                    .label("-")
                    .tooltip("Zoom out (Ctrl+-)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_zoom_out(&ZoomOut, window, cx);
                    })),
            )
            .child(
                div()
                    .w(px(46.0))
                    .text_center()
                    .text_xs()
                    .text_color(rgb(0x475569))
                    .child(zoom_pct),
            )
            .child(
                Button::new("btn-zoom-in")
                    .ghost()
                    .small()
                    .label("+")
                    .tooltip("Zoom in (Ctrl+=)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_zoom_in(&ZoomIn, window, cx);
                    })),
            )
            .child(
                Button::new("btn-fit")
                    .ghost()
                    .small()
                    .label("Fit")
                    .tooltip("Fit flowchart in view (Ctrl+0)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_zoom_fit(&ZoomFit, window, cx);
                    })),
            )
            .child(
                Button::new("btn-minimap")
                    .outline()
                    .small()
                    .label(if self.show_minimap {
                        "Map: On"
                    } else {
                        "Map: Off"
                    })
                    .tooltip("Toggle overview map (Rule F5)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_toggle_minimap(&ToggleMinimap, window, cx);
                    })),
            )
            .child(toolbar_divider())
            .child(
                Button::new("btn-renumber")
                    .outline()
                    .small()
                    .label("Number steps in flow order")
                    .tooltip("Number process steps 1, 2, 3 along flow lines (Rule B4)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_renumber(&RenumberSteps, window, cx);
                    })),
            )
    }

    pub(super) fn render_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w(px(164.0))
            .h_full()
            .p(px(12.0))
            .gap(px(8.0))
            .bg(rgb(0xFFFFFF))
            .border_r_1()
            .border_color(rgb(0xE2E8F0))
            .child(section_heading("STENCIL"))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(0x64748B))
                    .child("Click to pick Quick Shape, or drag onto canvas / arrow."),
            )
            .children(StepKind::ALL.into_iter().map(|kind| {
                let is_active = self.quick_kind == kind;
                let border = if is_active {
                    rgb(0x2563EB)
                } else {
                    rgb(0xE2E8F0)
                };
                let bg = if is_active {
                    rgb(0xEFF6FF)
                } else {
                    rgb(0xFFFFFF)
                };
                let icon_svg = shape_icon_svg(kind);
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "palette-{kind:?}"
                    ))))
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .cursor_grab()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if this.mode.is_editing() {
                                let value = this.inline_editor.read(cx).value().to_string();
                                this.commit_inline_edit(Some(value), window, cx);
                            }
                            this.quick_kind = kind;
                            this.mode = EditorMode::DraggingPaletteShape {
                                kind,
                                start_screen: Point::new(
                                    f64::from(event.position.x),
                                    f64::from(event.position.y),
                                ),
                                cursor_world: None,
                                dragged: false,
                            };
                            cx.notify();
                        }),
                    )
                    .child(
                        svg()
                            .data(icon_svg.as_bytes())
                            .size(px(22.0))
                            .text_color(rgb(0x0F172A)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if is_active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .text_color(rgb(0x0F172A))
                            .child(kind.label()),
                    )
            }))
    }

    pub(super) fn render_canvas_viewport(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let live = self.live_flow();
        let camera = self.camera;
        let selection = self.selection.clone();
        let editing_step = self.mode.editing_step_id().map(str::to_owned);
        let hovered_step = self.hover.step_id().map(str::to_owned);
        let hovered_arrow = self.hover.arrow().map(|(id, side)| (id.to_owned(), side));
        let autoconnect_target = hovered_arrow
            .as_ref()
            .and_then(|(step_id, side)| step_toward(&live, step_id, *side).map(|s| s.id.clone()));
        let connection_preview = self.build_connection_preview(&live);
        let marquee_world = match &self.mode {
            EditorMode::MarqueeSelect {
                start_world,
                current_world,
                ..
            } => Some(Rect::new(
                start_world.x.min(current_world.x),
                start_world.y.min(current_world.y),
                (start_world.x - current_world.x).abs(),
                (start_world.y - current_world.y).abs(),
            )),
            _ => None,
        };
        let palette_ghost = match &self.mode {
            EditorMode::DraggingPaletteShape {
                kind,
                cursor_world: Some(pt),
                dragged: true,
                ..
            } => Some((*kind, *pt)),
            _ => None,
        };
        let live_bend_drag = match &self.mode {
            EditorMode::DraggingBend {
                line_id, live_path, ..
            } => Some((line_id.clone(), live_path.clone())),
            _ => None,
        };
        let show_minimap = self.show_minimap;
        let view_entity = cx.entity().downgrade();

        let inline_overlay = editing_step.as_deref().and_then(|step_id| {
            let step = live.steps.iter().find(|s| s.id == step_id)?;
            Some(camera.world_rect_to_local(step.rect()))
        });

        div()
            .id("flowchart-canvas-viewport")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_canvas_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_canvas_mouse_down))
            .on_scroll(cx.listener(Self::on_canvas_scroll_wheel))
            .child(
                canvas(
                    move |bounds, _window, cx| {
                        let _ = view_entity.update(cx, |this, _cx| {
                            this.canvas_bounds = bounds;
                            if this.needs_initial_fit
                                && f64::from(bounds.size.width) > 40.0
                                && f64::from(bounds.size.height) > 40.0
                            {
                                this.needs_initial_fit = false;
                                this.fit_view();
                            }
                        });
                        bounds
                    },
                    move |bounds, _, window, cx| {
                        let paint_state = CanvasPaintState {
                            flow: &live,
                            camera,
                            selection: &selection,
                            editing_step: editing_step.as_deref(),
                            hovered_step: hovered_step.as_deref(),
                            hovered_arrow: hovered_arrow
                                .as_ref()
                                .map(|(id, side)| (id.as_str(), *side)),
                            autoconnect_target: autoconnect_target.as_deref(),
                            connection_preview: connection_preview.clone(),
                            marquee_world,
                            palette_ghost,
                            live_bend_drag: live_bend_drag
                                .as_ref()
                                .map(|(id, path)| (id.as_str(), path.clone())),
                            show_minimap,
                        };
                        paint_canvas(bounds, &paint_state, window, cx);
                    },
                )
                .size_full(),
            )
            .children(inline_overlay.map(|rect| {
                let pad = 4.0;
                div()
                    .absolute()
                    .left(px((rect.x + pad) as f32))
                    .top(px((rect.y + pad) as f32))
                    .w(px((rect.width - pad * 2.0).max(80.0) as f32))
                    .h(px((rect.height - pad * 2.0).max(36.0) as f32))
                    .bg(rgb(0xFFFFFF))
                    .rounded(px(4.0))
                    .border_2()
                    .border_color(rgb(0x2563EB))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        Textarea::new(&self.inline_editor)
                            .appearance(false)
                            .h_full(),
                    )
            }))
    }

    pub(super) fn render_inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let flow = self.flow();
        let selected_step = self
            .single_selected_step_id()
            .and_then(|id| flow.steps.iter().find(|s| s.id == id).cloned());
        let selected_line = self
            .single_selected_line_id()
            .and_then(|id| flow.lines.iter().find(|l| l.id == id).cloned());
        let multi_count = self.selection.len();
        let lane_count = flow.lanes.len();

        let mut panel = v_flex()
            .id("inspector-panel")
            .w(px(276.0))
            .h_full()
            .p(px(12.0))
            .gap(px(14.0))
            .bg(rgb(0xFFFFFF))
            .border_l_1()
            .border_color(rgb(0xE2E8F0))
            .overflow_y_scroll();

        // Selected Step Section
        if let Some(step) = selected_step {
            let step_id = step.id.clone();
            let current_kind = step.kind;
            let is_pinned = step.pinned;
            let header = if step.number.is_empty() {
                format!("STEP ({})", step.kind.label().to_uppercase())
            } else {
                format!("STEP {}", step.number)
            };

            let mut step_section =
                v_flex()
                    .gap(px(8.0))
                    .pb(px(10.0))
                    .border_b_1()
                    .border_color(rgb(0xE2E8F0))
                    .child(section_heading(&header))
                    .child(field_label("What happens"))
                    .child(Textarea::new(&self.step_text_input).small())
                    .child(field_label("Shape"))
                    .child(h_flex().flex_wrap().gap(px(4.0)).children(
                        StepKind::ALL.into_iter().map(|kind| {
                            let sid = step_id.clone();
                            let btn = Button::new(SharedString::from(format!("kind-{kind:?}")))
                                .xsmall()
                                .label(kind.label());
                            let btn = if kind == current_kind {
                                btn.primary()
                            } else {
                                btn.outline()
                            };
                            btn.on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(
                                    |f| update_step_kind(f, &sid, kind),
                                    window,
                                    cx,
                                );
                            }))
                        }),
                    ))
                    .child(field_label("Number (process steps)"))
                    .child(Input::new(&self.step_number_input).small())
                    .child(field_label("Document it makes"))
                    .child(Input::new(&self.step_doc_input).small());

            if is_pinned {
                let sid = step_id.clone();
                step_section = step_section.child(
                    Button::new("btn-unpin-step")
                        .outline()
                        .small()
                        .label("Unpin step")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_edit_and_sync(|f| unpin(f, &sid), window, cx);
                        })),
                );
            }

            let del_id = step_id;
            step_section = step_section.child(
                Button::new("btn-del-step")
                    .danger()
                    .small()
                    .label("Delete step")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let ids = HashSet::from([del_id.clone()]);
                        this.selection.clear();
                        this.apply_edit_and_sync(|f| remove_items(f, &ids), window, cx);
                    })),
            );

            panel = panel.child(step_section);
        } else if let Some(line) = selected_line {
            let line_id = line.id.clone();
            let mut line_section = v_flex()
                .gap(px(8.0))
                .pb(px(10.0))
                .border_b_1()
                .border_color(rgb(0xE2E8F0))
                .child(section_heading("LINE"))
                .child(field_label("Label"))
                .child(Input::new(&self.line_label_input).small());

            if line.pinned {
                let lid = line_id.clone();
                line_section = line_section.child(
                    Button::new("btn-unpin-line")
                        .outline()
                        .small()
                        .label("Reset line path")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_edit_and_sync(|f| unpin(f, &lid), window, cx);
                        })),
                );
            }

            line_section = line_section.child(
                Button::new("btn-del-line")
                    .danger()
                    .small()
                    .label("Delete line")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let ids = HashSet::from([line_id.clone()]);
                        this.selection.clear();
                        this.apply_edit_and_sync(|f| remove_items(f, &ids), window, cx);
                    })),
            );

            panel = panel.child(line_section);
        } else if multi_count > 1 {
            panel = panel.child(
                v_flex()
                    .gap(px(8.0))
                    .pb(px(10.0))
                    .border_b_1()
                    .border_color(rgb(0xE2E8F0))
                    .child(section_heading(&format!("{multi_count} ITEMS SELECTED")))
                    .child(
                        Button::new("btn-del-multi")
                            .danger()
                            .small()
                            .label("Delete selected")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.action_delete(&DeleteSelected, window, cx);
                            })),
                    ),
            );
        }

        // Flowchart Metadata Section
        panel = panel.child(
            v_flex()
                .gap(px(8.0))
                .pb(px(10.0))
                .border_b_1()
                .border_color(rgb(0xE2E8F0))
                .child(section_heading("FLOWCHART"))
                .child(field_label("Title"))
                .child(Input::new(&self.title_input).small())
                .child(field_label("Code"))
                .child(Input::new(&self.code_input).small())
                .child(field_label("Version"))
                .child(Input::new(&self.version_input).small()),
        );

        // Lanes Section (Rule F2)
        let mut lanes_section = v_flex().gap(px(6.0)).child(section_heading("LANES"));
        for (index, (lane_id, input_state, _)) in self.lane_inputs.iter().enumerate() {
            let lid = lane_id.clone();
            lanes_section = lanes_section.child(
                h_flex()
                    .w_full()
                    .gap(px(4.0))
                    .items_center()
                    .child(div().flex_1().child(Input::new(input_state).small()))
                    .child(
                        Button::new(SharedString::from(format!("lane-up-{index}")))
                            .ghost()
                            .xsmall()
                            .label("Up")
                            .disabled(index == 0)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| move_lane(f, index, -1), window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("lane-dn-{index}")))
                            .ghost()
                            .xsmall()
                            .label("Dn")
                            .disabled(index + 1 >= lane_count)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| move_lane(f, index, 1), window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("lane-rm-{index}")))
                            .danger()
                            .xsmall()
                            .label("x")
                            .disabled(lane_count <= 1)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_edit_and_sync(|f| remove_lane(f, &lid), window, cx);
                            })),
                    ),
            );
        }

        lanes_section = lanes_section.child(
            Button::new("btn-add-lane")
                .outline()
                .small()
                .label("+ Add lane")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_edit_and_sync(|f| add_lane(f, "New lane"), window, cx);
                })),
        );

        panel.child(lanes_section)
    }

    pub(super) fn render_status_bar(&self) -> impl IntoElement {
        let (msg_text, msg_color, bg_color) = match &self.status {
            Some(s) if s.is_error => (s.text.clone(), rgb(0xB91C1C), rgb(0xFEF2F2)),
            Some(s) => (s.text.clone(), rgb(0x334155), rgb(0xF8FAFC)),
            None => (
                "Space+Drag or Middle-Drag to pan  |  Scroll to zoom  |  Double-click / F2 to edit step text"
                    .to_owned(),
                rgb(0x64748B),
                rgb(0xF8FAFC),
            ),
        };
        let counts = format!(
            "{} lanes  |  {} steps  |  {} lines",
            self.flow().lanes.len(),
            self.flow().steps.len(),
            self.flow().lines.len(),
        );

        h_flex()
            .w_full()
            .h(px(28.0))
            .px(px(12.0))
            .justify_between()
            .items_center()
            .bg(bg_color)
            .border_t_1()
            .border_color(rgb(0xE2E8F0))
            .text_xs()
            .child(div().text_color(msg_color).child(msg_text))
            .child(div().text_color(rgb(0x64748B)).child(counts))
    }
}

fn toolbar_divider() -> impl IntoElement {
    div()
        .w(px(1.0))
        .h(px(20.0))
        .mx(px(4.0))
        .bg(rgba(0xCBD5E1FF))
}

fn section_heading(title: &str) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(rgb(0x475569))
        .child(title.to_owned())
}

fn field_label(label: &str) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(rgb(0x64748B))
        .child(label.to_owned())
}

fn shape_icon_svg(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Process => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 5H22V19H2Z" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#
        }
        StepKind::Decision => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2L22 12L12 22L2 12Z" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#
        }
        StepKind::Subprocess => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 5H22V19H2Z M5.5 5V19 M18.5 5V19" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#
        }
        StepKind::Start | StepKind::End => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M8 7H16A5 5 0 0 1 16 17H8A5 5 0 0 1 8 7Z" fill="none" stroke="currentColor" stroke-width="2"/></svg>"#
        }
    }
}
