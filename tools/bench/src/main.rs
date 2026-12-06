//! Deterministic benchmark and allocation-counting CLI for `flow-core`.
//!
//! Usage:
//!   cargo run --profile perf -p simpul-bench -- [options]
//!
//! Options:
//!   `--workload <all|sample|large|large_workbook|corpus>` (default: `all`)
//!   `--op <all|layout|hops|vsdx|drawio|pdf|parse>`        (default: `all`)
//!   `--corpus <dir>`                                      directory of `.vsdx`/`.drawio`/`.json` files
//!   `--warmup <N>`                                        discarded warmup iterations (default: `2`)
//!   `--iters <N>`                                         timed iterations (default: `15`)
//!   `--json`                                              emit machine-readable summary JSON
//!   `--jsonl <path>`                                      append per-iteration JSONL samples
//!   `--strobe-metrics`                                    emit `strobe:metric` lines for strobe CLI benches

mod alloc_counter;

use std::fs::{self, File};
use std::hint::black_box;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use flow_core::{
    Flow, LayoutMetrics, Workbook, large_sample_flow, large_sample_workbook,
    layout_flow_with_metrics, line_hops_with_metrics, load_workbook_bytes, sample_flow,
    write_drawio, write_pdf, write_vsdx, write_workbook_drawio, write_workbook_pdf,
    write_workbook_vsdx,
};
use serde::Serialize;

#[global_allocator]
static ALLOCATOR: alloc_counter::CountingAlloc = alloc_counter::CountingAlloc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkloadFilter {
    All,
    Sample,
    Large,
    LargeWorkbook,
    Corpus,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpFilter {
    All,
    Layout,
    Hops,
    Vsdx,
    Drawio,
    Pdf,
    Parse,
}

struct Cli {
    workload: WorkloadFilter,
    op: OpFilter,
    corpus_dir: Option<PathBuf>,
    warmup: usize,
    iters: usize,
    json: bool,
    strobe_metrics: bool,
    jsonl_path: Option<PathBuf>,
}

#[derive(Serialize)]
struct IterRow<'a> {
    workload: &'a str,
    op: &'a str,
    iter: usize,
    ms: f64,
    allocs: u64,
    alloc_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    work: Option<LayoutMetrics>,
}

#[derive(Serialize)]
struct CaseSummary {
    workload: String,
    op: String,
    iters: usize,
    p50_ms: f64,
    p95_ms: f64,
    min_ms: f64,
    max_ms: f64,
    mad_ms: f64,
    allocs: u64,
    alloc_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    work: Option<LayoutMetrics>,
}

#[derive(Serialize)]
struct BenchReport {
    cases: Vec<CaseSummary>,
}

