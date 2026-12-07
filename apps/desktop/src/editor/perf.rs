//! Lightweight per-window performance diagnostics: fixed-size frame paint ring buffer,
//! layout-cache hit/miss and work counters, launch milestone marks, and opt-in HUD overlay.
//!
//! Stored in [`PERF_SLOT`] (`simpul_kernel::StateSlots`) so `FlowchartEditor` gains zero flat
//! fields. Recording a frame performs zero heap allocations in steady state.

use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::Instant;

use flow_core::LayoutMetrics;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};
use gpui_component::{h_flex, v_flex};
use simpul_kernel::Slot;

use super::FlowchartEditor;
use crate::theme::{
    BORDER, CARD, FOREGROUND, HOVER, MUTED_FOREGROUND, RADIUS_SM, SPACE_1, SPACE_1_5, SPACE_2,
    SPACE_2_5, STATUS_BAR_HEIGHT, TYPE_LABEL, TYPE_NUMERIC, font_features_tabular, shadow_popover,
    typeset,
};

const PAINT_RING_CAP: usize = 120;

/// Startup configuration for performance telemetry and launch marks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PerfConfig {
    pub show_hud: bool,
    pub launch_marks: bool,
    pub launch_origin: Instant,
}

impl Default for PerfConfig {
    fn default() -> Self {
        Self {
            show_hud: false,
            launch_marks: false,
            launch_origin: Instant::now(),
        }
    }
}

/// Emit one microsecond launch milestone line on stdout for `strobe` and startup scripts.
pub(crate) fn emit_launch_mark(origin: Instant, name: &str) {
    let us = origin.elapsed().as_micros();
    println!("simpul-launch {name} {us}");
    let _ = io::stdout().flush();
}

#[derive(Debug)]
struct PerfTracker {
    visible: bool,
    launch_origin: Option<Instant>,
    emitted_first_frame: bool,
    paint_ring: [f64; PAINT_RING_CAP],
    paint_len: usize,
    paint_cursor: usize,
    last_paint_ms: f64,
    frames_painted: u64,
    layout_hits: u64,
    layout_misses: u64,
    last_layout_ms: f64,
    max_layout_ms: f64,
    last_metrics: LayoutMetrics,
}

impl PerfTracker {
    fn new(config: PerfConfig) -> Self {
        Self {
            visible: config.show_hud,
            launch_origin: config.launch_marks.then_some(config.launch_origin),
            emitted_first_frame: false,
            paint_ring: [0.0; PAINT_RING_CAP],
            paint_len: 0,
            paint_cursor: 0,
            last_paint_ms: 0.0,
            frames_painted: 0,
            layout_hits: 0,
            layout_misses: 0,
            last_layout_ms: 0.0,
            max_layout_ms: 0.0,
            last_metrics: LayoutMetrics::default(),
        }
    }

    fn paint_percentiles(&self) -> (f64, f64) {
        if self.paint_len == 0 {
            return (0.0, 0.0);
        }
        let mut sorted = [0.0_f64; PAINT_RING_CAP];
        let count = self.paint_len.min(PAINT_RING_CAP);
        sorted[..count].copy_from_slice(&self.paint_ring[..count]);
        let slice = &mut sorted[..count];
        slice.sort_by(f64::total_cmp);
        let p50_idx = ((count - 1) as f64 * 0.50).round() as usize;
        let p95_idx = ((count - 1) as f64 * 0.95).round() as usize;
        (slice[p50_idx.min(count - 1)], slice[p95_idx.min(count - 1)])
    }
}

/// Shared per-window handle stored in [`PERF_SLOT`] and cloned into the canvas paint closure.
#[derive(Debug, Clone)]
pub(in crate::editor) struct PerfMonitorHandle {
    inner: Rc<RefCell<PerfTracker>>,
}

impl PerfMonitorHandle {
    pub(in crate::editor) fn new(config: PerfConfig) -> Self {
        Self {
            inner: Rc::new(RefCell::new(PerfTracker::new(config))),
        }
    }

    pub(in crate::editor) fn is_visible(&self) -> bool {
        self.inner.borrow().visible
    }

    pub(in crate::editor) fn toggle_visible(&self) -> bool {
        let mut guard = self.inner.borrow_mut();
        guard.visible = !guard.visible;
        guard.visible
    }

    pub(in crate::editor) fn record_layout_hit(&self) {
        let mut guard = self.inner.borrow_mut();
        guard.layout_hits = guard.layout_hits.saturating_add(1);
    }

    pub(in crate::editor) fn record_layout_miss(&self, ms: f64, metrics: LayoutMetrics) {
        let mut guard = self.inner.borrow_mut();
        guard.layout_misses = guard.layout_misses.saturating_add(1);
        guard.last_layout_ms = ms;
        if ms > guard.max_layout_ms {
            guard.max_layout_ms = ms;
        }
        guard.last_metrics = metrics;
    }

