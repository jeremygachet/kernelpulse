#!/usr/bin/env python3
"""Draws the KernelPulse logo and writes the icon files (standard library only).

Spec: docs/DESIGN-GUIDE.md section 2. A rounded square (corner radius 22 %) of Ink #0F1419,
crossed by an ECG trace (flat, high spike, trough, medium spike, flat) in Pulse #2DD4BF, stroke
2.5 px at 48 px (scaled with the size, never thinner than 1.5 px). At 16 px the trace is
simplified to a single spike.

Writes:
  crates/kernelpulse/assets/kernelpulse.ico   16, 24, 32 (BMP) and 48, 64, 128, 256 (PNG)
  crates/kernelpulse/assets/icon-256.png      the window icon (include_bytes! in main.rs)

Usage:  python scripts/generate-icons.py [--png-dir DIR]
        --png-dir also writes icon-<size>.png for every size, to look at them.

The .ico is embedded in both Windows executables as a resource. After regenerating it (or when
the version of the workspace changes), recompile the two .res files from the repository root, in
PowerShell or cmd (Git Bash rewrites the /options):
  llvm-rc.exe /no-preprocess /FO crates/kernelpulse/assets/kernelpulse.res crates/kernelpulse/assets/kernelpulse.rc
  llvm-rc.exe /no-preprocess /FO crates/kernelpulse-collector/assets/kernelpulse-collector.res crates/kernelpulse-collector/assets/kernelpulse-collector.rc
llvm-rc.exe is in the LLVM bin folder ("C:/Program Files/LLVM/bin"). The .rc files carry the same
commands, and build.rs of each crate links the .res (Windows MSVC targets only).
"""

import argparse
import math
import struct
import zlib
from pathlib import Path

INK = (0x0F, 0x14, 0x19)
PULSE = (0x2D, 0xD4, 0xBF)
RADIUS = 0.22
SIZES = (16, 24, 32, 48, 64, 128, 256)
# Sizes stored as PNG in the .ico (Windows reads both; PNG keeps the large ones small).
PNG_FROM = 48

# The trace in unit coordinates (x right, y down): flat, high spike, trough, medium spike, flat.
FULL_TRACE = [
    (0.10, 0.56), (0.27, 0.56), (0.37, 0.20), (0.49, 0.80),
    (0.61, 0.38), (0.69, 0.56), (0.90, 0.56),
]
# 16 px: a single spike.
SIMPLE_TRACE = [(0.10, 0.58), (0.34, 0.58), (0.50, 0.18), (0.66, 0.58), (0.90, 0.58)]


def stroke_width(size):
    """Stroke in pixels: 2.5 px at 48 px, scaled, at least 1.5 px so that it stays visible."""
    return max(2.5 / 48 * size, 1.5)


def segment_distance(px, py, a, b):
    ax, ay = a
    bx, by = b
    dx, dy = bx - ax, by - ay
    t = ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)
    t = min(1.0, max(0.0, t))
    return math.hypot(px - (ax + t * dx), py - (ay + t * dy))


def inside_rounded_square(px, py, size):
    """True when the point is inside the square of side `size` with 22 % rounded corners."""
    r = RADIUS * size
    cx = min(max(px, r), size - r)
    cy = min(max(py, r), size - r)
    return math.hypot(px - cx, py - cy) <= r


def render(size):
    """The logo as straight-alpha RGBA rows, antialiased by supersampling."""
    trace = SIMPLE_TRACE if size <= 16 else FULL_TRACE
    points = [(x * size, y * size) for x, y in trace]
    segments = list(zip(points, points[1:]))
    half = stroke_width(size) / 2
    ss = 8 if size <= 64 else 4
    rows = []
    for y in range(size):
        row = bytearray()
        for x in range(size):
            alpha = red = green = blue = 0
            for sy in range(ss):
                py = y + (sy + 0.5) / ss
                for sx in range(ss):
                    px = x + (sx + 0.5) / ss
                    if not inside_rounded_square(px, py, size):
                        continue
                    alpha += 1
                    on_trace = any(segment_distance(px, py, a, b) <= half for a, b in segments)
                    colour = PULSE if on_trace else INK
                    red += colour[0]
                    green += colour[1]
                    blue += colour[2]
            if alpha:
                row += bytes((round(red / alpha), round(green / alpha), round(blue / alpha),
                              round(255 * alpha / (ss * ss))))
            else:
                row += bytes(4)
        rows.append(bytes(row))
    return rows


def chunk(kind, data):
    body = kind + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))


def png(size, rows):
    raw = b"".join(b"\x00" + row for row in rows)
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9))
            + chunk(b"IEND", b""))


def dib(size, rows):
    """A 32-bit BMP without file header, as an .ico entry holds it: bottom-up BGRA pixels, then
    the AND mask (all zero: the alpha channel does the work)."""
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = b""
    for row in reversed(rows):
        for x in range(size):
            r, g, b, a = row[4 * x:4 * x + 4]
            pixels += bytes((b, g, r, a))
    mask = bytes(((size + 31) // 32 * 4) * size)
    return header + pixels + mask


def ico(images):
    """images: [(size, bytes)] -> an .ico whose directory lists them in order."""
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    for size, data in images:
        out += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return out + b"".join(data for _, data in images)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--png-dir", type=Path, help="also write icon-<size>.png here")
    args = parser.parse_args()
    assets = Path(__file__).resolve().parent.parent / "crates" / "kernelpulse" / "assets"
    images = []
    for size in SIZES:
        rows = render(size)
        png_bytes = png(size, rows)
        images.append((size, png_bytes if size >= PNG_FROM else dib(size, rows)))
        if size == 256:
            (assets / "icon-256.png").write_bytes(png_bytes)
        if args.png_dir:
            args.png_dir.mkdir(parents=True, exist_ok=True)
            (args.png_dir / f"icon-{size}.png").write_bytes(png_bytes)
    (assets / "kernelpulse.ico").write_bytes(ico(images))
    print(f"wrote {assets / 'kernelpulse.ico'} and {assets / 'icon-256.png'}")


if __name__ == "__main__":
    main()
