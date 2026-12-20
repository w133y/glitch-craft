#!/usr/bin/env python3
"""Makes the Glitch Craft icon from source.png: a dithered helm on orange (made in Glitch Craft),
cut to a rounded tile.

    python packaging/icon/make_icon.py

Writes glitch-craft.svg and PNGs (16–1024 px) next to this script. Needs Pillow.
"""
import base64
import io
import os

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
SIZES = (16, 32, 48, 64, 128, 256, 512, 1024)
RADIUS = 0.22


def tile(n, art):
    """The icon at n×n: the art scaled to fit, corners rounded."""
    # Pixel-doubled first, so the dither cells stay crisp when scaled to an odd ratio.
    big = art.resize((art.width * 2, art.height * 2), Image.NEAREST)
    img = big.resize((n, n), Image.LANCZOS).convert("RGBA")
    s = n * 4
    mask = Image.new("L", (s, s), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, s - 1, s - 1], radius=s * RADIUS, fill=255)
    img.putalpha(mask.resize((n, n), Image.LANCZOS))
    return img


def svg(art):
    """A scalable wrapper around the 512 px picture (Linux desktops want an .svg)."""
    buf = io.BytesIO()
    tile(512, art).save(buf, "PNG", optimize=True)
    data = base64.b64encode(buf.getvalue()).decode("ascii")
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">'
        f'<image width="512" height="512" href="data:image/png;base64,{data}"/>'
        "</svg>\n"
    )


def main():
    art = Image.open(os.path.join(HERE, "source.png")).convert("RGB")
    for n in SIZES:
        tile(n, art).save(os.path.join(HERE, f"glitch-craft-{n}.png"), optimize=True)
    with open(os.path.join(HERE, "glitch-craft.svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write(svg(art))


if __name__ == "__main__":
    main()
