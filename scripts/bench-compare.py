#!/usr/bin/env python3
"""Paired alternating A/B benchmark runner for two `simpul-bench` binaries.

Runs one discarded warmup pair followed by N alternating pairs (base, head, then
head, base) so background CPU drift affects both sides equally. Reports median,
MAD, paired speedup, win count, exact allocation delta, and routing work delta.

Usage:
  scripts/bench-compare.py --base /path/to/base/simpul-bench --head target/perf/simpul-bench
  scripts/bench-compare.py --base /path/to/base/simpul-bench --head target/perf/simpul-bench \\
      --workload large --pairs 7 --iters 15 --markdown
  scripts/bench-compare.py --base-json before.json --head-json after.json
"""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import statistics
import subprocess
import sys
from typing import Any


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def run_once(binary: pathlib.Path, extra_args: list[str]) -> dict[tuple[str, str], dict[str, Any]]:
    cmd = [str(binary), *extra_args, "--json"]
    proc = subprocess.run(cmd, check=False, capture_output=True, text=True)
    if proc.returncode != 0:
        raise RuntimeError(
            f"command failed ({proc.returncode}): {' '.join(cmd)}\n{proc.stderr.strip()}"
        )
    payload = json.loads(proc.stdout)
    return {(c["workload"], c["op"]): c for c in payload["cases"]}


def mad(values: list[float], med: float) -> float:
    return statistics.median([abs(v - med) for v in values])


def fmt_delta(base: float, head: float) -> str:
    if base == 0:
        return "0.0%" if head == 0 else "+inf"
    pct = ((head - base) / base) * 100.0
    return f"{pct:+.1f}%"


def fmt_int_delta(base: int, head: int) -> str:
    diff = head - base
    if base == 0:
        return f"{diff:+d}"
    pct = (diff / base) * 100.0
    return f"{diff:+d}, {pct:+.1f}%"


def compare_pair_runs(
    base_runs: list[dict[tuple[str, str], dict[str, Any]]],
    head_runs: list[dict[tuple[str, str], dict[str, Any]]],
) -> list[dict[str, Any]]:
    keys = [k for k in base_runs[0] if k in head_runs[0]]
    rows: list[dict[str, Any]] = []
    for key in keys:
        b_ms = [r[key]["p50_ms"] for r in base_runs]
        h_ms = [r[key]["p50_ms"] for r in head_runs]
        paired_pcts = [
            ((h - b) / b) * 100.0 if b > 0 else 0.0 for b, h in zip(b_ms, h_ms)
        ]
        b_med = statistics.median(b_ms)
        h_med = statistics.median(h_ms)
        b_mad = mad(b_ms, b_med)
        h_mad = mad(h_ms, h_med)
        delta_med = statistics.median(paired_pcts)
        head_wins = sum(1 for b, h in zip(b_ms, h_ms) if h < b)

        b_last = base_runs[-1][key]
        h_last = head_runs[-1][key]
        b_work = b_last.get("work")
        h_work = h_last.get("work")

        rows.append(
            {
                "workload": key[0],
                "op": key[1],
                "pairs": len(base_runs),
                "base_p50_ms": b_med,
                "base_mad_ms": b_mad,
                "head_p50_ms": h_med,
                "head_mad_ms": h_mad,
                "paired_delta_pct": delta_med,
                "head_wins": head_wins,
                "base_allocs": b_last["allocs"],
                "head_allocs": h_last["allocs"],
                "base_bytes": b_last["alloc_bytes"],
                "head_bytes": h_last["alloc_bytes"],
                "base_pops": b_work["route"]["astar_states_popped"] if b_work else None,
                "head_pops": h_work["route"]["astar_states_popped"] if h_work else None,
                "base_hop_checks": b_work["hops"]["segments_checked"] if b_work else None,
                "head_hop_checks": h_work["hops"]["segments_checked"] if h_work else None,
            }
        )
    return rows


def print_plain(rows: list[dict[str, Any]]) -> None:
    print(
        f"{'workload':<15} {'op':<7} {'base ms':>10} {'head ms':>10} "
        f"{'delta':>8} {'wins':>6} {'allocs':>18} {'bytes':>18}"
    )
    print("-" * 102)
    for r in rows:
        wins = f"{r['head_wins']}/{r['pairs']}"
        allocs = f"{r['base_allocs']}->{r['head_allocs']}"
        b_kb = r["base_bytes"] / 1024.0
        h_kb = r["head_bytes"] / 1024.0
        bytes_col = f"{b_kb:.0f}->{h_kb:.0f} KiB"
        print(
            f"{r['workload']:<15} {r['op']:<7} "
            f"{r['base_p50_ms']:>7.3f}±{r['base_mad_ms']:<4.2f} "
            f"{r['head_p50_ms']:>7.3f}±{r['head_mad_ms']:<4.2f} "
            f"{r['paired_delta_pct']:>+7.1f}% {wins:>6} {allocs:>18} {bytes_col:>18}"
        )


