//! Deterministic algorithmic work-budget checks for `flow-core` routing and crossing hops.
//!
//! Unlike wall-clock timers, these operation counts are machine-independent and catch
//! accidental quadratic/exponential regressions or broken memoization immediately.

use flow_core::{
    Flow, LayoutMetrics, large_sample_flow, layout_flow_with_metrics, line_hops_with_metrics,
    sample_flow,
};

use crate::check;

struct WorkBudget {
    name: &'static str,
    max_astar_states_popped: usize,
    max_hop_segments_checked: usize,
}

fn check_flow_budget(flow: &Flow, budget: &WorkBudget) -> Result<LayoutMetrics, String> {
    let (layout, mut metrics) = layout_flow_with_metrics(flow);
    let (_hops, hops_metrics) = line_hops_with_metrics(&layout.line_paths);
    metrics.hops = hops_metrics;

    check(
        metrics.route.lines_routed == flow.lines.len(),
        format!(
            "{}: expected {} routed lines, recorded {}",
            budget.name,
            flow.lines.len(),
            metrics.route.lines_routed
        ),
    )?;
    check(
        metrics.route.fast_path_hits + metrics.route.manual_via_lines + metrics.route.astar_runs
            <= metrics.route.lines_routed,
        format!(
            "{}: route accounting overflow: {:?}",
            budget.name, metrics.route
        ),
    )?;
    check(
        metrics.route.astar_states_popped <= budget.max_astar_states_popped,
        format!(
            "{}: A* states popped {} exceeded budget {}",
            budget.name, metrics.route.astar_states_popped, budget.max_astar_states_popped
        ),
    )?;
    check(
        metrics.hops.segments_checked <= budget.max_hop_segments_checked,
        format!(
            "{}: hop segment checks {} exceeded budget {}",
            budget.name, metrics.hops.segments_checked, budget.max_hop_segments_checked
        ),
    )?;
    if metrics.route.astar_runs > 0 && metrics.route.astar_states_popped > 64 {
        let total_lookups =
            metrics.route.edge_penalty_cache_hits + metrics.route.edge_penalty_cache_misses;
        check(
            metrics.route.edge_penalty_cache_hits * 2 >= total_lookups,
            format!(
                "{}: edge penalty memo hit rate dropped below 50% ({}/{})",
                budget.name, metrics.route.edge_penalty_cache_hits, total_lookups
            ),
        )?;
    }

    println!(
        "  [work] {}: lines={} fast={} astar={} pops={} cache_hits={}/{} hop_checks={} hops={}",
        budget.name,
        metrics.route.lines_routed,
        metrics.route.fast_path_hits,
        metrics.route.astar_runs,
        metrics.route.astar_states_popped,
        metrics.route.edge_penalty_cache_hits,
        metrics.route.edge_penalty_cache_hits + metrics.route.edge_penalty_cache_misses,
        metrics.hops.segments_checked,
        metrics.hops.hops_found,
    );
    Ok(metrics)
}

pub(crate) fn verify_work_budgets() -> Result<(), String> {
    let _ = check_flow_budget(
        &sample_flow(),
        &WorkBudget {
            name: "sample",
            max_astar_states_popped: 100,
            max_hop_segments_checked: 200,
        },
    )?;
    let _ = check_flow_budget(
        &large_sample_flow(),
        &WorkBudget {
            name: "large",
            max_astar_states_popped: 25_000,
            max_hop_segments_checked: 4_000,
        },
    )?;
    Ok(())
}