    pub(in crate::editor) fn record_paint(&self, ms: f64) {
        let emit_origin = {
            let mut guard = self.inner.borrow_mut();
            let idx = guard.paint_cursor;
            guard.paint_ring[idx] = ms;
            guard.paint_cursor = (idx + 1) % PAINT_RING_CAP;
            if guard.paint_len < PAINT_RING_CAP {
                guard.paint_len += 1;
            }
            guard.last_paint_ms = ms;
            guard.frames_painted = guard.frames_painted.saturating_add(1);
            if guard.emitted_first_frame {
                None
            } else {
                guard.emitted_first_frame = true;
                guard.launch_origin
            }
        };
        if let Some(origin) = emit_origin {
            emit_launch_mark(origin, "frame.first.painted");
        }
    }
}

/// Per-window slot holding the editor's performance telemetry ring and HUD visibility.
pub(in crate::editor) static PERF_SLOT: Slot<PerfMonitorHandle> = Slot::new();

impl FlowchartEditor {
    pub(in crate::editor) fn perf_handle(&self) -> Option<PerfMonitorHandle> {
        self.slots.get(&PERF_SLOT).cloned()
    }

    pub(in crate::editor) fn render_perf_hud(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let handle = self.perf_handle()?;
        if !handle.is_visible() {
            return None;
        }

        let (
            frames,
            last_paint,
            p50_paint,
            p95_paint,
            last_layout,
            max_layout,
            hits,
            misses,
            metrics,
        ) = {
            let guard = handle.inner.borrow();
            let (p50, p95) = guard.paint_percentiles();
            (
                guard.frames_painted,
                guard.last_paint_ms,
                p50,
                p95,
                guard.last_layout_ms,
                guard.max_layout_ms,
                guard.layout_hits,
                guard.layout_misses,
                guard.last_metrics,
            )
        };
        let total_cache = hits.saturating_add(misses);
        let hit_pct = if total_cache == 0 {
            100.0
        } else {
            (hits as f64 / total_cache as f64) * 100.0
        };

        let paint_line =
            format!("Paint {last_paint:.2} ms  (p50 {p50_paint:.2} / p95 {p95_paint:.2})");
        let layout_line = format!(
            "Layout {last_layout:.2} ms (max {max_layout:.2})  ·  cache {hit_pct:.0}% ({hits}/{total_cache})"
        );
        let route_line = format!(
            "Route fast {}/{}  ·  A* {} ({} pops)  ·  hop chk {}",
            metrics.route.fast_path_hits,
            metrics.route.lines_routed,
            metrics.route.astar_runs,
            metrics.route.astar_states_popped,
            metrics.hops.segments_checked,
        );

        Some(
            v_flex()
                .id("perf-hud-overlay")
                .absolute()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .left(px(58.0))
                .bottom(px(STATUS_BAR_HEIGHT + 38.0))
                .px(px(SPACE_2_5))
                .py(px(SPACE_2))
                .gap(px(SPACE_1))
                .rounded(px(RADIUS_SM))
                .bg(rgb(CARD))
                .border_1()
                .border_color(rgb(BORDER))
                .shadow(shadow_popover())
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap(px(SPACE_2))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(FOREGROUND))
                                .font_features(font_features_tabular())
                                .child(typeset(TYPE_LABEL, format!("Perf  ·  {frames} frames"))),
                        )
                        .child(
                            div()
                                .id("perf-hud-close")
                                .px(px(SPACE_1_5))
                                .rounded(px(RADIUS_SM))
                                .cursor_pointer()
                                .text_size(px(TYPE_LABEL.size))
                                .text_color(rgb(MUTED_FOREGROUND))
                                .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(FOREGROUND)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(perf) = this.perf_handle() {
                                        perf.toggle_visible();
                                        cx.notify();
                                    }
                                }))
                                .child("x"),
                        ),
                )
                .child(
                    div()
                        .text_color(rgb(FOREGROUND))
                        .font_features(font_features_tabular())
                        .child(typeset(TYPE_NUMERIC, paint_line)),
                )
                .child(
                    div()
                        .text_color(rgb(MUTED_FOREGROUND))
                        .font_features(font_features_tabular())
                        .child(typeset(TYPE_NUMERIC, layout_line)),
                )
                .child(
                    div()
                        .text_color(rgb(MUTED_FOREGROUND))
                        .font_features(font_features_tabular())
                        .child(typeset(TYPE_NUMERIC, route_line)),
                )
                .into_any_element(),
        )
    }
}
