//! Deterministic work counters for layout, A* connector routing, and crossing hop checks.
//!
//! Work counts stay stable across machines and CPU load, letting verification checks catch
//! algorithmic regressions (for example, broken penalty memoization or quadratic blowups)
//! without flaky wall-clock assertions.

use serde::{Deserialize, Serialize};

/// Deterministic work counters collected while routing connectors for one flowchart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteMetrics {
    /// Total connectors routed (excluding missing-endpoint lines).
    pub lines_routed: usize,
    /// Connectors handled by the obstacle-free simple orthogonal fast path (no A*).
    pub fast_path_hits: usize,
    /// Connectors routed through explicit manual `via` bend points (no A*).
    pub manual_via_lines: usize,
    /// Number of A* channel searches invoked.
    pub astar_runs: usize,
    /// Total A* search states popped from the priority queue.
    pub astar_states_popped: usize,
    /// Total A* search states pushed into the priority queue.
    pub astar_states_pushed: usize,
    /// Sum of `nx * ny` visibility-grid cells across all A* runs.
    pub astar_grid_cells_total: usize,
    /// Hits in the per-search static edge-penalty memo tables.
    pub edge_penalty_cache_hits: usize,
    /// Misses computed on demand in the per-search static edge-penalty memo tables.
    pub edge_penalty_cache_misses: usize,
}

/// Deterministic work counters collected while computing connector crossing hops.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HopsMetrics {
    /// Orthogonal segment pairs evaluated for perpendicular crossings.
    pub segments_checked: usize,
    /// Final jump hops emitted after de-duplicating closely spaced crossings.
    pub hops_found: usize,
}

/// Deterministic work summary for a single [`crate::layout_flow_with_metrics`] pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutMetrics {
    pub lanes: usize,
    pub steps: usize,
    pub lines: usize,
    pub route: RouteMetrics,
    pub hops: HopsMetrics,
}
