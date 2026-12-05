#!/usr/bin/env python3
"""Generate all Simpul desktop, OS packaging, and GitHub branding icons from master SVGs.

Uses locally installed headless Chrome (Skia) with exact two-background difference
matting to produce crisp anti-aliased RGBA PNGs, Windows multi-size .ico,
macOS HIG multi-size .icns, and the 1280x640 GitHub social preview banner.

Usage:
    uv run --offline --with pillow python3 scripts/generate_icons.py
"""

from __future__ import annotations

import base64
import io
import os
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


def render_github_social_preview(chrome: str, svg_path: Path, out_path: Path) -> None:
    width, height = 1280, 640
    svg_text = svg_path.read_text(encoding="utf-8")
    inter_regular = font_data_uri("Inter-Regular.ttf")
    inter_medium = font_data_uri("Inter-Medium.ttf")
    inter_semibold = font_data_uri("Inter-SemiBold.ttf")
    inter_bold = font_data_uri("Inter-Bold.ttf")

    html = f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<style>
  @font-face {{ font-family: 'Inter'; font-weight: 400; src: url('{inter_regular}') format('truetype'); }}
  @font-face {{ font-family: 'Inter'; font-weight: 500; src: url('{inter_medium}') format('truetype'); }}
  @font-face {{ font-family: 'Inter'; font-weight: 600; src: url('{inter_semibold}') format('truetype'); }}
  @font-face {{ font-family: 'Inter'; font-weight: 700; src: url('{inter_bold}') format('truetype'); }}

  * {{ box-sizing: border-box; }}
  html, body {{
    margin: 0;
    padding: 0;
    width: {width}px;
    height: {height}px;
    overflow: hidden;
    font-family: 'Inter', sans-serif;
    background: #F6F8FB;
    color: #1F1E1D;
  }}

  .canvas {{
    position: relative;
    width: 100%;
    height: 100%;
    background:
      radial-gradient(circle at 16% 20%, rgba(43, 87, 154, 0.09), transparent 48%),
      radial-gradient(circle at 88% 82%, rgba(43, 87, 154, 0.10), transparent 46%),
      linear-gradient(180deg, #FAFBFD 0%, #F2F5FA 100%);
    display: flex;
    align-items: center;
    padding: 0 96px;
  }}

  .grid-overlay {{
    position: absolute;
    inset: 0;
    background-image:
      linear-gradient(to right, rgba(29, 56, 99, 0.055) 1px, transparent 1px),
      linear-gradient(to bottom, rgba(29, 56, 99, 0.055) 1px, transparent 1px);
    background-size: 40px 40px;
    pointer-events: none;
  }}

  .top-accent {{
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 6px;
    background: linear-gradient(90deg, #1D3863 0%, #2B579A 55%, #8FC1F4 100%);
  }}

  .bg-diagram {{
    position: absolute;
    right: -36px;
    top: 40px;
    width: 440px;
    height: 560px;
    opacity: 0.18;
    pointer-events: none;
  }}

  .content {{
    position: relative;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 54px;
    max-width: 960px;
  }}

  .icon-box {{
    width: 210px;
    height: 210px;
    flex-shrink: 0;
    filter: drop-shadow(0 18px 34px rgba(25, 50, 90, 0.24));
  }}

  .icon-box svg {{
    width: 210px;
    height: 210px;
    display: block;
  }}

  .copy {{
    display: flex;
    flex-direction: column;
    gap: 18px;
  }}

  .title {{
    margin: 0;
    font-size: 86px;
    font-weight: 700;
    letter-spacing: -0.035em;
    line-height: 1.0;
    color: #1D3863;
  }}

  .subtitle {{
    margin: 0;
    font-size: 27px;
    font-weight: 400;
    line-height: 1.4;
    color: #464C54;
    max-width: 510px;
  }}

  .pills {{
    display: flex;
    gap: 12px;
    margin-top: 8px;
  }}

  .pill {{
    font-size: 16px;
    font-weight: 600;
    color: #1D427A;
    background: #E6F0FA;
    border: 1px solid #B5D2EF;
    padding: 8px 16px;
    border-radius: 999px;
    letter-spacing: -0.01em;
  }}
</style>
</head>
<body>
  <div class="canvas">
    <div class="grid-overlay"></div>
    <div class="top-accent"></div>

    <!-- Subtle swimlane + orthogonal crossing-hop blueprint accent -->
    <svg class="bg-diagram" viewBox="0 0 470 560" fill="none" xmlns="http://www.w3.org/2000/svg">
      <line x1="20" y1="186" x2="460" y2="186" stroke="#2B579A" stroke-width="2" stroke-dasharray="8 8"/>
      <line x1="20" y1="372" x2="460" y2="372" stroke="#2B579A" stroke-width="2" stroke-dasharray="8 8"/>
      <rect x="64" y="64" width="128" height="68" rx="8" stroke="#1D3863" stroke-width="3" fill="#FFFFFF"/>
      <rect x="278" y="246" width="128" height="68" rx="8" stroke="#1D3863" stroke-width="3" fill="#FFFFFF"/>
      <path d="M 128 414 L 184 462 L 128 510 L 72 462 Z" stroke="#1D3863" stroke-width="3" fill="#FFFFFF"/>
      <rect x="278" y="428" width="128" height="68" rx="34" stroke="#1D3863" stroke-width="3" fill="#FFFFFF"/>
      <!-- Orthogonal connectors with semicircular crossing hop -->
      <path d="M 192 98 H 236 V 280 H 278" stroke="#2B579A" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>
      <path d="M 128 132 V 414" stroke="#2B579A" stroke-width="3.2" stroke-linecap="round"/>
      <path d="M 184 462 H 278" stroke="#2B579A" stroke-width="3.2" stroke-linecap="round"/>
      <path d="M 342 314 V 350 H 146 A 14 14 0 0 0 110 350 H 72 V 280" stroke="#2B579A" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>

    <div class="content">
      <div class="icon-box">{svg_text}</div>
      <div class="copy">
        <h1 class="title">Simpul</h1>
        <p class="subtitle">Native desktop swimlane flowchart editor with Visio and draw.io export.</p>
        <div class="pills">
          <span class="pill">Rust + GPUI</span>
          <span class="pill">Visio .vsdx</span>
          <span class="pill">draw.io</span>
        </div>
      </div>
    </div>
  </div>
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

    for sz in (64, 256, 512):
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
    render_github_social_preview(chrome, master_svg, social_path)
    print("Wrote", social_path.relative_to(ROOT))

    github_icon_path = GITHUB_ASSETS_DIR / "simpul-icon-512.png"
    shutil.copyfile(ICONS_DIR / "simpul-512.png", github_icon_path)
    print("Wrote", github_icon_path.relative_to(ROOT))


if __name__ == "__main__":
    os.chdir(ROOT)
    main()