def print_markdown(rows: list[dict[str, Any]]) -> None:
    print(
        "| Workload | Op | Base p50 (ms) | Head p50 (ms) | Paired Delta | Wins | Allocs | Bytes |"
    )
    print("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    for r in rows:
        alloc_delta = fmt_int_delta(r["base_allocs"], r["head_allocs"])
        byte_delta = fmt_delta(r["base_bytes"], r["head_bytes"])
        print(
            f"| `{r['workload']}` | `{r['op']}` | "
            f"{r['base_p50_ms']:.3f} +/- {r['base_mad_ms']:.3f} | "
            f"{r['head_p50_ms']:.3f} +/- {r['head_mad_ms']:.3f} | "
            f"{r['paired_delta_pct']:+.1f}% | "
            f"{r['head_wins']}/{r['pairs']} | "
            f"{r['head_allocs']} ({alloc_delta}) | "
            f"{r['head_bytes'] / 1024.0:.1f} KiB ({byte_delta}) |"
        )


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Paired alternating A/B runner for two simpul-bench binaries."
    )
    parser.add_argument("--base", type=pathlib.Path, help="Path to baseline simpul-bench binary")
    parser.add_argument("--head", type=pathlib.Path, help="Path to candidate simpul-bench binary")
    parser.add_argument("--base-json", type=pathlib.Path, help="Compare saved --json summary (base)")
    parser.add_argument("--head-json", type=pathlib.Path, help="Compare saved --json summary (head)")
    parser.add_argument("--workload", default="large", help="Workload filter (default: large)")
    parser.add_argument("--op", default="all", help="Operation filter (default: all)")
    parser.add_argument("--corpus", type=pathlib.Path, help="Corpus directory for --workload corpus")
    parser.add_argument("--pairs", type=int, default=5, help="Timed alternating pairs (default: 5)")
    parser.add_argument("--warmup", type=int, default=2, help="Per-invocation warmup iters (default: 2)")
    parser.add_argument("--iters", type=int, default=15, help="Per-invocation timed iters (default: 15)")
    parser.add_argument("--allow-same-binary", action="store_true", help="Allow A/A run with identical hash")
    parser.add_argument("--markdown", action="store_true", help="Print PR-ready Markdown table")
    parser.add_argument("--json", action="store_true", help="Print JSON comparison report")
    args = parser.parse_args()

    if args.base_json and args.head_json:
        b_data = json.loads(args.base_json.read_text())
        h_data = json.loads(args.head_json.read_text())
        base_runs = [{(c["workload"], c["op"]): c for c in b_data["cases"]}]
        head_runs = [{(c["workload"], c["op"]): c for c in h_data["cases"]}]
    else:
        if not args.base or not args.head:
            parser.error("provide either --base and --head binaries, or --base-json and --head-json")
        if args.pairs < 1:
            parser.error("--pairs must be at least 1")
        base_hash = sha256_file(args.base)
        head_hash = sha256_file(args.head)
        if base_hash == head_hash and not args.allow_same_binary:
            print(
                f"WARN: base and head have identical SHA-256 ({base_hash[:12]}); "
                "pass --allow-same-binary for an A/A sanity check.",
                file=sys.stderr,
            )

        extra = [
            "--workload",
            args.workload,
            "--op",
            args.op,
            "--warmup",
            str(args.warmup),
            "--iters",
            str(args.iters),
        ]
        if args.corpus:
            extra.extend(["--corpus", str(args.corpus)])

        # Discarded warmup pair.
        run_once(args.base, extra)
        run_once(args.head, extra)

        base_runs = []
        head_runs = []
        for pair_idx in range(args.pairs):
            if pair_idx % 2 == 0:
                b = run_once(args.base, extra)
                h = run_once(args.head, extra)
            else:
                h = run_once(args.head, extra)
                b = run_once(args.base, extra)
            base_runs.append(b)
            head_runs.append(h)

    rows = compare_pair_runs(base_runs, head_runs)
    if args.json:
        print(json.dumps({"rows": rows}, indent=2))
    elif args.markdown:
        print_markdown(rows)
    else:
        print_plain(rows)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
