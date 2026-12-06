//! Viewport scroll/zoom controls and live orthogonal connector preview.

use flow_core::{
    ComputedLayout, Flow, Point, StepKind, anchor_permille_to_frac, best_sides_between,
    end_point_step_at, nearest_side_rect, orthogonal_path, resolve_end_anchor_frac,
};
use gpui::{Context, ScrollDelta, ScrollEvent, Window};

use super::super::FlowchartEditor;
use super::super::state::EditorMode;
use super::drag::DropTarget;
use crate::canvas_geom::{hit_connection_port, hit_step};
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
                let side = from_side.unwrap_or_else(|| nearest_side_rect(from_rect, *cursor_world));
                let target = self.resolve_drop_target(layout, *cursor_world, from_step);
                let (end_pt, to_side, target_step, other_step, other_rect) = match target {
                    Some(DropTarget::StaticPort {
                        step_id,
                        side: ts,
                        anchor: ta,
                    }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let ts_step = live.steps.iter().find(|s| s.id == step_id);
                        let ts_kind = ts_step.map_or(StepKind::Process, |s| s.kind);
                        let end_pt =
                            end_point_step_at(ts_kind, ts_rect, ts, anchor_permille_to_frac(ta));
                        (end_pt, ts, Some(step_id), ts_step, Some(ts_rect))
                    }
                    Some(DropTarget::DynamicBody {
                        step_id,
                        preview_side,
                    }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let ts_step = live.steps.iter().find(|s| s.id == step_id);
                        let ts_side = match (fs_step, ts_step) {
                            (Some(fs), Some(ts)) => best_sides_between(live, fs, ts).1,
                            _ => preview_side,
                        };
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
                        (end_pt, ts_side, Some(step_id), ts_step, Some(ts_rect))
                    }
                    None => (*cursor_world, side.opposite(), None, None, None),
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
                    target_step,
                })
            }
            EditorMode::ReconnectingLine {
                moving_from,
                fixed_end,
                cursor_world,
                ..
            } => {
                let fixed_rect = layout.step_rect(&fixed_end.step)?;
                let fixed_step = live.steps.iter().find(|s| s.id == fixed_end.step);
                let fixed_side = fixed_end
                    .side
                    .unwrap_or_else(|| nearest_side_rect(fixed_rect, *cursor_world));
                let target = self.resolve_drop_target(layout, *cursor_world, &fixed_end.step);
                let (drag_pt, drag_side, target_step, other_step, other_rect) = match target {
                    Some(DropTarget::StaticPort {
                        step_id,
                        side: ts,
                        anchor: ta,
                    }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let ts_step = live.steps.iter().find(|s| s.id == step_id);
                        let pt = end_point_step_at(
                            ts_step.map_or(StepKind::Process, |s| s.kind),
                            ts_rect,
                            ts,
                            anchor_permille_to_frac(ta),
                        );
                        (pt, ts, Some(step_id), ts_step, Some(ts_rect))
                    }
                    Some(DropTarget::DynamicBody {
                        step_id,
                        preview_side,
                    }) => {
                        let ts_rect = layout.step_rect(&step_id)?;
                        let other_step = live.steps.iter().find(|s| s.id == step_id);
                        let ts_side = match (fixed_step, other_step) {
                            (Some(fs), Some(os)) => {
                                if *moving_from {
                                    best_sides_between(live, os, fs).0
                                } else {
                                    best_sides_between(live, fs, os).1
                                }
                            }
                            _ => preview_side,
                        };
                        let drag_frac = other_step.map_or(0.5, |os| {
                            resolve_end_anchor_frac(
                                os,
                                ts_rect,
                                ts_side,
                                None,
                                fixed_step,
                                Some(fixed_rect),
                            )
                        });
                        let pt = end_point_step_at(
                            other_step.map_or(StepKind::Process, |s| s.kind),
                            ts_rect,
                            ts_side,
                            drag_frac,
                        );
                        (pt, ts_side, Some(step_id), other_step, Some(ts_rect))
                    }
                    None => (*cursor_world, fixed_side.opposite(), None, None, None),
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
                Some(ConnectionPreview { path, target_step })
            }
            _ => None,
        }
    }

    pub(super) fn resolve_drop_target(
        &self,
        layout: &ComputedLayout,
        world_pt: Point,
        excluded_step: &str,
    ) -> Option<DropTarget> {
        let flow = self.flow();
        for step in flow.steps.iter().rev() {
            if step.id == excluded_step {
                continue;
            }
            if let Some((side, anchor)) =
                hit_connection_port(flow, layout, step, world_pt, self.camera.zoom)
            {
                return Some(DropTarget::StaticPort {
                    step_id: step.id.clone(),
                    side,
                    anchor,
                });
            }
        }
        if let Some(step) = hit_step(flow, layout, world_pt)
            && step.id != excluded_step
            && let Some(rect) = layout.step_rect(&step.id)
        {
            let preview_side = nearest_side_rect(rect, world_pt);
            return Some(DropTarget::DynamicBody {
                step_id: step.id.clone(),
                preview_side,
            });
        }
        None
    }
}