fn parse_cli() -> Result<Cli, String> {
    let mut cli = Cli {
        workload: WorkloadFilter::All,
        op: OpFilter::All,
        corpus_dir: None,
        warmup: 2,
        iters: 15,
        json: false,
        strobe_metrics: false,
        jsonl_path: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--workload" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "missing value after --workload".to_owned())?;
                cli.workload = match raw.as_str() {
                    "all" => WorkloadFilter::All,
                    "sample" => WorkloadFilter::Sample,
                    "large" => WorkloadFilter::Large,
                    "large_workbook" => WorkloadFilter::LargeWorkbook,
                    "corpus" => WorkloadFilter::Corpus,
                    other => return Err(format!("unknown --workload `{other}`")),
                };
            }
            "--op" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "missing value after --op".to_owned())?;
                cli.op = match raw.as_str() {
                    "all" => OpFilter::All,
                    "layout" => OpFilter::Layout,
                    "hops" => OpFilter::Hops,
                    "vsdx" => OpFilter::Vsdx,
                    "drawio" => OpFilter::Drawio,
                    "pdf" => OpFilter::Pdf,
                    "parse" => OpFilter::Parse,
                    other => return Err(format!("unknown --op `{other}`")),
                };
            }
            "--corpus" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "missing directory after --corpus".to_owned())?;
                cli.corpus_dir = Some(PathBuf::from(raw));
            }
            "--warmup" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "missing integer after --warmup".to_owned())?;
                cli.warmup = raw
                    .parse()
                    .map_err(|e| format!("invalid --warmup `{raw}`: {e}"))?;
            }
            "--iters" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "missing integer after --iters".to_owned())?;
                cli.iters = raw
                    .parse()
                    .map_err(|e| format!("invalid --iters `{raw}`: {e}"))?;
                if cli.iters == 0 {
                    return Err("--iters must be at least 1".to_owned());
                }
            }
            "--json" => cli.json = true,
            "--strobe-metrics" => cli.strobe_metrics = true,
            "--jsonl" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "missing path after --jsonl".to_owned())?;
                cli.jsonl_path = Some(PathBuf::from(raw));
            }
            "-h" | "--help" => {
                println!(
                    "Usage: simpul-bench [--workload all|sample|large|large_workbook|corpus] \
                     [--op all|layout|hops|vsdx|drawio|pdf|parse] [--corpus DIR] \
                     [--warmup N] [--iters N] [--json] [--jsonl FILE]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    if cli.workload == WorkloadFilter::Corpus && cli.corpus_dir.is_none() {
        return Err("--workload corpus requires --corpus <dir>".to_owned());
    }
    Ok(cli)
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn median_u64(values: &mut [u64]) -> u64 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    values[values.len() / 2]
}

fn run_case<F>(
    workload: &str,
    op: &str,
    warmup: usize,
    iters: usize,
    jsonl: &mut Option<BufWriter<File>>,
    mut f: F,
) -> Result<CaseSummary, String>
where
    F: FnMut() -> Result<Option<LayoutMetrics>, String>,
{
    for _ in 0..warmup {
        let _ = black_box(f()?);
    }

    let mut times_ms = Vec::with_capacity(iters);
    let mut alloc_counts = Vec::with_capacity(iters);
    let mut alloc_bytes_list = Vec::with_capacity(iters);
    let mut last_work: Option<LayoutMetrics> = None;

    for iter in 0..iters {
        let start = Instant::now();
        let (work_res, allocs, bytes) = alloc_counter::measure(&mut f);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let work = work_res?;
        last_work = work;
        times_ms.push(ms);
        alloc_counts.push(allocs);
        alloc_bytes_list.push(bytes);

        if let Some(writer) = jsonl.as_mut() {
            let row = IterRow {
                workload,
                op,
                iter,
                ms,
                allocs,
                alloc_bytes: bytes,
                work,
            };
            let line = serde_json::to_string(&row).map_err(|e| format!("json error: {e}"))?;
            writeln!(writer, "{line}").map_err(|e| format!("jsonl write error: {e}"))?;
        }
    }

    times_ms.sort_by(f64::total_cmp);
    let p50 = percentile(&times_ms, 0.50);
    let p95 = percentile(&times_ms, 0.95);
    let min = times_ms.first().copied().unwrap_or(0.0);
    let max = times_ms.last().copied().unwrap_or(0.0);
    let mut devs: Vec<f64> = times_ms.iter().map(|&t| (t - p50).abs()).collect();
    devs.sort_by(f64::total_cmp);
    let mad = percentile(&devs, 0.50);

    Ok(CaseSummary {
        workload: workload.to_owned(),
        op: op.to_owned(),
        iters,
        p50_ms: p50,
        p95_ms: p95,
        min_ms: min,
        max_ms: max,
        mad_ms: mad,
        allocs: median_u64(&mut alloc_counts),
        alloc_bytes: median_u64(&mut alloc_bytes_list),
        work: last_work,
    })
}

fn want_op(filter: OpFilter, candidate: OpFilter) -> bool {
    filter == OpFilter::All || filter == candidate
}

