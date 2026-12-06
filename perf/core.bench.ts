// Core layout, routing, and export benchmarks for flow-core using strobe.
//
// Usage:
//   bunx @hona/strobe bench perf/core.bench.ts --head . --check
//   bunx @hona/strobe bench perf/core.bench.ts --base origin/main --head .
//   bunx @hona/strobe record --bench perf/core.bench.ts#large-layout --head .
import { bench, cli } from "@hona/strobe"

const benchBin =
  process.platform === "win32" ? ".\\target\\perf\\simpul-bench.exe" : "./target/perf/simpul-bench"

export default bench({
  targets: {
    core: cli(undefined, {
      build: "cargo build --locked --profile perf -p simpul-bench",
    }),
  },
  cases: {
    "large-layout": {
      primary: "cpu.work",
      metrics: [
        "run.duration",
        "memory.peak",
        "metric.allocs",
        "metric.alloc_bytes",
        "metric.astar_pops",
      ],
      run: (ctx) =>
        ctx.exec(
          `${benchBin} --workload large --op layout --warmup 2 --iters 20 --strobe-metrics`,
        ),
    },
    "large-vsdx": {
      primary: "cpu.work",
      metrics: ["run.duration", "memory.peak", "metric.allocs", "metric.alloc_bytes"],
      run: (ctx) =>
        ctx.exec(`${benchBin} --workload large --op vsdx --warmup 2 --iters 10 --strobe-metrics`),
    },
    "large-drawio": {
      primary: "cpu.work",
      metrics: ["run.duration", "memory.peak", "metric.allocs", "metric.alloc_bytes"],
      run: (ctx) =>
        ctx.exec(
          `${benchBin} --workload large --op drawio --warmup 2 --iters 15 --strobe-metrics`,
        ),
    },
    "large-pdf": {
      primary: "cpu.work",
      metrics: ["run.duration", "memory.peak", "metric.allocs", "metric.alloc_bytes"],
      run: (ctx) =>
        ctx.exec(`${benchBin} --workload large --op pdf --warmup 2 --iters 15 --strobe-metrics`),
    },
    "large-parse": {
      primary: "cpu.work",
      metrics: ["run.duration", "memory.peak", "metric.allocs", "metric.alloc_bytes"],
      run: (ctx) =>
        ctx.exec(`${benchBin} --workload large --op parse --warmup 2 --iters 15 --strobe-metrics`),
    },
    "large-workbook-vsdx": {
      primary: "cpu.work",
      metrics: ["run.duration", "memory.peak", "metric.allocs", "metric.alloc_bytes"],
      run: (ctx) =>
        ctx.exec(
          `${benchBin} --workload large_workbook --op vsdx --warmup 1 --iters 8 --strobe-metrics`,
        ),
    },
  },
})
