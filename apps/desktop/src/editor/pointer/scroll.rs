//! Viewport scroll/zoom controls and live orthogonal connector preview.

use flow_core::{
    ComputedLayout, End, Flow, Point, Side, StepKind, anchor_permille_to_frac, end_point_step_at,
    nearest_side_rect, orthogonal_path, preview_line_sides, resolve_end_anchor_frac,
};
use gpui::{Context, ScrollDelta, ScrollEvent, Window};

use super::super::FlowchartEditor;
use super::super::state::EditorMode;
use crate::canvas_geom::{ConnectorDropTarget, hit_connector_drop_target};
use crate::paint::ConnectionPreview;

impl FlowchartEditor {
    pub(in crate::editor) fn set_zoom_from_slider_x(
        &mut self,
        screen_x: f64,
        track_left: f64,
        track_width: f64,
    ) {
        if track_width <= 1.0 {
            return;
        }
        let ratio = ((screen_x - track_left) / track_width).clamp(0.0, 1.0);
        let target_zoom = 0.25 + ratio * 2.25;
        let center = Point::new(
            f64::from(self.canvas_bounds.size.width) / 2.0,
            f64::from(self.canvas_bounds.size.height) / 2.0,
        );
        if self.camera.zoom > 0.0 {
            self.camera.zoom_at(center, target_zoom / self.camera.zoom);
        }
    }