fn bench_single_flow(
    name: &str,
    flow: &Flow,
    cli: &Cli,
    jsonl: &mut Option<BufWriter<File>>,
    out: &mut Vec<CaseSummary>,
) -> Result<(), String> {
    if want_op(cli.op, OpFilter::Layout) {
        out.push(run_case(
            name,
            "layout",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let (layout, metrics) = layout_flow_with_metrics(flow);
                black_box(layout);
                Ok(Some(metrics))
            },
        )?);
    }

    if want_op(cli.op, OpFilter::Hops) {
        let (layout, base_metrics) = layout_flow_with_metrics(flow);
        out.push(run_case(
            name,
            "hops",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let (hops, hops_metrics) = line_hops_with_metrics(&layout.line_paths);
                black_box(hops);
                let mut m = base_metrics;
                m.hops = hops_metrics;
                Ok(Some(m))
            },
        )?);
    }

    if want_op(cli.op, OpFilter::Vsdx) {
        out.push(run_case(
            name,
            "vsdx",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let bytes = write_vsdx(flow).map_err(|e| format!("write_vsdx: {e}"))?;
                black_box(bytes);
                Ok(None)
            },
        )?);
    }

    if want_op(cli.op, OpFilter::Drawio) {
        out.push(run_case(
            name,
            "drawio",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let xml = write_drawio(flow);
                black_box(xml);
                Ok(None)
            },
        )?);
    }

    if want_op(cli.op, OpFilter::Pdf) {
        out.push(run_case(name, "pdf", cli.warmup, cli.iters, jsonl, || {
            let bytes = write_pdf(flow).map_err(|e| format!("write_pdf: {e}"))?;
            black_box(bytes);
            Ok(None)
        })?);
    }

    if want_op(cli.op, OpFilter::Parse) {
        let vsdx_bytes = write_vsdx(flow).map_err(|e| format!("seed write_vsdx: {e}"))?;
        out.push(run_case(
            name,
            "parse",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let wb = load_workbook_bytes(&vsdx_bytes)
                    .map_err(|e| format!("load_workbook_bytes: {e}"))?;
                black_box(wb);
                Ok(None)
            },
        )?);
    }

    Ok(())
}

fn bench_workbook(
    name: &str,
    wb: &Workbook,
    cli: &Cli,
    jsonl: &mut Option<BufWriter<File>>,
    out: &mut Vec<CaseSummary>,
) -> Result<(), String> {
    if want_op(cli.op, OpFilter::Layout) {
        out.push(run_case(
            name,
            "layout",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let mut combined = LayoutMetrics::default();
                for sheet in &wb.sheets {
                    let (layout, m) = layout_flow_with_metrics(&sheet.flow);
                    let (hops, hm) = line_hops_with_metrics(&layout.line_paths);
                    black_box((layout, hops));
                    combined.lanes += m.lanes;
                    combined.steps += m.steps;
                    combined.lines += m.lines;
                    combined.route.lines_routed += m.route.lines_routed;
                    combined.route.fast_path_hits += m.route.fast_path_hits;
                    combined.route.manual_via_lines += m.route.manual_via_lines;
                    combined.route.astar_runs += m.route.astar_runs;
                    combined.route.astar_states_popped += m.route.astar_states_popped;
                    combined.route.astar_states_pushed += m.route.astar_states_pushed;
                    combined.route.astar_grid_cells_total += m.route.astar_grid_cells_total;
                    combined.route.edge_penalty_cache_hits += m.route.edge_penalty_cache_hits;
                    combined.route.edge_penalty_cache_misses += m.route.edge_penalty_cache_misses;
                    combined.hops.segments_checked += hm.segments_checked;
                    combined.hops.hops_found += hm.hops_found;
                }
                Ok(Some(combined))
            },
        )?);
    }

    if want_op(cli.op, OpFilter::Vsdx) {
        out.push(run_case(
            name,
            "vsdx",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let bytes =
                    write_workbook_vsdx(wb).map_err(|e| format!("write_workbook_vsdx: {e}"))?;
                black_box(bytes);
                Ok(None)
            },
        )?);
    }

    if want_op(cli.op, OpFilter::Drawio) {
        out.push(run_case(
            name,
            "drawio",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let xml = write_workbook_drawio(wb);
                black_box(xml);
                Ok(None)
            },
        )?);
    }

    if want_op(cli.op, OpFilter::Pdf) {
        out.push(run_case(name, "pdf", cli.warmup, cli.iters, jsonl, || {
            let bytes = write_workbook_pdf(wb).map_err(|e| format!("write_workbook_pdf: {e}"))?;
            black_box(bytes);
            Ok(None)
        })?);
    }

    if want_op(cli.op, OpFilter::Parse) {
        let vsdx_bytes =
            write_workbook_vsdx(wb).map_err(|e| format!("seed write_workbook_vsdx: {e}"))?;
        out.push(run_case(
            name,
            "parse",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let loaded = load_workbook_bytes(&vsdx_bytes)
                    .map_err(|e| format!("load_workbook_bytes: {e}"))?;
                black_box(loaded);
                Ok(None)
            },
        )?);
    }

    Ok(())
}

