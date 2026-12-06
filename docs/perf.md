# Performance Verification and Benchmarking

Simpul measures performance with deterministic work counters, heap allocation counters, paired A/B comparisons, and lightweight desktop telemetry.
Keep `crates/` and `apps/` free of `unsafe` code and automated test modules.
All allocation-counting benchmark code lives in `tools/bench` (`simpul-bench`).

## 1. Deterministic work budgets

`flow-core` exposes `layout_flow_with_metrics` and `line_hops_with_metrics` to record machine-independent work counters.
These counters track routed lines, fast-path hits, A* runs, A* states popped, edge-penalty cache hits, and crossing-hop segment checks.
`verify_core` enforces upper bounds on `sample_flow` and `large_sample_flow` during every `./scripts/guardrails.sh` run.

```bash
cargo run -p flow-core --example verify_core
```

## 2. Core benchmark CLI and allocation counter (`simpul-bench`)

`tools/bench` installs a thread-local counting allocator to report timing percentiles, exact heap allocation counts, requested bytes, and routing work counters.
Use the `perf` Cargo profile (`release-quick` with line tables) for realistic timings and symbolicated CPU profiles.

```bash
# Run all built-in workloads with the optimized perf profile.
cargo run --profile perf -p simpul-bench -- --workload large --iters 15

# Save raw per-iteration JSONL samples for before/after inspection.
cargo run --profile perf -p simpul-bench -- --workload large --jsonl /tmp/after.jsonl

# Benchmark a local corpus directory of .vsdx, .drawio, and .json workbooks.
cargo run --profile perf -p simpul-bench -- --workload corpus --corpus data/reference --iters 5
```

## 3. Paired A/B comparisons

Use `scripts/bench-compare.py` for zero-dependency alternating paired comparisons between two `simpul-bench` binaries.
Build the baseline binary into a separate directory first, then build the candidate binary and alternate them.

```bash
# Save a baseline binary from another worktree or commit.
cp target/perf/simpul-bench /tmp/simpul-bench-base

# Build the candidate and run 7 alternating pairs (Markdown table for a PR).
cargo build --profile perf -p simpul-bench
python3 scripts/bench-compare.py \
  --base /tmp/simpul-bench-base \
  --head target/perf/simpul-bench \
  --workload large \
  --pairs 7 \
  --markdown
```

You can also use `strobe` (`@hona/strobe`) with `strobe.json`, `perf/core.bench.ts`, and `perf/launch.bench.ts` to run isolated A/B comparisons and collect CPU hotspot stacks.

```bash
# Check that core and launch benchmarks run once cleanly.
bunx @hona/strobe bench perf/core.bench.ts --head . --check
bunx @hona/strobe bench perf/launch.bench.ts --head . --check

# Compare current checkout against origin/main with confidence intervals.
bunx @hona/strobe bench perf/core.bench.ts --base origin/main --head .
bunx @hona/strobe bench perf/launch.bench.ts --base origin/main --head .

# Record CPU stacks for a specific workload and inspect hotspots.
bunx @hona/strobe record --bench perf/core.bench.ts#large-layout --head .
```

## 4. Desktop launch marks and live Performance HUD

The `simpul` desktop binary supports two lightweight flags that add zero steady-state allocations.

- `--launch-marks` prints microsecond startup milestones on stdout (`simpul-launch main.entered`, `simpul-launch window.created`, and `simpul-launch frame.first.painted`).
- `--perf` opens the bottom-left Performance HUD showing recent paint latency (last, p50, p95), layout duration, `LayoutCache` hit rate, and routing work counts.
- You can also toggle the HUD while the app is running from the **View > Toggle Performance HUD** menu item or the Command Palette (`Ctrl+K` / `Cmd+K`).

```bash
cargo run -p simpul-desktop -- --sample --launch-marks --perf
```