    pub(in crate::editor) fn on_canvas_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let local = self.screen_to_local(event.position);
        let zoom_modifier = event.modifiers.control || event.modifiers.platform;
        match event.delta {
            ScrollDelta::Pixels(pixels) => {
                let dx = f64::from(pixels.x);
                let dy = f64::from(pixels.y);
                if dx.abs() < 0.01 && dy.abs() < 0.01 {
                    return;
                }
                if zoom_modifier {
                    // Pinch-to-zoom or Ctrl/Cmd + trackpad: smooth exponential zoom around cursor.
                    let factor = (dy.clamp(-120.0, 120.0) * 0.006).exp();
                    self.camera.zoom_at(local, factor);
                } else {
                    // Two-finger trackpad scroll pans the canvas smoothly in both axes.
                    self.camera.pan(dx, dy);
                }
            }
            ScrollDelta::Lines(lines) => {
                let lx = f64::from(lines.x);
                let ly = f64::from(lines.y);
                if lx.abs() < 0.001 && ly.abs() < 0.001 {
                    return;
                }
                if zoom_modifier {
                    // Ctrl/Cmd + mouse wheel zooms around cursor (Visio / Excel / browser standard).
                    let factor = 1.12_f64.powf(ly.clamp(-4.0, 4.0));
                    self.camera.zoom_at(local, factor);
                } else if event.modifiers.shift {
                    // Shift + mouse wheel scrolls horizontally.
                    self.camera.pan((ly + lx) * 48.0, 0.0);
                } else {
                    // Plain mouse wheel scrolls vertically (and horizontally if tilt-wheel).
                    self.camera.pan(lx * 48.0, ly * 48.0);
                }
            }
        }
        cx.notify();
    }

    pub(in crate::editor) fn build_connection_preview(
        &self,
        live: &Flow,
        layout: &ComputedLayout,
    ) -> Option<ConnectionPreview> {
        match &self.mode {
            EditorMode::ConnectingLine {
                from_step,
                from_side,
                from_anchor,
                cursor_world,
            } => {
                let from_rect = layout.step_rect(from_step)?;
                let fs_step = live.steps.iter().find(|s| s.id == *from_step);
                let from_kind = fs_step.map_or(StepKind::Process, |s| s.kind);
                let from_end = match from_side {
                    Some(side) => End::with_side_and_anchor(from_step, *side, *from_anchor),
                    None => End::auto(from_step),
                };
                let target = self.resolve_drop_target(layout, *cursor_world, from_step);
                let (
                    side,
                    end_pt,
                    to_side,
                    dynamic_target_step,
                    snapped_port,
                    other_step,
                    other_rect,
                ) = match target {
                    Some(ConnectorDropTarget::StaticPort {
                        step_id,
                        side: ts,
                        anchor: ta,
                    }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let ts_step = live.steps.iter().find(|s| s.id == step_id);
                        let ts_kind = ts_step.map_or(StepKind::Process, |s| s.kind);
                        let to_end = End::with_side_and_anchor(&step_id, ts, ta);
                        let (fs, resolved_ts) =
                            preview_line_sides(live, layout, None, &from_end, &to_end).unwrap_or((
                                from_side
                                    .unwrap_or_else(|| nearest_side_rect(from_rect, *cursor_world)),
                                ts,
                            ));
                        let to_frac = ts_step.map_or_else(
                            || anchor_permille_to_frac(ta),
                            |step| {
                                resolve_end_anchor_frac(
                                    step,
                                    ts_rect,
                                    resolved_ts,
                                    ta,
                                    fs_step,
                                    Some(from_rect),
                                )
                            },
                        );
                        let end_pt = end_point_step_at(ts_kind, ts_rect, resolved_ts, to_frac);
                        let snapped_anchor = ta
                            .or_else(|| Some((to_frac * 1000.0).round().clamp(50.0, 950.0) as u16));
                        (
                            fs,
                            end_pt,
                            resolved_ts,
                            None,
                            Some((step_id, resolved_ts, snapped_anchor)),
                            ts_step,
                            Some(ts_rect),
                        )
                    }
                    Some(ConnectorDropTarget::DynamicBody { step_id }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let ts_step = live.steps.iter().find(|s| s.id == step_id);
                        let to_end = End::auto(&step_id);
                        let fallback_fs = from_side
                            .unwrap_or_else(|| nearest_side_rect(from_rect, *cursor_world));
                        let (fs, ts_side) =
                            preview_line_sides(live, layout, None, &from_end, &to_end)
                                .unwrap_or((fallback_fs, Side::Left));
                        let to_frac = ts_step.map_or(0.5, |ts| {
                            resolve_end_anchor_frac(
                                ts,
                                ts_rect,
                                ts_side,
                                None,
                                fs_step,
                                Some(from_rect),
                            )
                        });
                        let end_pt = end_point_step_at(
                            ts_step.map_or(StepKind::Process, |s| s.kind),
                            ts_rect,
                            ts_side,
                            to_frac,
                        );
                        (
                            fs,
                            end_pt,
                            ts_side,
                            Some(step_id),
                            None,
                            ts_step,
                            Some(ts_rect),
                        )
                    }
                    None => {
                        let fs = from_side
                            .unwrap_or_else(|| nearest_side_rect(from_rect, *cursor_world));
                        (fs, *cursor_world, fs.opposite(), None, None, None, None)
                    }
                };
                let from_frac = fs_step.map_or_else(
                    || anchor_permille_to_frac(*from_anchor),
                    |fs| {
                        resolve_end_anchor_frac(
                            fs,
                            from_rect,
                            side,
                            *from_anchor,
                            other_step,
                            other_rect,
                        )
                    },
                );
                let start = end_point_step_at(from_kind, from_rect, side, from_frac);
                Some(ConnectionPreview {
                    path: orthogonal_path(start, side, end_pt, to_side, None),
                    dynamic_target_step,
                    snapped_port,
                })
            }
            EditorMode::ReconnectingLine {
                line_id,
                moving_from,
                fixed_end,
                cursor_world,
            } => {
                let fixed_rect = layout.step_rect(&fixed_end.step)?;
                let fixed_step = live.steps.iter().find(|s| s.id == fixed_end.step);
                let fallback_fixed_side = fixed_end
                    .side
                    .unwrap_or_else(|| nearest_side_rect(fixed_rect, *cursor_world));
                let target = self.resolve_drop_target(layout, *cursor_world, &fixed_end.step);
                let (
                    fixed_side,
                    drag_pt,
                    drag_side,
                    dynamic_target_step,
                    snapped_port,
                    other_step,
                    other_rect,
                ) = match target {
                    Some(ConnectorDropTarget::StaticPort {
                        step_id,
                        side: ts,
                        anchor: ta,
                    }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let ts_step = live.steps.iter().find(|s| s.id == step_id);
                        let moved_end = End::with_side_and_anchor(&step_id, ts, ta);
                        let (cand_from, cand_to) = if *moving_from {
                            (&moved_end, fixed_end)
                        } else {
                            (fixed_end, &moved_end)
                        };
                        let (resolved_fixed, resolved_drag) =
                            preview_line_sides(live, layout, Some(line_id), cand_from, cand_to)
                                .map_or((fallback_fixed_side, ts), |(fs, es)| {
                                    if *moving_from { (es, fs) } else { (fs, es) }
                                });
                        let drag_frac = ts_step.map_or_else(
                            || anchor_permille_to_frac(ta),
                            |step| {
                                resolve_end_anchor_frac(
                                    step,
                                    ts_rect,
                                    resolved_drag,
                                    ta,
                                    fixed_step,
                                    Some(fixed_rect),
                                )
                            },
                        );
                        let pt = end_point_step_at(
                            ts_step.map_or(StepKind::Process, |s| s.kind),
                            ts_rect,
                            resolved_drag,
                            drag_frac,
                        );
                        let snapped_anchor = ta.or_else(|| {
                            Some((drag_frac * 1000.0).round().clamp(50.0, 950.0) as u16)
                        });
                        (
                            resolved_fixed,
                            pt,
                            resolved_drag,
                            None,
                            Some((step_id, resolved_drag, snapped_anchor)),
                            ts_step,
                            Some(ts_rect),
                        )
                    }
                    Some(ConnectorDropTarget::DynamicBody { step_id }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let other_step = live.steps.iter().find(|s| s.id == step_id);
                        let moved_end = End::auto(&step_id);
                        let (cand_from, cand_to) = if *moving_from {
                            (&moved_end, fixed_end)
                        } else {
                            (fixed_end, &moved_end)
                        };
                        let (resolved_fixed, resolved_drag) =
                            preview_line_sides(live, layout, Some(line_id), cand_from, cand_to)
                                .map_or(
                                    (fallback_fixed_side, fallback_fixed_side.opposite()),
                                    |(fs, es)| {
                                        if *moving_from { (es, fs) } else { (fs, es) }
                                    },
                                );
                        let drag_frac = other_step.map_or(0.5, |os| {
                            resolve_end_anchor_frac(
                                os,
                                ts_rect,
                                resolved_drag,
                                None,
                                fixed_step,
                                Some(fixed_rect),
                            )
                        });
                        let pt = end_point_step_at(
                            other_step.map_or(StepKind::Process, |s| s.kind),
                            ts_rect,
                            resolved_drag,
                            drag_frac,
                        );
                        (
                            resolved_fixed,
                            pt,
                            resolved_drag,
                            Some(step_id),
                            None,
                            other_step,
                            Some(ts_rect),
                        )
                    }
                    None => (
                        fallback_fixed_side,
                        *cursor_world,
                        fallback_fixed_side.opposite(),
                        None,
                        None,
                        None,
                        None,
                    ),
                };
                let fixed_frac = fixed_step.map_or_else(
                    || anchor_permille_to_frac(fixed_end.anchor),
                    |fs| {
                        resolve_end_anchor_frac(
                            fs,
                            fixed_rect,
                            fixed_side,
                            fixed_end.anchor,
                            other_step,
                            other_rect,
                        )
                    },
                );
                let fixed_pt = end_point_step_at(
                    fixed_step.map_or(StepKind::Process, |s| s.kind),
                    fixed_rect,
                    fixed_side,
                    fixed_frac,
                );
                let path = if *moving_from {
                    orthogonal_path(drag_pt, drag_side, fixed_pt, fixed_side, None)
                } else {
                    orthogonal_path(fixed_pt, fixed_side, drag_pt, drag_side, None)
                };
                Some(ConnectionPreview {
                    path,
                    dynamic_target_step,
                    snapped_port,
                })
            }
            _ => None,
        }
    }

    pub(super) fn resolve_drop_target(
        &self,
        layout: &ComputedLayout,
        world_pt: Point,
        excluded_step: &str,
    ) -> Option<ConnectorDropTarget> {
        hit_connector_drop_target(
            self.flow(),
            layout,
            world_pt,
            excluded_step,
            self.camera.zoom,
        )
    }
}