fn collect_diagram_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry error: {e}"))?;
        let path = entry.path();
        if path.is_dir() {
            collect_diagram_files(&path, out)?;
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                ext.eq_ignore_ascii_case("vsdx")
                    || ext.eq_ignore_ascii_case("drawio")
                    || ext.eq_ignore_ascii_case("json")
            })
        {
            out.push(path);
        }
    }
    Ok(())
}

fn bench_corpus(
    dir: &Path,
    cli: &Cli,
    jsonl: &mut Option<BufWriter<File>>,
    out: &mut Vec<CaseSummary>,
) -> Result<(), String> {
    let mut files = Vec::new();
    collect_diagram_files(dir, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!("no .vsdx/.drawio/.json files in {}", dir.display()));
    }

    let mut loaded: Vec<(PathBuf, Vec<u8>, Workbook)> = Vec::with_capacity(files.len());
    for path in files {
        let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let wb =
            load_workbook_bytes(&bytes).map_err(|e| format!("load {}: {e}", path.display()))?;
        loaded.push((path, bytes, wb));
    }

    if want_op(cli.op, OpFilter::Layout) {
        out.push(run_case(
            "corpus",
            "layout",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                let mut combined = LayoutMetrics::default();
                for (_, _, wb) in &loaded {
                    for sheet in &wb.sheets {
                        let (layout, m) = layout_flow_with_metrics(&sheet.flow);
                        let (hops, hm) = line_hops_with_metrics(&layout.line_paths);
                        black_box((layout, hops));
                        combined.lanes += m.lanes;
                        combined.steps += m.steps;
                        combined.lines += m.lines;
                        combined.route.lines_routed += m.route.lines_routed;
                        combined.route.fast_path_hits += m.route.fast_path_hits;
                        combined.route.manual_via_lines += m.route.manual_via_lines;
                        combined.route.astar_runs += m.route.astar_runs;
                        combined.route.astar_states_popped += m.route.astar_states_popped;
                        combined.route.astar_states_pushed += m.route.astar_states_pushed;
                        combined.route.astar_grid_cells_total += m.route.astar_grid_cells_total;
                        combined.route.edge_penalty_cache_hits += m.route.edge_penalty_cache_hits;
                        combined.route.edge_penalty_cache_misses +=
                            m.route.edge_penalty_cache_misses;
                        combined.hops.segments_checked += hm.segments_checked;
                        combined.hops.hops_found += hm.hops_found;
                    }
                }
                Ok(Some(combined))
            },
        )?);
    }

    if want_op(cli.op, OpFilter::Parse) {
        out.push(run_case(
            "corpus",
            "parse",
            cli.warmup,
            cli.iters,
            jsonl,
            || {
                for (path, bytes, _) in &loaded {
                    let wb = load_workbook_bytes(bytes)
                        .map_err(|e| format!("parse {}: {e}", path.display()))?;
                    black_box(wb);
                }
                Ok(None)
            },
        )?);
    }

    Ok(())
}

