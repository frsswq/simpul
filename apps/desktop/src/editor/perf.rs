//! Lightweight per-window performance diagnostics: fixed-size frame paint ring buffer,
//! layout-cache hit/miss and work counters, launch milestone marks, and opt-in HUD overlay.

use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::Instant;

use flow_core::LayoutMetrics;
use rune::{Cursor, El, col, el, row};
use simpul_kernel::Slot;

use super::FlowchartEditor;
use crate::theme::{
    BORDER, CARD, FOREGROUND, HOVER, MUTED_FOREGROUND, RADIUS_SM, SPACE_1, SPACE_1_5, SPACE_2,
    SPACE_2_5, STATUS_BAR_HEIGHT, TYPE_LABEL, TYPE_NUMERIC, WEIGHT_SEMIBOLD, rgb, shadow_popover,
    typeset, typeset_with,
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

/// Shared per-window handle stored in [`PERF_SLOT`].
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

    fn snapshot(&self) -> PerfSnapshot {
        let guard = self.inner.borrow();
        let (p50_ms, p95_ms) = guard.paint_percentiles();
        let total = guard.layout_hits + guard.layout_misses;
        let hit_rate = if total == 0 {
            100.0
        } else {
            (guard.layout_hits as f64 / total as f64) * 100.0
        };
        PerfSnapshot {
            last_paint_ms: guard.last_paint_ms,
            p50_ms,
            p95_ms,
            frames_painted: guard.frames_painted,
            last_layout_ms: guard.last_layout_ms,
            max_layout_ms: guard.max_layout_ms,
            hit_rate,
            layout_hits: guard.layout_hits,
            layout_misses: guard.layout_misses,
            metrics: guard.last_metrics,
        }
    }
}

struct PerfSnapshot {
    last_paint_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    frames_painted: u64,
    last_layout_ms: f64,
    max_layout_ms: f64,
    hit_rate: f64,
    layout_hits: u64,
    layout_misses: u64,
    metrics: LayoutMetrics,
}

pub(in crate::editor) static PERF_SLOT: Slot<PerfMonitorHandle> = Slot::new();

impl FlowchartEditor {
    pub(super) fn perf_handle(&self) -> Option<PerfMonitorHandle> {
        self.slots.get(&PERF_SLOT).cloned()
    }

    pub(super) fn toggle_perf_hud(&mut self) {
        let visible = self.perf_handle().is_some_and(|h| h.toggle_visible());
        self.set_status(
            if visible {
                "Performance HUD shown."
            } else {
                "Performance HUD hidden."
            },
            false,
        );
    }

    pub(super) fn render_perf_hud(&self) -> Option<El> {
        let handle = self.perf_handle()?;
        if !handle.is_visible() {
            return None;
        }
        let snap = handle.snapshot();
        let m = snap.metrics;
        let hud_row = |label: &str, value: String| {
            row()
                .w_full()
                .justify_between()
                .gap(SPACE_2)
                .child(typeset(TYPE_LABEL, label))
                .child(typeset_with(TYPE_NUMERIC, 500.0, FOREGROUND, value))
        };
        let close_btn = el()
            .key("perf-hud-close")
            .px(SPACE_1)
            .radius(RADIUS_SM)
            .hover(rgb(HOVER))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut FlowchartEditor| s.toggle_perf_hud())
            .child(typeset_with(TYPE_LABEL, 600.0, MUTED_FOREGROUND, "x"));

        Some(
            col()
                .key("perf-hud")
                .absolute(
                    58.0,
                    (self.window_size.1 - STATUS_BAR_HEIGHT - 178.0).max(90.0),
                )
                .w(244.0)
                .px(SPACE_2_5)
                .py(SPACE_2)
                .gap(SPACE_1)
                .radius(RADIUS_SM)
                .fill(rgb(CARD))
                .border(1.0, rgb(BORDER))
                .box_shadow(shadow_popover())
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .pb(SPACE_1)
                        .child(typeset_with(
                            TYPE_LABEL,
                            WEIGHT_SEMIBOLD,
                            FOREGROUND,
                            "Performance HUD",
                        ))
                        .child(close_btn),
                )
                .child(hud_row(
                    "Paint last / p50 / p95",
                    format!(
                        "{:.2} / {:.2} / {:.2} ms",
                        snap.last_paint_ms, snap.p50_ms, snap.p95_ms
                    ),
                ))
                .child(hud_row(
                    "Frames painted",
                    format!("{}", snap.frames_painted),
                ))
                .child(hud_row(
                    "Layout last / max",
                    format!("{:.2} / {:.2} ms", snap.last_layout_ms, snap.max_layout_ms),
                ))
                .child(hud_row(
                    "Cache hit rate",
                    format!(
                        "{:.0}% ({}/{})",
                        snap.hit_rate,
                        snap.layout_hits,
                        snap.layout_hits + snap.layout_misses
                    ),
                ))
                .child(hud_row(
                    "Routes (fast / A*)",
                    format!(
                        "{} / {} ({} pops)",
                        m.route.fast_path_hits, m.route.astar_runs, m.route.astar_states_popped
                    ),
                ))
                .child(hud_row(
                    "Crossings / checks",
                    format!("{} / {}", m.hops.hops_found, m.hops.segments_checked),
                ))
                .gap(SPACE_1_5),
        )
    }
}
