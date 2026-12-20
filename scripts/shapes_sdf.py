#!/usr/bin/env python3
"""Writes crates/gc-algos/assets/shapes/shapes-sdf.png: the signed distance fields of the
picture shapes (`ICONS` in crates/gc-algos/src/motion/shapes.rs, in the same order).

Most come from the Phosphor icons, "fill" weight (MIT, see assets/shapes/phosphor/LICENSE);
the bat and the pumpkin are drawn here in the same style. Each field is 128 x 128 samples
over [-1.25, 1.25]^2 in shape units (the shape's larger side spans [-1, 1], row 0 at the
top), 16-bit: value = 32768 + distance * 16384 (in steps of 1/1024), negative inside.

Run from the repository root after changing the list (needs numpy, scipy and Pillow):
    python scripts/shapes_sdf.py
"""
import math
import re

import numpy as np
from PIL import Image
from scipy import ndimage

DIR = "crates/gc-algos/assets/shapes"
GRID, EXTENT, COLS = 128, 1.25, 8
# (name in the program, Phosphor icon or None for one drawn below)
ICONS = [
    ("star", "star"), ("sparkle", "sparkle"), ("heart", "heart"), ("moon", "moon"),
    ("drop", "drop"), ("flower", "flower"), ("arrow", "arrow-fat-up"), ("ghost", "ghost"),
    ("skull", "skull"), ("cat", "cat"), ("smiley", "smiley"), ("leaf", "leaf"),
    ("clover", "clover"), ("star4", "star-four"), ("triangle", "triangle"),
    ("diamond", "diamond"), ("hexagon", "hexagon"), ("octagon", "octagon"),
    ("pentagon", "pentagon"), ("bat", None), ("pumpkin", None), ("lightning", "lightning"),
    ("fire", "fire"), ("sun", "sun"), ("cloud", "cloud"), ("note", "music-note"),
    ("crown", "crown"), ("butterfly", "butterfly"), ("paw", "paw-print"), ("spade", "spade"),
    ("club", "club"), ("lotus", "flower-lotus"), ("eye", "eye"), ("spiral", "spiral"),
    ("bone", "bone"), ("bird", "bird"), ("fish", "fish"), ("comet", "shooting-star"),
]

TOK = re.compile(r"[MmLlHhVvCcSsQqTtAaZz]|-?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?")


def _arc(p0, rx, ry, phi, large, sweep, p1, out):
    x1, y1 = p0
    x2, y2 = p1
    if rx == 0 or ry == 0:
        out.append(p1)
        return
    rx, ry = abs(rx), abs(ry)
    c, s = math.cos(math.radians(phi)), math.sin(math.radians(phi))
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    xp, yp = c * dx + s * dy, -s * dx + c * dy
    lam = xp * xp / (rx * rx) + yp * yp / (ry * ry)
    if lam > 1:
        rx, ry = rx * math.sqrt(lam), ry * math.sqrt(lam)
    num = rx * rx * ry * ry - rx * rx * yp * yp - ry * ry * xp * xp
    den = rx * rx * yp * yp + ry * ry * xp * xp
    k = math.sqrt(max(0.0, num / den)) if den else 0.0
    if large == sweep:
        k = -k
    cxp, cyp = k * rx * yp / ry, -k * ry * xp / rx
    cx = c * cxp - s * cyp + (x1 + x2) / 2
    cy = s * cxp + c * cyp + (y1 + y2) / 2

    def ang(ux, uy, vx, vy):
        a = math.atan2(ux * vy - uy * vx, ux * vx + uy * vy)
        return a

    t1 = ang(1, 0, (xp - cxp) / rx, (yp - cyp) / ry)
    dt = ang((xp - cxp) / rx, (yp - cyp) / ry, (-xp - cxp) / rx, (-yp - cyp) / ry)
    if not sweep and dt > 0:
        dt -= 2 * math.pi
    elif sweep and dt < 0:
        dt += 2 * math.pi
    n = max(4, int(abs(dt) * max(rx, ry) / 0.5))
    for i in range(1, n + 1):
        t = t1 + dt * i / n
        ex, ey = rx * math.cos(t), ry * math.sin(t)
        out.append((c * ex - s * ey + cx, s * ex + c * ey + cy))


def _cubic(p0, p1, p2, p3, out, n=24):
    for i in range(1, n + 1):
        t = i / n
        u = 1 - t
        out.append(
            (
                u**3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t**3 * p3[0],
                u**3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t**3 * p3[1],
            )
        )


