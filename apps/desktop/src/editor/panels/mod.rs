//! Visio-inspired slim left stencil rail, canvas viewport, sheet tab strip, and bottom status/zoom bar.

mod inline_overlay;
mod outline;
mod sheet_tabs;
mod viewport;

pub(in crate::editor) use self::sheet_tabs::{SHEET_TAB_SCROLL_SLOT, SheetTabScroll};

use flow_core::{DEFAULT_MAX_COLS_PER_PAGE, Point, StepKind, split_flow_pages};
use rune::{Cursor, Drag, El, Phase, Tx, col, el, row};

use super::FlowchartEditor;
use super::icons::{
    ICON_DOCUMENT, ICON_FIT, ICON_LANE, ICON_MINIMAP, ICON_MINUS, ICON_PLUS, shape_icon_svg,
    svg_icon,
};
use super::state::{EditorMode, PageViewMode};
use crate::theme::{
    ACCENT, ACCENT_BORDER, ACCENT_FOREGROUND, BACKGROUND, BORDER, BORDER_SUBTLE, CARD, CTRL_MD,
    CTRL_XS, DESTRUCTIVE, FOREGROUND, HOVER, ICON_SM, ICON_STENCIL, MUTED_FOREGROUND, PRIMARY,
    RADIUS_SM, RADIUS_XS, SHAPES_RAIL_WIDTH, SIDEBAR, SIDEBAR_BORDER, SIDEBAR_FOREGROUND,
    SLIDER_TRACK, SPACE_0_5, SPACE_1, SPACE_1_5, SPACE_2, SPACE_3, STATUS_BAR_HEIGHT, TYPE_NUMERIC,
    TYPE_RIBBON_ITEM, WEIGHT_MEDIUM, WEIGHT_NORMAL, rgb, typeset_with,
};

impl FlowchartEditor {
    fn handle_palette_shape_drag(&mut self, kind: StepKind, drag: &mut Drag, tx: &mut Tx) {
        match drag.phase {
            Phase::Down => {
                if self.mode.is_editing() {
                    let value = self.inline_editor.text.clone();
                    self.commit_inline_edit(Some(value), Some(tx));
                }
                self.quick_kind = kind;
                self.mode = EditorMode::DraggingPaletteShape {
                    kind,
                    start_screen: Point::new(f64::from(drag.window[0]), f64::from(drag.window[1])),
                    target: None,
                    cursor_world: None,
                    dragged: false,
                };
            }
            Phase::Move => self.on_drag_move(drag.window, tx),
            Phase::Up => {
                if drag.cancelled() {
                    self.mode = EditorMode::Idle;
                } else {
                    self.on_drag_up(drag.window, tx);
                }
            }
        }
    }

