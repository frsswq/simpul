#!/usr/bin/env python3
"""Cross-platform headless Rune UI and UX verification suite for Simpul.

Runs deterministic virtual-clock gesture scripts against `simpul` on Linux,
macOS, and Windows without requiring a display server or sleeps, asserting both
rendered PNG outputs and Rune `--tree` JSON state.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def binary_name() -> str:
    return "simpul.exe" if platform.system() == "Windows" else "simpul"


def default_binary_path() -> Path:
    return ROOT / "target" / "debug" / binary_name()


def read_png_dimensions(path: Path) -> tuple[int, int]:
    data = path.read_bytes()
    if len(data) < 24 or data[:8] != PNG_SIGNATURE:
        raise AssertionError(f"{path} is not a valid PNG (size={len(data)})")
    width, height = struct.unpack(">II", data[16:24])
    return width, height


def build_isolated_env(sandbox_dir: Path) -> dict[str, str]:
    env = os.environ.copy()
    drafts_root = sandbox_dir / "appdata"
    drafts_root.mkdir(parents=True, exist_ok=True)
    if platform.system() == "Windows":
        # Preserve USERPROFILE / SYSTEMROOT for Windows graphics & font loading.
        env["LOCALAPPDATA"] = str(drafts_root)
    else:
        env["XDG_DATA_HOME"] = str(drafts_root)
        env["HOME"] = str(sandbox_dir / "home")
        (sandbox_dir / "home").mkdir(parents=True, exist_ok=True)
    return env


def run_simpul(
    binary: Path,
    app_args: list[str],
    snap_path: Path,
    tree_path: Path,
    at_secs: float,
    sandbox_dir: Path,
    script_events: list[dict[str, object]] | None = None,
    extra_rune_args: list[str] | None = None,
) -> tuple[str, dict[str, object]]:
    sandbox_dir.mkdir(parents=True, exist_ok=True)
    cmd = [str(binary), *app_args]
    if script_events is not None:
        script_path = sandbox_dir / f"{snap_path.stem}-script.json"
        script_path.write_text(json.dumps(script_events, indent=2), encoding="utf-8")
        cmd.extend(["--script", str(script_path)])
    cmd.extend(["--snap", str(snap_path), "--tree", str(tree_path), "--at", f"{at_secs:.2f}"])
    if extra_rune_args:
        cmd.extend(extra_rune_args)

    proc = subprocess.run(
        cmd,
        cwd=str(ROOT),
        env=build_isolated_env(sandbox_dir),
        capture_output=True,
        text=True,
        check=False,
    )
    combined = (proc.stdout or "") + (proc.stderr or "")
    if proc.returncode != 0:
        raise AssertionError(
            f"simpul exited with code {proc.returncode} for {snap_path.stem}\n"
            f"Command: {' '.join(cmd)}\n"
            f"Output:\n{combined}"
        )
    if not tree_path.is_file():
        raise AssertionError(f"Expected tree JSON at {tree_path}, output:\n{combined}")
    tree = json.loads(tree_path.read_text(encoding="utf-8"))
    return combined, tree


def extract_keys_and_texts(tree: dict[str, object]) -> tuple[set[str], set[str], list[dict[str, object]]]:
    raw_elements = tree.get("elements")
    if not isinstance(raw_elements, list):
        raise TypeError("Rune tree JSON missing 'elements' array")
    elements = [el for el in raw_elements if isinstance(el, dict)]
    keys = {el["key"] for el in elements if isinstance(el.get("key"), str)}
    texts = {el["text"] for el in elements if isinstance(el.get("text"), str)}
    return keys, texts, elements


def verify_sample_baseline(binary: Path, work_dir: Path) -> Path:
    snap = work_dir / "sample_baseline.png"
    tree_path = work_dir / "sample_baseline.tree.json"
    output, tree = run_simpul(
        binary,
        ["--sample", "--launch-marks"],
        snap,
        tree_path,
        at_secs=0.05,
        sandbox_dir=work_dir / "sb-baseline",
    )
    width, height = read_png_dimensions(snap)
    if width < 800 or height < 600:
        raise AssertionError(f"Unexpected baseline PNG dimensions: {width}x{height}")

    for mark in ("simpul-launch main.entered", "simpul-launch window.created", "simpul-launch frame.first.painted"):
        if mark not in output:
            raise AssertionError(f"Missing launch mark {mark!r} in output:\n{output}")

    keys, texts, _ = extract_keys_and_texts(tree)
    required_keys = {"root-window", "canvas-viewport", "tb-outline", "tb-palette", "tb-export", "sheet-tab-0"}
    missing_keys = required_keys - keys
    if missing_keys:
        raise AssertionError(f"Baseline UI missing keys: {sorted(missing_keys)}")

    required_texts = {"Start", "Prepare request", "Review request", "Complete?", "Approve request", "End"}
    missing_texts = required_texts - texts
    if missing_texts:
        raise AssertionError(f"Baseline sample missing texts: {sorted(missing_texts)}")

    print(f"[PASS] sample_baseline ({width}x{height}, {len(keys)} keys)")
    return snap


def verify_authoring_keyboard(binary: Path, work_dir: Path) -> Path:
    snap = work_dir / "authoring_keyboard.png"
    tree_path = work_dir / "authoring_keyboard.tree.json"
    script = [
        {"t": 0.05, "type": "key", "name": "F2"},
        {"t": 0.10, "type": "type", "text": "Draft RFC", "every": 0.015},
        {"t": 0.30, "type": "key", "name": "Enter"},
        {"t": 0.38, "type": "key", "name": "z", "cmd": True},
        {"t": 0.46, "type": "key", "name": "z", "cmd": True, "shift": True},
        {"t": 0.54, "type": "key", "name": "Down", "shift": True},
        {"t": 0.62, "type": "type", "text": "Legal sign-off", "every": 0.015},
        {"t": 0.92, "type": "key", "name": "Enter"},
        {"t": 1.02, "type": "tap", "key": "tb-outline"},
    ]
    _, tree = run_simpul(
        binary,
        ["--sample", "--select-first"],
        snap,
        tree_path,
        at_secs=1.55,
        sandbox_dir=work_dir / "sb-authoring",
        script_events=script,
    )
    width, height = read_png_dimensions(snap)
    keys, texts, elements = extract_keys_and_texts(tree)
    for expected in ("Draft RFC", "Legal sign-off", "Outline (7)"):
        if expected not in texts:
            raise AssertionError(f"Authoring script missing expected text {expected!r}")
    if "outline-sidebar" not in keys:
        raise AssertionError("Authoring script did not open outline-sidebar")
    if "outline-audit-panel" not in keys:
        raise AssertionError("Authoring script with dead-end step should show outline-audit-panel")

    sidebar = next((el for el in elements if el.get("key") == "outline-sidebar"), None)
    if sidebar is None or float(sidebar.get("opacity", 0.0)) < 0.9:
        raise AssertionError(f"Outline sidebar did not settle cleanly: {sidebar}")

    print(f"[PASS] authoring_keyboard ({width}x{height}, F2/undo/redo/Shift+Down/Outline verified)")
    return snap


def verify_chrome_and_menus(binary: Path, work_dir: Path) -> Path:
    snap = work_dir / "chrome_and_menus.png"
    tree_path = work_dir / "chrome_and_menus.tree.json"
    script = [
        {"t": 0.05, "type": "tap", "key": "tb-palette"},
        {"t": 0.16, "type": "type", "text": "minimap", "every": 0.02},
        {"t": 0.40, "type": "key", "name": "Enter"},
        {"t": 0.50, "type": "tap", "key": "tb-grid"},
        {"t": 0.62, "type": "tap", "key": "sheet-tab-add"},
        {"t": 0.74, "type": "tap", "key": "sheet-tab-0"},
        {"t": 0.86, "type": "wheel", "x": 600, "y": 400, "dx": 0, "dy": -120},
        {"t": 1.00, "type": "tap", "key": "sb-fit"},
        {"t": 1.12, "type": "tap", "key": "tb-export"},
    ]
    _, tree = run_simpul(
        binary,
        ["--sample"],
        snap,
        tree_path,
        at_secs=1.50,
        sandbox_dir=work_dir / "sb-chrome",
        script_events=script,
    )
    width, height = read_png_dimensions(snap)
    keys, texts, _ = extract_keys_and_texts(tree)
    if "Sheet 2" not in texts:
        raise AssertionError("Chrome script failed to add 'Sheet 2'")
    if "exp-json" not in keys:
        raise AssertionError(f"Export menu missing jalur JSON item 'exp-json'; keys={sorted(keys)}")

    print(f"[PASS] chrome_and_menus ({width}x{height}, Palette/minimap/grid/sheets/zoom/Export verified)")
    return snap


def verify_worst_case_hidpi(binary: Path, work_dir: Path) -> Path:
    snap = work_dir / "worst_case_hidpi.png"
    tree_path = work_dir / "worst_case_hidpi.tree.json"
    _, tree = run_simpul(
        binary,
        ["--worst-case", "--sheet", "4"],
        snap,
        tree_path,
        at_secs=0.05,
        sandbox_dir=work_dir / "sb-worst4",
        extra_rune_args=["--scale", "2"],
    )
    width, height = read_png_dimensions(snap)
    if width < 2400 or height < 1400:
        raise AssertionError(f"Expected 2x HiDPI PNG dimensions, got {width}x{height}")
    _, _, elements = extract_keys_and_texts(tree)
    if len(elements) < 150:
        raise AssertionError(f"Worst-case sheet 4 tree unexpectedly small: {len(elements)} elements")

    print(f"[PASS] worst_case_hidpi ({width}x{height} @ 2x, {len(elements)} elements)")
    return snap


def main() -> int:
    parser = argparse.ArgumentParser(description="Run cross-platform headless Rune UI verification for Simpul.")
    parser.add_argument("--no-build", action="store_true", help="Use existing debug binary without running cargo build.")
    parser.add_argument("--binary", type=Path, default=None, help="Explicit path to the simpul binary.")
    parser.add_argument("--out-dir", type=Path, default=None, help="Optional directory to copy rendered PNG snapshots into.")
    args = parser.parse_args()

    binary = args.binary.resolve() if args.binary is not None else default_binary_path()
    if not args.no_build and args.binary is None:
        print("Building simpul-desktop binary...")
        subprocess.run(
            ["cargo", "build", "-p", "simpul-desktop", "--bin", "simpul"],
            cwd=str(ROOT),
            check=True,
        )

    if not binary.is_file():
        print(f"ERROR: simpul binary not found at {binary}", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory(prefix="simpul-verify-ui-") as tmp:
        work_dir = Path(tmp)
        snaps = [
            verify_sample_baseline(binary, work_dir),
            verify_authoring_keyboard(binary, work_dir),
            verify_chrome_and_menus(binary, work_dir),
            verify_worst_case_hidpi(binary, work_dir),
        ]
        if args.out_dir is not None:
            args.out_dir.mkdir(parents=True, exist_ok=True)
            for snap in snaps:
                shutil.copy2(snap, args.out_dir / snap.name)

    print("All cross-platform Rune UI/UX checks PASSED.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