fn print_table(cases: &[CaseSummary]) {
    println!(
        "{:<16} {:<8} {:>8} {:>8} {:>8} {:>8} {:>9} {:>10}  work",
        "workload", "op", "p50 ms", "p95 ms", "mad ms", "min ms", "allocs", "bytes"
    );
    println!("{}", "-".repeat(100));
    for c in cases {
        let work_col = match c.work {
            Some(w) if w.route.astar_runs > 0 || w.hops.segments_checked > 0 => format!(
                "fast={}/{} astar={} pops={} hop_chk={}",
                w.route.fast_path_hits,
                w.route.lines_routed,
                w.route.astar_runs,
                w.route.astar_states_popped,
                w.hops.segments_checked
            ),
            Some(w) => format!(
                "lines={} fast={}",
                w.route.lines_routed, w.route.fast_path_hits
            ),
            None => "-".to_owned(),
        };
        println!(
            "{:<16} {:<8} {:>8.3} {:>8.3} {:>8.3} {:>8.3} {:>9} {:>10}  {work_col}",
            c.workload, c.op, c.p50_ms, c.p95_ms, c.mad_ms, c.min_ms, c.allocs, c.alloc_bytes
        );
    }
}

fn run() -> Result<(), String> {
    let cli = parse_cli()?;
    let mut jsonl = match &cli.jsonl_path {
        Some(path) => {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
            }
            let file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
            Some(BufWriter::new(file))
        }
        None => None,
    };

    let mut cases = Vec::new();
    match cli.workload {
        WorkloadFilter::All => {
            bench_single_flow("sample", &sample_flow(), &cli, &mut jsonl, &mut cases)?;
            bench_single_flow("large", &large_sample_flow(), &cli, &mut jsonl, &mut cases)?;
            bench_workbook(
                "large_workbook",
                &large_sample_workbook(),
                &cli,
                &mut jsonl,
                &mut cases,
            )?;
            if let Some(dir) = cli.corpus_dir.as_deref() {
                bench_corpus(dir, &cli, &mut jsonl, &mut cases)?;
            }
        }
        WorkloadFilter::Sample => {
            bench_single_flow("sample", &sample_flow(), &cli, &mut jsonl, &mut cases)?;
        }
        WorkloadFilter::Large => {
            bench_single_flow("large", &large_sample_flow(), &cli, &mut jsonl, &mut cases)?;
        }
        WorkloadFilter::LargeWorkbook => {
            bench_workbook(
                "large_workbook",
                &large_sample_workbook(),
                &cli,
                &mut jsonl,
                &mut cases,
            )?;
        }
        WorkloadFilter::Corpus => {
            if let Some(dir) = cli.corpus_dir.as_deref() {
                bench_corpus(dir, &cli, &mut jsonl, &mut cases)?;
            }
        }
    }

    if let Some(writer) = jsonl.as_mut() {
        writer
            .flush()
            .map_err(|e| format!("jsonl flush error: {e}"))?;
    }

    if cli.json {
        let report = BenchReport { cases };
        let text = serde_json::to_string_pretty(&report).map_err(|e| format!("json error: {e}"))?;
        println!("{text}");
    } else if cli.strobe_metrics {
        for c in &cases {
            println!("strobe:metric allocs={} lower", c.allocs);
            println!("strobe:metric alloc_bytes={} lower", c.alloc_bytes);
            if let Some(work) = c.work {
                println!(
                    "strobe:metric astar_pops={} lower",
                    work.route.astar_states_popped
                );
                println!(
                    "strobe:metric hop_checks={} lower",
                    work.hops.segments_checked
                );
            }
        }
    } else {
        print_table(&cases);
    }

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("simpul-bench: {err}");
            ExitCode::FAILURE
        }
    }
}
