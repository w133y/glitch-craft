#!/usr/bin/env python3
"""Makes every size of the Glitch Craft icon from the pixel drawings `cells-*.png`.

    python packaging/icon/make_icon.py

The icon is a crusader helm in the three colours of the site (ink, blood, bone). A drawing has one
pixel per cell, and there is one for each group of sizes: a small icon is not the big one shrunk,
because dither falls apart when it is scaled. Sizes are whole multiples, so every cell stays sharp; only
the rounded edge of the tile is smooth.

Writes glitch-craft-*.png, glitch-craft.svg and glitch-craft.ico next to this script. Needs Pillow.
"""
import io
import os
import struct

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
RADIUS = 0.22
# Size of the picture: the drawing it comes from.
SIZES = {16: 16, 32: 32, 48: 48, 64: 32, 128: 64, 256: 64, 512: 64, 1024: 64}
# Windows also asks for 24 px (a small icon at 150 % scale).
ICO = {16: 16, 24: 24, 32: 32, 48: 48, 64: 32, 256: 64}


def picture(n, cells):
    """The icon at n×n: the drawing with whole cells, cut to a tile with smooth round corners."""
    assert n % cells == 0
    img = drawing(cells).resize((n, n), Image.NEAREST).convert("RGBA")
    s = n * 8
    mask = Image.new("L", (s, s), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, s - 1, s - 1], radius=s * RADIUS, fill=255)
    img.putalpha(mask.resize((n, n), Image.BOX))
    return img


def drawing(cells):
    art = Image.open(os.path.join(HERE, f"cells-{cells}.png")).convert("RGB")
    assert art.size == (cells, cells)
    return art


def svg(cells):
    """Real vectors: a round tile in the colour of the corner, then one path for each other colour,
    made of the runs of equal cells in each row."""
    art = drawing(cells)
    ground = art.getpixel((0, 0))
    paths = {}
    for y in range(cells):
        x = 0
        while x < cells:
            c = art.getpixel((x, y))
            end = x + 1
            while end < cells and art.getpixel((end, y)) == c:
                end += 1
            if c != ground:
                paths.setdefault(c, []).append(f"M{x} {y}h{end - x}v1H{x}z")
            x = end
    body = "".join(
        '<path fill="#%02x%02x%02x" d="%s"/>' % (*c, "".join(d)) for c, d in sorted(paths.items())
    )
    tile = '<rect width="%d" height="%d" rx="%g" fill="#%02x%02x%02x"/>' % (
        cells, cells, cells * RADIUS, *ground
    )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {cells} {cells}">{tile}'
        f'<g shape-rendering="crispEdges">{body}</g></svg>\n'
    )


def bitmap(img):
    """A picture as .ico files keep the small ones: BGRA rows from the bottom, then a 1-bit mask."""
    n = img.width
    rows = img.transpose(Image.FLIP_TOP_BOTTOM)
    r, g, b, a = rows.split()
    head = struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    mask = bytearray()
    for y in range(n):
        line = bytearray((n + 31) // 32 * 4)
        for x in range(n):
            if a.getpixel((x, y)) == 0:
                line[x // 8] |= 0x80 >> (x % 8)
        mask += line
    return head + Image.merge("RGBA", (b, g, r, a)).tobytes() + bytes(mask)


def png(img):
    buf = io.BytesIO()
    img.save(buf, "PNG", optimize=True)
    return buf.getvalue()


def ico():
    frames = [(n, picture(n, c)) for n, c in ICO.items()]
    datas = [png(im) if n >= 256 else bitmap(im) for n, im in frames]
    at = 6 + 16 * len(frames)
    head = struct.pack("<HHH", 0, 1, len(frames))
    for (n, _), data in zip(frames, datas):
        head += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(data), at)
        at += len(data)
    return head + b"".join(datas)


def main():
    for n, cells in SIZES.items():
        with open(os.path.join(HERE, f"glitch-craft-{n}.png"), "wb") as f:
            f.write(png(picture(n, cells)))
    with open(os.path.join(HERE, "glitch-craft.svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write(svg(64))
    with open(os.path.join(HERE, "glitch-craft.ico"), "wb") as f:
        f.write(ico())


if __name__ == "__main__":
    main()