def polygons(d):
    """Flatten a path into closed polygons (lists of (x, y))."""
    toks = TOK.findall(d)
    i = 0
    polys, cur = [], []
    pos = (0.0, 0.0)
    start = pos
    cmd = None
    last_ctrl = None

    def num():
        nonlocal i
        v = float(toks[i])
        i += 1
        return v

    while i < len(toks):
        if re.match(r"[A-Za-z]", toks[i]):
            cmd = toks[i]
            i += 1
        rel = cmd.islower()
        C = cmd.upper()
        ox, oy = pos if rel else (0.0, 0.0)
        if C == "Z":
            if cur:
                polys.append(cur)
            cur = []
            pos = start
            last_ctrl = None
            continue
        if C == "M":
            if cur:
                polys.append(cur)
            pos = (ox + num(), oy + num())
            start = pos
            cur = [pos]
            cmd = "l" if rel else "L"
            last_ctrl = None
        elif C == "L":
            pos = (ox + num(), oy + num())
            cur.append(pos)
            last_ctrl = None
        elif C == "H":
            pos = ((pos[0] if rel else 0.0) + num(), pos[1])
            cur.append(pos)
            last_ctrl = None
        elif C == "V":
            pos = (pos[0], (pos[1] if rel else 0.0) + num())
            cur.append(pos)
            last_ctrl = None
        elif C == "C":
            p1 = (ox + num(), oy + num())
            p2 = (ox + num(), oy + num())
            p3 = (ox + num(), oy + num())
            _cubic(pos, p1, p2, p3, cur)
            last_ctrl, pos = p2, p3
        elif C == "S":
            p1 = (2 * pos[0] - last_ctrl[0], 2 * pos[1] - last_ctrl[1]) if last_ctrl else pos
            p2 = (ox + num(), oy + num())
            p3 = (ox + num(), oy + num())
            _cubic(pos, p1, p2, p3, cur)
            last_ctrl, pos = p2, p3
        elif C in "QT":
            if C == "Q":
                q = (ox + num(), oy + num())
            else:
                q = (2 * pos[0] - last_ctrl[0], 2 * pos[1] - last_ctrl[1]) if last_ctrl else pos
            p3 = (ox + num(), oy + num())
            p1 = (pos[0] + 2 / 3 * (q[0] - pos[0]), pos[1] + 2 / 3 * (q[1] - pos[1]))
            p2 = (p3[0] + 2 / 3 * (q[0] - p3[0]), p3[1] + 2 / 3 * (q[1] - p3[1]))
            _cubic(pos, p1, p2, p3, cur)
            last_ctrl, pos = q, p3
        elif C == "A":
            rx, ry, phi = num(), num(), num()
            large, sweep = int(num()), int(num())
            p1 = (ox + num(), oy + num())
            _arc(pos, rx, ry, phi, large, sweep, p1, cur)
            pos = p1
            last_ctrl = None
        else:
            raise ValueError(cmd)
    if cur:
        polys.append(cur)
    return polys


def mask(polys, n, x0, y0, side):
    """Nonzero fill on an n x n grid covering [x0, x0+side] x [y0, y0+side] (pixel centres)."""
    edges = []
    for poly in polys:
        for a, b in zip(poly, poly[1:] + poly[:1]):
            if a[1] != b[1]:
                edges.append((a[0], a[1], b[0], b[1]))
    e = np.array(edges, dtype=np.float64)
    ax, ay, bx, by = e.T
    out = np.zeros((n, n), dtype=bool)
    xs = x0 + (np.arange(n) + 0.5) * side / n
    for r in range(n):
        y = y0 + (r + 0.5) * side / n
        up = (ay <= y) & (by > y)
        down = (by <= y) & (ay > y)
        sel = up | down
        if not sel.any():
            continue
        t = (y - ay[sel]) / (by[sel] - ay[sel])
        cx = ax[sel] + t * (bx[sel] - ax[sel])
        w = np.where(up[sel], 1, -1)
        order = np.argsort(cx)
        cx, w = cx[order], w[order]
        wind = np.cumsum(w)
        # Inside between crossing k and k+1 where the winding after k is non-zero.
        idx = np.searchsorted(cx, xs, side="right")
        inside = np.zeros(n, dtype=bool)
        ok = idx > 0
        inside[ok] = wind[idx[ok] - 1] != 0
        out[r] = inside
    return out


def bbox(polys):
    pts = np.array([p for poly in polys for p in poly])
    return pts.min(0), pts.max(0)


def soften(m, r_px):
    """Rounds the convex and the concave corners of a mask by `r_px` fine pixels."""
    if r_px <= 0:
        return m
    edt = ndimage.distance_transform_edt
    m = edt(~(edt(m) > r_px)) <= r_px  # opening: erode, dilate
    m = edt(edt(~m) <= r_px) > r_px  # closing: dilate, erode
    return m


