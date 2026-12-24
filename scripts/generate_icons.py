#!/usr/bin/env python3
"""Generate all Simpul desktop, OS packaging, and GitHub branding icons from master SVGs.

Uses locally installed headless Chrome (Skia) with exact two-background difference
matting to produce crisp anti-aliased RGBA PNGs, Windows multi-size .ico,
macOS HIG multi-size .icns, and the 1280x640 GitHub social preview banner.

The banner shows .github/assets/simpul-editor.png. After an icon change, build the
app, capture that screenshot again, and then run this script a second time.

Usage:
    uv run --offline --with pillow python3 scripts/generate_icons.py
"""

from __future__ import annotations

import base64
import io
import os
import re
import shutil
import struct
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
ICONS_DIR = ROOT / "apps" / "desktop" / "assets" / "icons"
FONTS_DIR = ROOT / "apps" / "desktop" / "assets" / "fonts"
GITHUB_ASSETS_DIR = ROOT / ".github" / "assets"


def find_chrome() -> str:
    for candidate in ("google-chrome", "chromium", "chromium-browser"):
        found = shutil.which(candidate)
        if found:
            return found
    msg = "No Chrome/Chromium binary found on PATH"
    raise RuntimeError(msg)


def chrome_screenshot(chrome: str, html_path: Path, out_png: Path, width: int, height: int) -> None:
    cmd = [
        chrome,
        "--headless=new",
        "--disable-gpu",
        "--no-sandbox",
        "--hide-scrollbars",
        "--force-device-scale-factor=1",
        f"--window-size={width},{height}",
        f"--screenshot={out_png}",
        html_path.as_uri(),
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    if proc.returncode != 0 or not out_png.exists():
        msg = f"Chrome screenshot failed ({proc.returncode}): {proc.stderr.strip()}"
        raise RuntimeError(msg)


def render_svg_rgba(chrome: str, svg_path: Path, size: int) -> Image.Image:
    """Render an SVG to an exact RGBA image via black/white difference matting."""
    svg_text = svg_path.read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory(prefix="simpul-icon-") as tmp:
        tmp_dir = Path(tmp)
        renders: dict[str, Image.Image] = {}
        for label, bg in (("black", "#000000"), ("white", "#ffffff")):
            html = f"""<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8" />
<style>
  html, body {{
    margin: 0;
    padding: 0;
    width: {size}px;
    height: {size}px;
    overflow: hidden;
    background: {bg};
  }}
  svg {{
    display: block;
    width: {size}px;
    height: {size}px;
  }}
</style>
</head>
<body>{svg_text}</body>
</html>
"""
            html_file = tmp_dir / f"{label}.html"
            png_file = tmp_dir / f"{label}.png"
            html_file.write_text(html, encoding="utf-8")
            chrome_screenshot(chrome, html_file, png_file, size, size)
            with Image.open(png_file) as img:
                renders[label] = img.convert("RGB").crop((0, 0, size, size))

    black_px = renders["black"].tobytes()
    white_px = renders["white"].tobytes()
    out = bytearray(size * size * 4)

    for i in range(size * size):
        b3 = i * 3
        b4 = i * 4
        rb, gb, bb = black_px[b3], black_px[b3 + 1], black_px[b3 + 2]
        rw, gw, bw = white_px[b3], white_px[b3 + 1], white_px[b3 + 2]

        # On black: C_b = alpha * C; on white: C_w = alpha * C + (1 - alpha) * 255
        # Therefore (1 - alpha) * 255 = C_w - C_b.
        alpha_f = 1.0 - ((rw - rb) + (gw - gb) + (bw - bb)) / (3.0 * 255.0)
        if alpha_f <= 0.0:
            out[b4] = 0
            out[b4 + 1] = 0
            out[b4 + 2] = 0
            out[b4 + 3] = 0
        else:
            alpha_f = min(1.0, alpha_f)
            a_u8 = round(alpha_f * 255.0)
            out[b4] = min(255, round(rb / alpha_f))
            out[b4 + 1] = min(255, round(gb / alpha_f))
            out[b4 + 2] = min(255, round(bb / alpha_f))
            out[b4 + 3] = a_u8

    return Image.frombytes("RGBA", (size, size), bytes(out))


def image_to_png_bytes(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG", optimize=True)
    return buf.getvalue()


def image_to_ico_bmp_bytes(img: Image.Image) -> bytes:
    """Encode an RGBA image as a 32-bit BGRA Windows ICO DIB entry with AND mask."""
    rgba = img.convert("RGBA")
    width, height = rgba.size
    header = struct.pack(
        "<IiiHHIIiiII",
        40,  # biSize (BITMAPINFOHEADER)
        width,
        height * 2,  # XOR + AND mask combined height
        1,  # biPlanes
        32,  # biBitCount
        0,  # biCompression (BI_RGB)
        width * height * 4,  # biSizeImage
        0,
        0,
        0,
        0,
    )

    pixels = rgba.tobytes()
    xor_rows = bytearray()
    and_row_stride = ((width + 31) // 32) * 4
    and_mask = bytearray()

    # DIB rows are stored bottom-to-top.
    for y in range(height - 1, -1, -1):
        row_start = y * width * 4
        and_row = bytearray(and_row_stride)
        for x in range(width):
            idx = row_start + x * 4
            r, g, b, a = pixels[idx], pixels[idx + 1], pixels[idx + 2], pixels[idx + 3]
            xor_rows.extend((b, g, r, a))
            if a == 0:
                and_row[x // 8] |= 1 << (7 - (x % 8))
        and_mask.extend(and_row)

    return header + bytes(xor_rows) + bytes(and_mask)


def write_ico(master: Image.Image, out_path: Path) -> None:
    sizes = (16, 24, 32, 48, 64, 128, 256)
    entries: list[tuple[int, bytes]] = []
    for sz in sizes:
        resized = master.resize((sz, sz), Image.Resampling.LANCZOS)
        # Use standard 32-bit DIB for <= 64px (universal Windows compatibility) and PNG for >= 128px.
        payload = image_to_ico_bmp_bytes(resized) if sz <= 64 else image_to_png_bytes(resized)
        entries.append((sz, payload))

    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    dir_bytes = bytearray()
    data_bytes = bytearray()

    for sz, payload in entries:
        dim = 0 if sz == 256 else sz
        dir_bytes.extend(
            struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(payload), offset)
        )
        data_bytes.extend(payload)
        offset += len(payload)

    out_path.write_bytes(header + bytes(dir_bytes) + bytes(data_bytes))


def write_icns(macos_master: Image.Image, out_path: Path) -> None:
    # Standard macOS modern PNG-in-ICNS OSTypes covering 1x and Retina 2x sizes.
    specs = (
        (b"icp4", 16),
        (b"icp5", 32),
        (b"icp6", 64),
        (b"ic07", 128),
        (b"ic08", 256),
        (b"ic09", 512),
        (b"ic10", 1024),
        (b"ic11", 32),  # 16x16@2x
        (b"ic12", 64),  # 32x32@2x
        (b"ic13", 256),  # 128x128@2x
        (b"ic14", 512),  # 256x256@2x
    )

    cached_pngs: dict[int, bytes] = {}
    body = bytearray()
    for ostype, sz in specs:
        if sz not in cached_pngs:
            resized = (
                macos_master
                if sz == macos_master.width
                else macos_master.resize((sz, sz), Image.Resampling.LANCZOS)
            )
            cached_pngs[sz] = image_to_png_bytes(resized)
        png = cached_pngs[sz]
        body.extend(ostype)
        body.extend(struct.pack(">I", 8 + len(png)))
        body.extend(png)

    total_len = 8 + len(body)
    out_path.write_bytes(b"icns" + struct.pack(">I", total_len) + bytes(body))


def font_data_uri(font_name: str) -> str:
    raw = (FONTS_DIR / font_name).read_bytes()
    return "data:font/ttf;base64," + base64.b64encode(raw).decode("ascii")


def render_github_social_preview(
    chrome: str, svg_path: Path, editor_png: Path, out_path: Path
) -> None:
    width, height = 1280, 640
    # Show the mark without its tile, because the card already has the tile color.
    svg_text = re.sub(r"<rect[^>]*/>", "", svg_path.read_text(encoding="utf-8"), count=1)
    svg_text = svg_text.replace('viewBox="0 0 64 64"', 'viewBox="8 8 48 48"')
    editor_uri = "data:image/png;base64," + base64.b64encode(editor_png.read_bytes()).decode("ascii")
    inter_regular = font_data_uri("Inter-Regular.ttf")
    inter_bold = font_data_uri("Inter-Bold.ttf")

    html = f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<style>
  @font-face {{ font-family: 'Inter'; font-weight: 400; src: url('{inter_regular}') format('truetype'); }}
  @font-face {{ font-family: 'Inter'; font-weight: 700; src: url('{inter_bold}') format('truetype'); }}

  html, body {{
    margin: 0;
    width: {width}px;
    height: {height}px;
    overflow: hidden;
    font-family: 'Inter', sans-serif;
    background: #2B579A;
  }}

  .mark svg {{
    position: absolute;
    left: 80px;
    top: 84px;
    width: 104px;
    height: 104px;
  }}

  .title {{
    position: absolute;
    left: 74px;
    top: 262px;
    margin: 0;
    font-size: 120px;
    font-weight: 700;
    letter-spacing: -0.042em;
    line-height: 1;
    color: #FFFFFF;
  }}

  .subtitle {{
    position: absolute;
    left: 80px;
    top: 406px;
    margin: 0;
    font-size: 32px;
    line-height: 44px;
    color: #DCEBFF;
  }}

  .editor {{
    position: absolute;
    left: 600px;
    top: 84px;
    width: 1000px;
  }}
</style>
</head>
<body>
  <div class="mark">{svg_text}</div>
  <h1 class="title">Simpul</h1>
  <p class="subtitle">Swimlane flowcharts,<br />editable in Visio and draw.io.</p>
  <img class="editor" src="{editor_uri}" alt="" />
</body>
</html>
"""
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="simpul-social-") as tmp:
        html_file = Path(tmp) / "social.html"
        raw_png = Path(tmp) / "social.png"
        html_file.write_text(html, encoding="utf-8")
        chrome_screenshot(chrome, html_file, raw_png, width, height)
        with Image.open(raw_png) as img:
            img.convert("RGB").crop((0, 0, width, height)).save(out_path, format="PNG", optimize=True)


def main() -> None:
    chrome = find_chrome()
    master_svg = ICONS_DIR / "simpul.svg"
    macos_svg = ICONS_DIR / "simpul-macos.svg"

    print("Rendering master icon from", master_svg.relative_to(ROOT))
    master_1024 = render_svg_rgba(chrome, master_svg, 1024)

    for sz in (64, 512):
        out_png = ICONS_DIR / f"simpul-{sz}.png"
        master_1024.resize((sz, sz), Image.Resampling.LANCZOS).save(
            out_png, format="PNG", optimize=True
        )
        print("Wrote", out_png.relative_to(ROOT))

    ico_path = ICONS_DIR / "simpul.ico"
    write_ico(master_1024, ico_path)
    print("Wrote", ico_path.relative_to(ROOT))

    print("Rendering macOS HIG icon from", macos_svg.relative_to(ROOT))
    macos_1024 = render_svg_rgba(chrome, macos_svg, 1024)
    icns_path = ICONS_DIR / "simpul.icns"
    write_icns(macos_1024, icns_path)
    print("Wrote", icns_path.relative_to(ROOT))

    social_path = GITHUB_ASSETS_DIR / "simpul-social-preview.png"
    render_github_social_preview(
        chrome, master_svg, GITHUB_ASSETS_DIR / "simpul-editor.png", social_path
    )
    print("Wrote", social_path.relative_to(ROOT))

    github_icon_path = GITHUB_ASSETS_DIR / "simpul-icon-512.png"
    shutil.copyfile(ICONS_DIR / "simpul-512.png", github_icon_path)
    print("Wrote", github_icon_path.relative_to(ROOT))


if __name__ == "__main__":
    os.chdir(ROOT)
    main()