    fn handle_palette_document_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
        match drag.phase {
            Phase::Down => {
                if self.mode.is_editing() {
                    let value = self.inline_editor.text.clone();
                    self.commit_inline_edit(Some(value), Some(tx));
                }
                self.mode = EditorMode::DraggingPaletteDocument {
                    start_screen: Point::new(f64::from(drag.window[0]), f64::from(drag.window[1])),
                    target_step: None,
                    cursor_world: None,
                    dragged: false,
                };
            }
            Phase::Move => self.on_drag_move(drag.window, tx),
            Phase::Up => {
                if drag.cancelled() {
                    self.mode = EditorMode::Idle;
                } else {
                    self.on_drag_up(drag.window, tx);
                }
            }
        }
    }

    fn handle_palette_lane_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
        match drag.phase {
            Phase::Down => {
                if self.mode.is_editing() {
                    let value = self.inline_editor.text.clone();
                    self.commit_inline_edit(Some(value), Some(tx));
                }
                self.mode = EditorMode::DraggingPaletteLane {
                    start_screen: Point::new(f64::from(drag.window[0]), f64::from(drag.window[1])),
                    cursor_world: None,
                    insert_index: None,
                    dragged: false,
                };
            }
            Phase::Move => self.on_drag_move(drag.window, tx),
            Phase::Up => {
                if drag.cancelled() {
                    self.mode = EditorMode::Idle;
                } else {
                    self.on_drag_up(drag.window, tx);
                }
            }
        }
    }

    /// Render the fixed slim icon stencil rail on the left.
    pub(super) fn render_palette(&self) -> El {
        let mut rail = col()
            .key("stencil-rail")
            .w(SHAPES_RAIL_WIDTH)
            .h_full()
            .py(SPACE_2)
            .gap(SPACE_1)
            .items_center()
            .fill(rgb(SIDEBAR))
            .border_sides([0.0, 1.0, 0.0, 0.0], rgb(SIDEBAR_BORDER));

        for kind in StepKind::STENCIL {
            let is_active = self.quick_kind.is_same_shape(kind);
            let btn = el()
                .key(format!("rail-shape-{kind:?}"))
                .size(36.0, CTRL_MD)
                .center()
                .radius(RADIUS_SM)
                .fill(rgb(if is_active { ACCENT } else { SIDEBAR }))
                .border(1.0, rgb(if is_active { ACCENT_BORDER } else { SIDEBAR }))
                .hover(rgb(if is_active { ACCENT } else { HOVER }))
                .cursor(Cursor::Grab)
                .help(format!("Drag {} onto canvas", kind.label()))
                .on_drag(
                    move |s: &mut FlowchartEditor, drag: &mut Drag, tx: &mut Tx| {
                        s.handle_palette_shape_drag(kind, drag, tx);
                    },
                )
                .child(svg_icon(
                    shape_icon_svg(kind),
                    ICON_STENCIL,
                    if is_active {
                        ACCENT_FOREGROUND
                    } else {
                        SIDEBAR_FOREGROUND
                    },
                ));
            rail = rail.child(btn);
        }

        let divider = el().w(26.0).h(1.0).my(SPACE_0_5).fill(rgb(BORDER_SUBTLE));
        let doc_btn = el()
            .key("rail-document")
            .size(36.0, CTRL_MD)
            .center()
            .radius(RADIUS_SM)
            .fill(rgb(SIDEBAR))
            .hover(rgb(HOVER))
            .cursor(Cursor::Grab)
            .help("Drag Document onto a shape (or click with shape selected)")
            .on_drag(|s: &mut FlowchartEditor, drag: &mut Drag, tx: &mut Tx| {
                s.handle_palette_document_drag(drag, tx);
            })
            .child(svg_icon(ICON_DOCUMENT, ICON_STENCIL, SIDEBAR_FOREGROUND));

        let lane_btn = el()
            .key("rail-swimlane")
            .size(36.0, CTRL_MD)
            .center()
            .radius(RADIUS_SM)
            .fill(rgb(SIDEBAR))
            .hover(rgb(HOVER))
            .cursor(Cursor::Grab)
            .help("Drag Swimlane onto canvas (or click to append)")
            .on_drag(|s: &mut FlowchartEditor, drag: &mut Drag, tx: &mut Tx| {
                s.handle_palette_lane_drag(drag, tx);
            })
            .child(svg_icon(ICON_LANE, ICON_STENCIL, SIDEBAR_FOREGROUND));

        rail.child(divider).child(doc_btn).child(lane_btn)
    }

    /// Render the bottom status bar with print-page preview chips, status text, and zoom controls.
    pub(super) fn render_status_bar(&self) -> El {
        let mut left = row().items_center().gap(SPACE_2).grow(1.0).min_w(0.0);

        if self.flow().page_breaks.is_some() {
            let pages = split_flow_pages(self.flow(), DEFAULT_MAX_COLS_PER_PAGE);
            let cur_view = self.page_view_mode();
            let mut chips = row().items_center().gap(SPACE_0_5).child(typeset_with(
                TYPE_RIBBON_ITEM,
                WEIGHT_NORMAL,
                MUTED_FOREGROUND,
                "Print pages",
            ));
            let all_active = cur_view == PageViewMode::All;
            chips = chips.child(
                el().key("page-chip-all")
                    .h(18.0)
                    .px(6.0)
                    .center()
                    .radius(RADIUS_XS)
                    .fill(rgb(if all_active { ACCENT } else { CARD }))
                    .border(1.0, rgb(if all_active { ACCENT_BORDER } else { BORDER }))
                    .hover(rgb(if all_active { ACCENT } else { HOVER }))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut FlowchartEditor| s.set_page_view_mode(PageViewMode::All))
                    .child(typeset_with(
                        TYPE_NUMERIC,
                        if all_active {
                            WEIGHT_MEDIUM
                        } else {
                            WEIGHT_NORMAL
                        },
                        if all_active {
                            ACCENT_FOREGROUND
                        } else {
                            FOREGROUND
                        },
                        "All",
                    )),
            );
            for i in 0..pages.len() {
                let active = cur_view == PageViewMode::Page(i);
                chips = chips.child(
                    el().key(format!("page-chip-{i}"))
                        .h(18.0)
                        .px(6.0)
                        .center()
                        .radius(RADIUS_XS)
                        .fill(rgb(if active { ACCENT } else { CARD }))
                        .border(1.0, rgb(if active { ACCENT_BORDER } else { BORDER }))
                        .hover(rgb(if active { ACCENT } else { HOVER }))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut FlowchartEditor| {
                            s.set_page_view_mode(PageViewMode::Page(i));
                        })
                        .child(typeset_with(
                            TYPE_NUMERIC,
                            if active { WEIGHT_MEDIUM } else { WEIGHT_NORMAL },
                            if active {
                                ACCENT_FOREGROUND
                            } else {
                                FOREGROUND
                            },
                            format!("{}", i + 1),
                        )),
                );
            }
            left = left.child(chips);
        }

        if let Some(status) = self.status_message() {
            left = left.child(
                typeset_with(
                    TYPE_RIBBON_ITEM,
                    WEIGHT_NORMAL,
                    if status.is_error {
                        DESTRUCTIVE
                    } else {
                        MUTED_FOREGROUND
                    },
                    status.text.as_str(),
                )
                .truncate()
                .min_w(0.0),
            );
        }

        let minimap_on = self.show_minimap();
        let zoom_pct = (self.camera.zoom * 100.0).round() as u32;
        let slider_ratio = ((self.camera.zoom - 0.25) / 2.25).clamp(0.0, 1.0) as f32;
        let slider_w = 84.0_f32;
        let knob_x = (slider_ratio * (slider_w - 10.0)).clamp(0.0, slider_w - 10.0);

        let slider = el()
            .key("zoom-slider-track")
            .size(slider_w, CTRL_XS)
            .items_center()
            .cursor(Cursor::ResizeEw)
            .help("Drag to adjust zoom (25%-250%)")
            .on_drag(|s: &mut FlowchartEditor, drag: &mut Drag, tx: &mut Tx| {
                let left_edge = f64::from(drag.window[0] - drag.x);
                let width = f64::from(drag.w.max(1.0));
                match drag.phase {
                    Phase::Down => {
                        s.set_zoom_from_slider_x(f64::from(drag.window[0]), left_edge, width);
                        s.mode = EditorMode::DraggingZoomSlider {
                            track_left: left_edge,
                            track_width: width,
                        };
                    }
                    Phase::Move => s.on_drag_move(drag.window, tx),
                    Phase::Up => {
                        s.mode = EditorMode::Idle;
                    }
                }
            })
            .child(
                el().w(slider_w)
                    .h(2.0)
                    .absolute(0.0, 9.0)
                    .radius(1.0)
                    .fill(rgb(SLIDER_TRACK)),
            )
            .child(
                el().size(10.0, 10.0)
                    .absolute(knob_x, 5.0)
                    .radius(5.0)
                    .fill(rgb(PRIMARY)),
            );

        let right = row()
            .items_center()
            .gap(SPACE_1)
            .child(
                el().key("sb-minimap")
                    .size(CTRL_XS, CTRL_XS)
                    .center()
                    .radius(RADIUS_XS)
                    .fill(rgb(if minimap_on { ACCENT } else { BACKGROUND }))
                    .hover(rgb(if minimap_on { ACCENT } else { HOVER }))
                    .cursor(Cursor::Pointer)
                    .help("Toggle Pan & Zoom Minimap")
                    .on_press(|s: &mut FlowchartEditor| s.action_toggle_minimap())
                    .child(svg_icon(
                        ICON_MINIMAP,
                        ICON_SM,
                        if minimap_on {
                            ACCENT_FOREGROUND
                        } else {
                            MUTED_FOREGROUND
                        },
                    )),
            )
            .child(
                el().key("sb-fit")
                    .size(CTRL_XS, CTRL_XS)
                    .center()
                    .radius(RADIUS_XS)
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help("Fit to Window (Ctrl+0)")
                    .on_press(|s: &mut FlowchartEditor| s.action_zoom_fit())
                    .child(svg_icon(ICON_FIT, ICON_SM, MUTED_FOREGROUND)),
            )
            .child(
                el().key("sb-zoom-out")
                    .size(CTRL_XS, CTRL_XS)
                    .center()
                    .radius(RADIUS_XS)
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help("Zoom Out (Ctrl+-)")
                    .on_press(|s: &mut FlowchartEditor| s.action_zoom_out())
                    .child(svg_icon(ICON_MINUS, 11.0, MUTED_FOREGROUND)),
            )
            .child(slider)
            .child(
                el().key("sb-zoom-in")
                    .size(CTRL_XS, CTRL_XS)
                    .center()
                    .radius(RADIUS_XS)
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help("Zoom In (Ctrl+=)")
                    .on_press(|s: &mut FlowchartEditor| s.action_zoom_in())
                    .child(svg_icon(ICON_PLUS, 11.0, MUTED_FOREGROUND)),
            )
            .child(
                el().key("sb-zoom-pct")
                    .h(CTRL_XS)
                    .px(SPACE_1_5)
                    .center()
                    .radius(RADIUS_XS)
                    .hover(rgb(HOVER))
                    .cursor(Cursor::Pointer)
                    .help("Reset Zoom to 100%")
                    .on_press(|s: &mut FlowchartEditor| {
                        let center = Point::new(
                            f64::from(s.canvas_rect[2]) * 0.5,
                            f64::from(s.canvas_rect[3]) * 0.5,
                        );
                        if s.camera.zoom > 0.0 {
                            let factor = 1.0 / s.camera.zoom;
                            s.camera.zoom_at(center, factor);
                        }
                    })
                    .child(typeset_with(
                        TYPE_NUMERIC,
                        WEIGHT_MEDIUM,
                        MUTED_FOREGROUND,
                        format!("{zoom_pct}%"),
                    )),
            );

        row()
            .key("status-bar")
            .w_full()
            .h(STATUS_BAR_HEIGHT)
            .px(SPACE_3)
            .gap(SPACE_2)
            .items_center()
            .justify_between()
            .fill(rgb(BACKGROUND))
            .border_sides([1.0, 0.0, 0.0, 0.0], rgb(BORDER_SUBTLE))
            .child(left)
            .child(right)
    }
}