def sdf_polys(outer, holes, grid, extent, hi=2048, round_=0.0, separate=True):
    """The SDF on a `grid` x `grid` sampling of [-extent, extent]^2 in shape units (the
    shape's larger side spans [-1, 1]), row 0 at the top; negative inside. `outer` polygons
    are united one by one (`separate`) or filled together with the nonzero rule (an SVG
    path, whose holes are subpaths wound the other way); `holes` are cut out; corners are
    rounded by `round_` shape units."""
    lo, hi_ = bbox(outer)
    c = (lo + hi_) / 2
    half = (hi_ - lo).max() / 2
    side = half * 2 * extent
    org = (c[0] - side / 2, c[1] - side / 2)
    if separate:
        m = np.zeros((hi, hi), dtype=bool)
        for poly in outer:
            m |= mask([poly], hi, org[0], org[1], side)
    else:
        m = mask(outer, hi, org[0], org[1], side)
    for poly in holes:
        m &= ~mask([poly], hi, org[0], org[1], side)
    px = side / hi / half  # shape units per fine pixel
    m = soften(m, round_ / px)
    d_out = ndimage.distance_transform_edt(~m) * px
    d_in = ndimage.distance_transform_edt(m) * px
    d = np.where(m, -(d_in - 0.5 * px), d_out - 0.5 * px)
    step = hi // grid
    return d[step // 2 :: step, step // 2 :: step][:grid, :grid]


def ellipse(cx, cy, rx, ry, n=96, ccw=True):
    pts = [(cx + rx * math.cos(2 * math.pi * k / n), cy + ry * math.sin(2 * math.pi * k / n)) for k in range(n)]
    return pts if ccw else pts[::-1]


def mirror(half):
    """A polygon from its right half (top centre → bottom centre)."""
    left = [(256 - x, y) for x, y in reversed(half[1:-1])]
    return half + left


def bat():
    h = [(128, 108)]
    _cubic(h[-1], (133, 98), (138, 84), (142, 66), h, 8)  # ear
    _cubic(h[-1], (147, 80), (150, 92), (154, 104), h, 8)
    _cubic(h[-1], (170, 76), (206, 60), (248, 82), h, 20)  # the wing arches to its tip
    _cubic(h[-1], (244, 112), (238, 140), (238, 166), h, 16)  # down the wing edge
    _arc(h[-1], 25, 25, 0, 0, 1, (202, 150), h)  # scallops
    _arc(h[-1], 25, 25, 0, 0, 1, (170, 164), h)
    _arc(h[-1], 22, 22, 0, 0, 1, (149, 150), h)
    _cubic(h[-1], (148, 170), (142, 186), (136, 196), h, 10)
    h.append((128, 206))
    return [mirror(h)], []


def pumpkin():
    outer = [
        ellipse(128, 150, 50, 80),
        ellipse(90, 152, 62, 74),
        ellipse(166, 152, 62, 74),
    ]
    stem = []
    _cubic((120, 80), (118, 62), (124, 46), (140, 34), stem, 10)
    stem += [(152, 44)]
    _cubic(stem[-1], (140, 54), (136, 66), (138, 80), stem, 10)
    outer.append(stem)
    eye = lambda cx: [(cx - 20, 142), (cx + 20, 142), (cx, 112)]
    mouth = [(82, 168), (98, 166), (106, 178), (118, 166), (138, 166), (150, 178), (158, 166), (174, 168),
             (166, 190), (150, 200), (128, 204), (106, 200), (90, 190)]
    return outer, [eye(100), eye(156), mouth]


def main():
    rows = (len(ICONS) + COLS - 1) // COLS
    atlas = np.full((rows * GRID, COLS * GRID), 65535, dtype=np.uint16)
    for i, (name, icon) in enumerate(ICONS):
        if icon:
            svg = open(f"{DIR}/phosphor/{icon}-fill.svg", encoding="utf8").read()
            outer = polygons(re.search(r' d="([^"]+)"', svg).group(1))
            d = sdf_polys(outer, [], GRID, EXTENT, separate=False)
        else:
            outer, holes = {"bat": bat, "pumpkin": pumpkin}[name]()
            d = sdf_polys(outer, holes, GRID, EXTENT, round_=0.035)
        # Steps of 1/1024 (the low bits stay zero: the file packs to less than half).
        v = np.clip(32768 + np.round(d * 1024) * 16, 0, 65535).astype(np.uint16)
        r, c = divmod(i, COLS)
        atlas[r * GRID : (r + 1) * GRID, c * GRID : (c + 1) * GRID] = v
        print(name)
    Image.fromarray(atlas).save(f"{DIR}/shapes-sdf.png", optimize=True)


if __name__ == "__main__":
    main()
