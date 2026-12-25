//! Viewport scroll/zoom controls and live orthogonal connector preview.

use flow_core::{
    ComputedLayout, End, Flow, Point, Side, StepKind, anchor_permille_to_frac, end_point_step_at,
    nearest_side_rect, orthogonal_path, preview_line_sides, resolve_end_anchor_frac,
};
use rune::{MagnifyEvent, WheelEvent};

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
            f64::from(self.canvas_rect[2]) * 0.5,
            f64::from(self.canvas_rect[3]) * 0.5,
        );
        if self.camera.zoom > 0.0 {
            self.camera.zoom_at(center, target_zoom / self.camera.zoom);
        }
    }

    pub(in crate::editor) fn on_canvas_wheel(&mut self, ev: WheelEvent) -> bool {
        let local = Point::new(f64::from(ev.x), f64::from(ev.y));
        let zoom_modifier = ev.mods.ctrl || ev.mods.cmd;
        let dx = f64::from(ev.dx);
        let dy = f64::from(ev.dy);
        if dx.abs() < 0.01 && dy.abs() < 0.01 {
            return false;
        }
        if zoom_modifier {
            let factor = (dy.clamp(-120.0, 120.0) * 0.006).exp();
            self.camera.zoom_at(local, factor);
        } else if ev.mods.shift && !ev.precise && dx.abs() < 0.01 {
            self.camera.pan(dy, 0.0);
        } else {
            self.camera.pan(dx, dy);
        }
        true
    }

    pub(in crate::editor) fn on_canvas_magnify(&mut self, ev: MagnifyEvent) -> bool {
        let local = Point::new(f64::from(ev.x), f64::from(ev.y));
        let factor = (1.0 + f64::from(ev.delta)).clamp(0.5, 2.0);
        self.camera.zoom_at(local, factor);
        true
    }

    pub(in crate::editor) fn resolve_drop_target(
        &self,
        layout: &ComputedLayout,
        world_pt: Point,
        exclude_step_id: &str,
    ) -> Option<ConnectorDropTarget> {
        hit_connector_drop_target(
            self.flow(),
            layout,
            world_pt,
            exclude_step_id,
            self.camera.zoom,
        )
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
                let path = orthogonal_path(start, side, end_pt, to_side, None);
                Some(ConnectionPreview {
                    path,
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
                let fixed_kind = fixed_step.map_or(StepKind::Process, |s| s.kind);
                let target = self.resolve_drop_target(layout, *cursor_world, &fixed_end.step);
                let (
                    fixed_side,
                    moving_pt,
                    moving_side,
                    dynamic_target_step,
                    snapped_port,
                    other_step,
                    other_rect,
                ) = match target {
                    Some(ConnectorDropTarget::StaticPort {
                        step_id,
                        side: ms,
                        anchor: ma,
                    }) => {
                        let m_rect = layout.step_rect(&step_id)?;
                        let m_step = live.steps.iter().find(|s| s.id == step_id);
                        let m_kind = m_step.map_or(StepKind::Process, |s| s.kind);
                        let moved_end = End::with_side_and_anchor(&step_id, ms, ma);
                        let (from_e, to_e) = if *moving_from {
                            (&moved_end, fixed_end)
                        } else {
                            (fixed_end, &moved_end)
                        };
                        let fallback_fs = fixed_end
                            .side
                            .unwrap_or_else(|| nearest_side_rect(fixed_rect, *cursor_world));
                        let (res_from, res_to) =
                            preview_line_sides(live, layout, Some(line_id), from_e, to_e)
                                .unwrap_or(if *moving_from {
                                    (ms, fallback_fs)
                                } else {
                                    (fallback_fs, ms)
                                });
                        let (fs, resolved_ms) = if *moving_from {
                            (res_to, res_from)
                        } else {
                            (res_from, res_to)
                        };
                        let m_frac = m_step.map_or_else(
                            || anchor_permille_to_frac(ma),
                            |step| {
                                resolve_end_anchor_frac(
                                    step,
                                    m_rect,
                                    resolved_ms,
                                    ma,
                                    fixed_step,
                                    Some(fixed_rect),
                                )
                            },
                        );
                        let moving_pt = end_point_step_at(m_kind, m_rect, resolved_ms, m_frac);
                        let snapped_anchor = ma
                            .or_else(|| Some((m_frac * 1000.0).round().clamp(50.0, 950.0) as u16));
                        (
                            fs,
                            moving_pt,
                            resolved_ms,
                            None,
                            Some((step_id, resolved_ms, snapped_anchor)),
                            m_step,
                            Some(m_rect),
                        )
                    }
                    Some(ConnectorDropTarget::DynamicBody { step_id }) => {
                        let m_rect = layout.step_rect(&step_id)?;
                        let m_step = live.steps.iter().find(|s| s.id == step_id);
                        let moved_end = End::auto(&step_id);
                        let (from_e, to_e) = if *moving_from {
                            (&moved_end, fixed_end)
                        } else {
                            (fixed_end, &moved_end)
                        };
                        let fallback_fs = fixed_end
                            .side
                            .unwrap_or_else(|| nearest_side_rect(fixed_rect, *cursor_world));
                        let (res_from, res_to) =
                            preview_line_sides(live, layout, Some(line_id), from_e, to_e)
                                .unwrap_or((fallback_fs, fallback_fs.opposite()));
                        let (fs, resolved_ms) = if *moving_from {
                            (res_to, res_from)
                        } else {
                            (res_from, res_to)
                        };
                        let m_frac = m_step.map_or(0.5, |step| {
                            resolve_end_anchor_frac(
                                step,
                                m_rect,
                                resolved_ms,
                                None,
                                fixed_step,
                                Some(fixed_rect),
                            )
                        });
                        let moving_pt = end_point_step_at(
                            m_step.map_or(StepKind::Process, |s| s.kind),
                            m_rect,
                            resolved_ms,
                            m_frac,
                        );
                        (
                            fs,
                            moving_pt,
                            resolved_ms,
                            Some(step_id),
                            None,
                            m_step,
                            Some(m_rect),
                        )
                    }
                    None => {
                        let fs = fixed_end
                            .side
                            .unwrap_or_else(|| nearest_side_rect(fixed_rect, *cursor_world));
                        (fs, *cursor_world, fs.opposite(), None, None, None, None)
                    }
                };
                let fixed_frac = fixed_step.map_or_else(
                    || anchor_permille_to_frac(fixed_end.anchor),
                    |step| {
                        resolve_end_anchor_frac(
                            step,
                            fixed_rect,
                            fixed_side,
                            fixed_end.anchor,
                            other_step,
                            other_rect,
                        )
                    },
                );
                let fixed_pt = end_point_step_at(fixed_kind, fixed_rect, fixed_side, fixed_frac);
                let (start, s_side, end, e_side) = if *moving_from {
                    (moving_pt, moving_side, fixed_pt, fixed_side)
                } else {
                    (fixed_pt, fixed_side, moving_pt, moving_side)
                };
                let path = orthogonal_path(start, s_side, end, e_side, None);
                Some(ConnectionPreview {
                    path,
                    dynamic_target_step,
                    snapped_port,
                })
            }
            _ => None,
        }
    }
}
