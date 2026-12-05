#!/usr/bin/env python3
"""Cross-renderer visual parity check between Simpul UI, Visio, and draw.io PNG exports.

Uses only the Python standard library (zero external dependencies) to decode PNGs,
crop each render to the diagram frame, verify structural visual invariants (outer frame
borders, header gap, lane dividers, aspect ratio), and check dilated dark-ink agreement
across bands so visual drift is caught without flaking on font hinting differences.
"""

from __future__ import annotations

import argparse
import struct
import sys
import zlib
from pathlib import Path


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def read_png_luma(path: Path) -> tuple[int, int, bytearray]:
    """Decode an 8-bit non-interlaced PNG into grayscale luminance (0..255, alpha over white)."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path}: not a PNG file")

    pos = 8
    width = height = bit_depth = color_type = interlace = 0
    palette: list[tuple[int, int, int]] = []
    idat = bytearray()

    while pos < len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        ctype = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            width, height, bit_depth, color_type, _, _, interlace = struct.unpack(
                ">IIBBBBB", chunk
            )
        elif ctype == b"PLTE":
            palette = [
                (chunk[i], chunk[i + 1], chunk[i + 2])
                for i in range(0, len(chunk), 3)
            ]
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break

    if bit_depth != 8 or interlace != 0:
        raise ValueError(
            f"{path}: unsupported PNG bit_depth={bit_depth} interlace={interlace}"
        )

    bpp_map = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
    if color_type not in bpp_map:
        raise ValueError(f"{path}: unsupported PNG color_type={color_type}")
    bpp = bpp_map[color_type]

    raw = zlib.decompress(bytes(idat))
    stride = width * bpp
    prev = bytearray(stride)
    luma = bytearray(width * height)

    offset = 0
    for y in range(height):
        ftype = raw[offset]
        offset += 1
        row = bytearray(raw[offset : offset + stride])
        offset += stride

        if ftype == 1:
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 0xFF
        elif ftype == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif ftype == 3:
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif ftype == 4:
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                up = prev[i]
                up_left = prev[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + _paeth(left, up, up_left)) & 0xFF
        elif ftype != 0:
            raise ValueError(f"{path}: unsupported PNG filter {ftype}")

        prev = row
        row_out = y * width
        if color_type == 0:
            luma[row_out : row_out + width] = row
        elif color_type == 2:
            for x in range(width):
                r, g, b = row[x * 3], row[x * 3 + 1], row[x * 3 + 2]
                luma[row_out + x] = (r * 77 + g * 150 + b * 29) >> 8
        elif color_type == 3:
            for x in range(width):
                r, g, b = palette[row[x]]
                luma[row_out + x] = (r * 77 + g * 150 + b * 29) >> 8
        elif color_type == 4:
            for x in range(width):
                v, a = row[x * 2], row[x * 2 + 1]
                luma[row_out + x] = (v * a + 255 * (255 - a)) // 255
        elif color_type == 6:
            for x in range(width):
                r, g, b, a = row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]
                y_val = (r * 77 + g * 150 + b * 29) >> 8
                luma[row_out + x] = (y_val * a + 255 * (255 - a)) // 255

    return width, height, luma


def write_png_rgb(path: Path, width: int, height: int, rgb: bytes) -> None:
    """Write an 8-bit RGB PNG using stdlib zlib."""

    def chunk(ctype: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(ctype + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + ctype + payload + struct.pack(">I", crc)

    raw = bytearray()
    stride = width * 3
    for y in range(height):
        raw.append(0)
        raw.extend(rgb[y * stride : (y + 1) * stride])

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 6))
        + chunk(b"IEND", b"")
    )
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(png)


def crop_subrect(
    luma: bytearray, w: int, x0: int, y0: int, x1: int, y1: int
) -> tuple[int, int, bytearray]:
    cw = max(1, x1 - x0 + 1)
    ch = max(1, y1 - y0 + 1)
    out = bytearray(cw * ch)
    for y in range(ch):
        src = (y0 + y) * w + x0
        out[y * cw : (y + 1) * cw] = luma[src : src + cw]
    return cw, ch, out


def find_tight_bbox(
    luma: bytearray, w: int, h: int, ink_thresh: int, min_run: int = 3
) -> tuple[int, int, int, int]:
    """Find tight bounding box of pixels darker than `ink_thresh`."""
    row_has = [False] * h
    col_has = [False] * w
    for y in range(h):
        base = y * w
        count = 0
        for x in range(w):
            if luma[base + x] < ink_thresh:
                count += 1
                col_has[x] = True
        if count >= min_run:
            row_has[y] = True

    ys = [i for i, ok in enumerate(row_has) if ok]
    xs = [i for i, ok in enumerate(col_has) if ok]
    if not ys or not xs:
        raise RuntimeError("No diagram ink found in rendered image")
    return xs[0], ys[0], xs[-1], ys[-1]


def crop_diagram_from_export(path: Path) -> tuple[int, int, bytearray]:
    w, h, luma = read_png_luma(path)
    x0, y0, x1, y1 = find_tight_bbox(luma, w, h, ink_thresh=240, min_run=5)
    return crop_subrect(luma, w, x0, y0, x1, y1)


def crop_diagram_from_simpul_ui(path: Path) -> tuple[int, int, bytearray]:
    """Crop the white diagram frame out of a full Simpul desktop UI screenshot."""
    w, h, luma = read_png_luma(path)
    # Exclude fixed chrome: left Shapes pane (~240 px), top ribbon + ruler (~170 px), bottom bar (~60 px).
    vx0 = min(w - 1, int(w * 0.20))
    vx1 = max(vx0 + 1, w - 16)
    vy0 = min(h - 1, int(h * 0.25))
    vy1 = max(vy0 + 1, h - 64)
    vw, vh, view = crop_subrect(luma, w, vx0, vy0, vx1, vy1)

    # Locate the white page sheet (rows/cols where >= 50% of pixels are near-white >= 246).
    white_rows = [
        y
        for y in range(vh)
        if sum(1 for x in range(vw) if view[y * vw + x] >= 246) > vw * 0.45
    ]
    white_cols = [
        x
        for x in range(vw)
        if sum(1 for y in range(vh) if view[y * vw + x] >= 246) > vh * 0.45
    ]
    if not white_rows or not white_cols:
        raise RuntimeError(f"{path}: could not locate white diagram page sheet in UI capture")
    # Inset by 6 px to drop the page sheet's own drop-shadow / outer page border.
    sx0 = min(white_cols[-1], white_cols[0] + 6)
    sy0 = min(white_rows[-1], white_rows[0] + 6)
    sx1 = max(sx0 + 1, white_cols[-1] - 6)
    sy1 = max(sy0 + 1, white_rows[-1] - 6)
    sw, sh, sheet = crop_subrect(view, vw, sx0, sy0, sx1, sy1)

    # Threshold below subtle page gridlines (~238-246) so only frame borders and shapes remain.
    x0, y0, x1, y1 = find_tight_bbox(sheet, sw, sh, ink_thresh=225, min_run=8)
    return crop_subrect(sheet, sw, x0, y0, x1, y1)


def downsample_min(luma: bytearray, w: int, h: int, gw: int, gh: int) -> bytearray:
    """Downsample using min-pooling so thin 1-2 px borders and connectors are preserved."""
    out = bytearray(gw * gh)
    for gy in range(gh):
        y0 = (gy * h) // gh
        y1 = max(y0 + 1, ((gy + 1) * h) // gh)
        for gx in range(gw):
            x0 = (gx * w) // gw
            x1 = max(x0 + 1, ((gx + 1) * w) // gw)
            m = 255
            for y in range(y0, y1):
                base = y * w
                for x in range(x0, x1):
                    m = min(m, luma[base + x])
            out[gy * gw + gx] = m
    return out


def check_frame_structure(
    label: str, img: tuple[int, int, bytearray], grid: bytearray, gw: int, gh: int
) -> list[str]:
    """Verify 1:1 structural visual features on the diagram frame."""
    errors: list[str] = []
    w, h, luma = img

    def col_band_coverage(x_start: int, x_end: int, y_start: int, y_end: int, thresh: int) -> float:
        hits = 0
        total = max(1, y_end - y_start)
        for y in range(y_start, y_end):
            if any(grid[y * gw + x] < thresh for x in range(x_start, x_end)):
                hits += 1
        return hits / total

    def row_band_coverage(x_start: int, x_end: int, y_start: int, y_end: int, thresh: int) -> float:
        hits = 0
        total = max(1, x_end - x_start)
        for x in range(x_start, x_end):
            if any(grid[y * gw + x] < thresh for y in range(y_start, y_end)):
                hits += 1
        return hits / total

    # 1. All 4 outer frame borders (header top, lane left, right frame edge, bottom frame edge).
    top_cov = row_band_coverage(0, gw, 0, 3, 232)
    left_cov = col_band_coverage(0, 3, int(gh * 0.13), gh, 232)
    right_cov = col_band_coverage(gw - 3, gw, int(gh * 0.13), gh, 232)
    bottom_cov = row_band_coverage(0, gw, gh - 3, gh, 232)
    for edge, cov in [
        ("top", top_cov),
        ("left", left_cov),
        ("right", right_cov),
        ("bottom", bottom_cov),
    ]:
        if cov < 0.70:
            errors.append(f"{label}: {edge} outer frame border missing/broken (coverage={cov:.2f})")

    # 2. Header 12 px white gap between 52 px title bar (~10.1%) and lane 1 (~12.4%),
    # measured on full-res cropped luma so min-pooling does not bleed adjacent 2 px borders.
    gap_y0 = max(1, int(h * 0.107))
    gap_y1 = max(gap_y0 + 1, int(h * 0.118))
    gap_x0 = int(w * 0.02)
    gap_x1 = max(gap_x0 + 1, int(w * 0.98))
    gap_ink = sum(
        1
        for y in range(gap_y0, gap_y1)
        for x in range(gap_x0, gap_x1)
        if luma[y * w + x] < 225
    )
    gap_area = max(1, (gap_y1 - gap_y0) * (gap_x1 - gap_x0))
    gap_ratio = gap_ink / gap_area
    if gap_ratio > 0.05:
        errors.append(
            f"{label}: missing clean white gap below title bar (ink_ratio={gap_ratio:.2f})"
        )

    # 3. Horizontal lane dividers across lane bodies (top of lanes 1, 2, 3 in sample layout).
    body_x0 = int(gw * 0.12)
    body_x1 = int(gw * 0.98)
    for idx, frac in enumerate((0.125, 0.416, 0.708), start=1):
        yc = int(gh * frac)
        div_cov = row_band_coverage(body_x0, body_x1, max(0, yc - 2), min(gh, yc + 3), 210)
        if div_cov < 0.35:
            errors.append(
                f"{label}: lane {idx} top divider missing or faint (coverage={div_cov:.2f})"
            )

    return errors


def dilate_mask(mask: list[bool], w: int, h: int, radius: int) -> list[bool]:
    out = [False] * (w * h)
    for y in range(h):
        for x in range(w):
            if not mask[y * w + x]:
                continue
            for dy in range(-radius, radius + 1):
                ny = y + dy
                if 0 <= ny < h:
                    base = ny * w
                    for dx in range(-radius, radius + 1):
                        nx = x + dx
                        if 0 <= nx < w:
                            out[base + nx] = True
    return out


def dilated_f1(
    a_grid: bytearray,
    b_grid: bytearray,
    gw: int,
    gh: int,
    thresh: int = 165,
    radius: int = 2,
    y_range: tuple[int, int] | None = None,
) -> float:
    a_mask = [v < thresh for v in a_grid]
    b_mask = [v < thresh for v in b_grid]
    a_dil = dilate_mask(a_mask, gw, gh, radius)
    b_dil = dilate_mask(b_mask, gw, gh, radius)

    y0, y1 = y_range if y_range is not None else (0, gh)
    a_count = b_count = a_hit = b_hit = 0
    for y in range(y0, y1):
        base = y * gw
        for x in range(gw):
            idx = base + x
            if a_mask[idx]:
                a_count += 1
                if b_dil[idx]:
                    a_hit += 1
            if b_mask[idx]:
                b_count += 1
                if a_dil[idx]:
                    b_hit += 1
    if a_count == 0 and b_count == 0:
        return 1.0
    if a_count == 0 or b_count == 0:
        return 0.0
    prec = a_hit / a_count
    rec = b_hit / b_count
    return 0.0 if (prec + rec) == 0.0 else (2.0 * prec * rec) / (prec + rec)


def save_diff_image(
    path: Path, a_grid: bytearray, b_grid: bytearray, gw: int, gh: int, thresh: int = 165
) -> None:
    rgb = bytearray(gw * gh * 3)
    for i in range(gw * gh):
        a = a_grid[i] < thresh
        b = b_grid[i] < thresh
        if a and b:
            c = (40, 40, 40)
        elif a:
            c = (220, 40, 40)
        elif b:
            c = (40, 90, 220)
        else:
            c = (255, 255, 255)
        rgb[i * 3 : i * 3 + 3] = bytes(c)
    write_png_rgb(path, gw, gh, bytes(rgb))


def compare_pair(
    name_a: str,
    img_a: tuple[int, int, bytearray],
    name_b: str,
    img_b: tuple[int, int, bytearray],
    gw: int,
    gh: int,
    diff_out: Path | None,
) -> tuple[float, list[str]]:
    wa, ha, la = img_a
    wb, hb, lb = img_b
    errors: list[str] = []

    aspect_a = wa / max(1, ha)
    aspect_b = wb / max(1, hb)
    if abs(aspect_a - aspect_b) / max(aspect_a, aspect_b) > 0.05:
        errors.append(
            f"{name_a} vs {name_b}: frame aspect ratio mismatch ({aspect_a:.3f} vs {aspect_b:.3f})"
        )

    ga = downsample_min(la, wa, ha, gw, gh)
    gb = downsample_min(lb, wb, hb, gw, gh)

    overall = dilated_f1(ga, gb, gw, gh, thresh=165, radius=2)
    if overall < 0.80:
        errors.append(f"{name_a} vs {name_b}: overall dark-ink parity F1={overall:.3f} < 0.80")

    bands = [
        ("header", 0, int(gh * 0.11)),
        ("lane-1", int(gh * 0.12), int(gh * 0.42)),
        ("lane-2", int(gh * 0.42), int(gh * 0.71)),
        ("lane-3", int(gh * 0.71), gh),
    ]
    for band_name, y0, y1 in bands:
        score = dilated_f1(ga, gb, gw, gh, thresh=165, radius=2, y_range=(y0, y1))
        if score < 0.70:
            errors.append(
                f"{name_a} vs {name_b}: {band_name} dark-ink parity F1={score:.3f} < 0.70"
            )

    if diff_out is not None:
        save_diff_image(diff_out, ga, gb, gw, gh)

    return overall, errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--visio", type=Path, required=True, help="Visio-exported PNG")
    parser.add_argument("--drawio", type=Path, required=True, help="draw.io-exported PNG")
    parser.add_argument(
        "--simpul-ui",
        type=Path,
        default=None,
        help="Optional full Simpul desktop UI capture PNG",
    )
    parser.add_argument(
        "--diff-dir",
        type=Path,
        default=None,
        help="Optional directory to write red/blue diff PNGs on mismatch or always",
    )
    args = parser.parse_args()

    gw, gh = 320, 135
    visio_img = crop_diagram_from_export(args.visio)
    drawio_img = crop_diagram_from_export(args.drawio)

    visio_grid = downsample_min(visio_img[2], visio_img[0], visio_img[1], gw, gh)
    drawio_grid = downsample_min(drawio_img[2], drawio_img[0], drawio_img[1], gw, gh)

    errors: list[str] = []
    errors.extend(check_frame_structure("visio", visio_img, visio_grid, gw, gh))
    errors.extend(check_frame_structure("drawio", drawio_img, drawio_grid, gw, gh))

    vd_diff = (args.diff_dir / "diff_visio_vs_drawio.png") if args.diff_dir else None
    vd_f1, vd_errs = compare_pair("visio", visio_img, "drawio", drawio_img, gw, gh, vd_diff)
    errors.extend(vd_errs)

    summary = [f"visio<->drawio F1={vd_f1:.3f}"]

    if args.simpul_ui is not None:
        simpul_img = crop_diagram_from_simpul_ui(args.simpul_ui)
        simpul_grid = downsample_min(simpul_img[2], simpul_img[0], simpul_img[1], gw, gh)
        errors.extend(check_frame_structure("simpul", simpul_img, simpul_grid, gw, gh))

        sv_diff = (args.diff_dir / "diff_simpul_vs_visio.png") if args.diff_dir else None
        sv_f1, sv_errs = compare_pair("simpul", simpul_img, "visio", visio_img, gw, gh, sv_diff)
        errors.extend(sv_errs)

        sd_diff = (args.diff_dir / "diff_simpul_vs_drawio.png") if args.diff_dir else None
        sd_f1, sd_errs = compare_pair("simpul", simpul_img, "drawio", drawio_img, gw, gh, sd_diff)
        errors.extend(sd_errs)
        summary.append(f"simpul<->visio F1={sv_f1:.3f}")
        summary.append(f"simpul<->drawio F1={sd_f1:.3f}")

    if errors:
        print(f"Visual parity check FAILED ({len(errors)} issues):", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print("Visual parity check PASSED: " + ", ".join(summary))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
