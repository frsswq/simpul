#!/usr/bin/env python3
"""Verify exported .drawio diagrams using the real draw.io desktop CLI."""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path


def find_drawio_cli() -> tuple[list[str], bool]:
    """Return (command_prefix, needs_win_paths) for local draw.io CLI."""
    linux_bin = shutil.which("drawio")
    if linux_bin:
        return [linux_bin], False

    win_candidates = [
        Path("/mnt/c/Program Files/draw.io/draw.io.exe"),
        Path("/mnt/c/Program Files (x86)/draw.io/draw.io.exe"),
    ]
    for candidate in win_candidates:
        if candidate.is_file():
            return [str(candidate)], True

    raise RuntimeError(
        "draw.io CLI not found (checked `drawio` in PATH and Windows Program Files)."
    )


def to_cli_path(path: Path, needs_win_paths: bool) -> str:
    if not needs_win_paths:
        return str(path)
    res = subprocess.run(
        ["wslpath", "-w", str(path)],
        capture_output=True,
        text=True,
        check=True,
    )
    return res.stdout.strip()


def run_drawio_export(
    cli: list[str],
    needs_win_paths: bool,
    src: Path,
    dst: Path,
    fmt: str,
    scale: int | None = None,
) -> None:
    cmd = [
        *cli,
        "--export",
        "--format",
        fmt,
        "--output",
        to_cli_path(dst, needs_win_paths),
    ]
    if scale is not None:
        cmd.extend(["--scale", str(scale)])
    cmd.append(to_cli_path(src, needs_win_paths))
    res = subprocess.run(cmd, check=False, capture_output=True, text=True, timeout=45)
    if res.returncode != 0 or not dst.is_file() or dst.stat().st_size == 0:
        raise RuntimeError(
            f"draw.io {fmt} export failed (rc={res.returncode}):\n"
            f"stdout: {res.stdout}\nstderr: {res.stderr}"
        )


def parse_px(raw: str | None) -> float:
    if not raw:
        return 0.0
    m = re.match(r"^\s*([0-9]+(?:\.[0-9]+)?)", raw)
    return float(m.group(1)) if m else 0.0


def collect_expected_cells(drawio_path: Path) -> tuple[set[str], list[str], float, float]:
    """Read expected cell IDs, text values, and outer bounds from page 0 of source .drawio XML."""
    root = ET.parse(drawio_path).getroot()
    scope = root.find("diagram")
    if scope is None:
        scope = root
    expected_ids: set[str] = set()
    expected_texts: list[str] = []
    max_x = 0.0
    max_y = 0.0

    for obj in scope.iter("object"):
        oid = obj.attrib.get("id", "")
        if oid:
            expected_ids.add(oid)
        label = obj.attrib.get("label", "").strip()
        if label:
            expected_texts.append(label)
        cell = obj.find("mxCell")
        if cell is not None:
            geom = cell.find("mxGeometry")
            if geom is not None and cell.attrib.get("parent") == "1":
                x = float(geom.attrib.get("x", "0") or 0.0)
                y = float(geom.attrib.get("y", "0") or 0.0)
                w = float(geom.attrib.get("width", "0") or 0.0)
                h = float(geom.attrib.get("height", "0") or 0.0)
                max_x = max(max_x, x + w)
                max_y = max(max_y, y + h)

    for cell in scope.iter("mxCell"):
        cid = cell.attrib.get("id", "")
        if not cid or cid in ("0", "1"):
            continue
        expected_ids.add(cid)
        val = cell.attrib.get("value", "").strip()
        if val:
            expected_texts.append(val)
        geom = cell.find("mxGeometry")
        if geom is not None and cell.attrib.get("parent") == "1" and cell.attrib.get("vertex") == "1":
            x = float(geom.attrib.get("x", "0") or 0.0)
            y = float(geom.attrib.get("y", "0") or 0.0)
            w = float(geom.attrib.get("width", "0") or 0.0)
            h = float(geom.attrib.get("height", "0") or 0.0)
            max_x = max(max_x, x + w)
            max_y = max(max_y, y + h)

    return expected_ids, expected_texts, max_x, max_y


def verify_rendered_svg(
    drawio_path: Path, svg_path: Path, expect_jump_arc: bool
) -> tuple[float, float, int]:
    expected_ids, expected_texts, expected_w, expected_h = collect_expected_cells(drawio_path)
    svg_raw = svg_path.read_text(encoding="utf-8")
    root = ET.fromstring(svg_raw)

    width = parse_px(root.attrib.get("width"))
    height = parse_px(root.attrib.get("height"))
    errors: list[str] = []

    if width < 100.0 or height < 100.0:
        errors.append(f"rendered SVG too small: {width}x{height}")
    if expected_w > 0.0 and abs(width - expected_w) > 24.0:
        errors.append(f"rendered SVG width {width} differs from frame width {expected_w}")
    if expected_h > 0.0 and abs(height - expected_h) > 24.0:
        errors.append(f"rendered SVG height {height} differs from frame height {expected_h}")

    rendered_cells: dict[str, ET.Element] = {}
    for elem in root.iter():
        cid = elem.attrib.get("data-cell-id")
        if cid:
            rendered_cells[cid] = elem

    missing = sorted(expected_ids - set(rendered_cells))
    if missing:
        errors.append(f"missing rendered data-cell-id(s): {missing}")

    geom_tags = ("path", "rect", "ellipse", "polygon", "image")
    saw_jump_arc = False
    for cid in sorted(expected_ids & set(rendered_cells)):
        group = rendered_cells[cid]
        has_geom = any(
            el.tag.split("}")[-1] in geom_tags for el in group.iter()
        )
        if not has_geom:
            errors.append(f"cell '{cid}' rendered with no SVG geometry")
        if cid.startswith("line-"):
            for el in group.iter():
                if el.tag.split("}")[-1] == "path":
                    d = el.attrib.get("d", "")
                    if " C " in d or " A " in d:
                        saw_jump_arc = True

    if expect_jump_arc and not saw_jump_arc:
        errors.append("expected at least one rendered connector jump arc (C/A command) in SVG")

    svg_text = "".join(root.itertext())
    for expected in expected_texts:
        if expected not in svg_text:
            errors.append(f"missing rendered text {expected!r} in SVG")

    if errors:
        raise RuntimeError(
            f"draw.io SVG verification failed for {drawio_path.name} ({len(errors)} errors):\n"
            + "\n".join(f"  - {e}" for e in errors)
        )

    return width, height, len(rendered_cells)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("drawio_path", type=Path)
    parser.add_argument("--export-png", type=Path, default=None)
    parser.add_argument("--expect-jump-arc", action="store_true")
    args = parser.parse_args()

    src = args.drawio_path.resolve()
    if not src.is_file():
        print(f"FAIL: draw.io file not found: {src}", file=sys.stderr)
        return 1

    cli, needs_win = find_drawio_cli()
    with tempfile.TemporaryDirectory(prefix="simpul-drawio-") as tmp:
        svg_out = Path(tmp) / f"{src.stem}.svg"
        run_drawio_export(cli, needs_win, src, svg_out, "svg")
        width, height, cell_count = verify_rendered_svg(
            src, svg_out, args.expect_jump_arc
        )

    if args.export_png is not None:
        png_out = args.export_png.resolve()
        png_out.parent.mkdir(parents=True, exist_ok=True)
        run_drawio_export(cli, needs_win, src, png_out, "png", scale=2)

    print(
        f"draw.io CLI check PASSED: size={width:.0f}x{height:.0f}px "
        f"cells={cell_count} file={os.fspath(src)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
