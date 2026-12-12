#!/usr/bin/env python3
"""Draws the Glitch Craft icon: a dithered disc cut by glitch bands, on a dark rounded tile.

    python packaging/icon/make_icon.py

Writes glitch-craft.svg and PNGs (16–1024 px) next to this script. Needs Pillow.
"""
import os

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
SIZES = (16, 32, 48, 64, 128, 256, 512, 1024)
BG = (17, 16, 24)
# Horizontal bands of the disc: (top, bottom) as fractions of the tile, shift, colours.
BANDS = [
    (0.18, 0.34, 0.00),
    (0.34, 0.42, 0.07),
    (0.42, 0.58, -0.03),
    (0.58, 0.64, 0.10),
    (0.64, 0.82, 0.00),
]
TOP, BOTTOM = (255, 64, 160), (40, 220, 255)
BAYER = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]


def mix(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def draw(n):
    """The icon at n×n, drawn 4× larger and reduced for smooth edges."""
    s = n * 4
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([0, 0, s - 1, s - 1], radius=s * 0.22, fill=BG + (255,))
    cx, cy, r = s * 0.5, s * 0.5, s * 0.32
    cell = max(1, s // 64)  # the dither cell: visible on big icons, a soft blend on small ones
    px = img.load()
    for top, bottom, shift in BANDS:
        y0, y1 = int(top * s), int(bottom * s)
        dx = shift * s
        for y in range(y0, y1):
            t = (y - cy + r) / (2 * r)
            for x in range(int(cx - r - abs(dx)) - 1, int(cx + r + abs(dx)) + 2):
                u = x - dx
                if (u - cx) ** 2 + (y - cy) ** 2 > r * r:
                    continue
                # Two colours, picked by an ordered (Bayer) threshold: the disc is dithered.
                th = (BAYER[(y // cell) % 4][(x // cell) % 4] + 0.5) / 16
                c = BOTTOM if t > th else TOP
                if shift > 0.05:
                    c = mix(c, (255, 255, 255), 0.35)
                px[x, y] = c + (255,)
    # A thin RGB split line across the middle band.
    y = int(0.5 * s)
    d.rectangle([int(cx - r * 1.15), y - s // 160, int(cx + r * 1.05), y + s // 160],
                fill=(255, 255, 255, 230))
    return img.resize((n, n), Image.LANCZOS)


def svg():
    """A vector version (bands as clipped circles, flat colours instead of the dither)."""
    parts = [
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">',
        '<rect width="256" height="256" rx="56" fill="#111018"/>',
        '<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#ff40a0"/><stop offset="1" stop-color="#28dcff"/>'
        "</linearGradient></defs>",
    ]
    for i, (top, bottom, shift) in enumerate(BANDS):
        parts.append(
            f'<clipPath id="b{i}"><rect x="0" y="{top * 256:.1f}" width="256" '
            f'height="{(bottom - top) * 256:.1f}"/></clipPath>'
        )
        parts.append(
            f'<circle cx="{128 + shift * 256:.1f}" cy="128" r="82" fill="url(#g)" '
            f'clip-path="url(#b{i})"/>'
        )
    parts.append('<rect x="34" y="126.4" width="173" height="3.2" fill="#fff" opacity=".9"/>')
    parts.append("</svg>")
    return "\n".join(parts) + "\n"


def main():
    for n in SIZES:
        draw(n).save(os.path.join(HERE, f"glitch-craft-{n}.png"))
    with open(os.path.join(HERE, "glitch-craft.svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write(svg())
    print("icons written to", HERE)


if __name__ == "__main__":
    main()
