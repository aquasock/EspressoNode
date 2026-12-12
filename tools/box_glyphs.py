#!/usr/bin/env python3
"""Design U+2500-series box-drawing glyphs for a 7x10 dot-matrix cell.

Lumen carries no box characters, so these are new artwork. They are addressed at
the real Unicode codepoints rather than at CP437-style high bytes, because a
terminal that receives U+2500 has a chance of drawing something sensible where a
private byte would be rejected outright.

The one rule that matters
-------------------------
Text glyphs in the Lumen table keep their ink in columns 1..5, leaving columns 0
and 6 as side bearing. A rule built from those glyphs is therefore dashed: five
dots on, two off, at every cell boundary. Box glyphs must be FULL BLEED -- ink
in column 0 and column 6 for horizontals, row 0 and row 9 for verticals -- or
adjacent cells cannot join. That is why these are a separate table and not an
extension of the Lumen one.

Usage
-----
    tools/box_glyphs.py                     # writes ci-artifacts/box-glyphs.png
    tools/box_glyphs.py --scale 16 --out /tmp/b.png
"""

import argparse
import os
import re
import sys

from PIL import Image, ImageDraw, ImageFont

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

CW, CH = 7, 10          # cell, same as font_lumen.rs
HROW = 5                # row the light horizontal rule sits on
VCOL = 3                # column the light vertical rule sits on
HHEAVY = (4, 5)         # rows covered by a heavy horizontal
VHEAVY = (2, 3)         # columns covered by a heavy vertical
DBL_H = (3, 6)          # rows of the two double-line horizontals
DBL_V = (2, 4)          # columns of the two double-line verticals


def blank():
    return [[0] * CW for _ in range(CH)]


def hline(g, rows, c0=0, c1=CW - 1):
    for r in rows:
        for c in range(c0, c1 + 1):
            g[r][c] = 1


def vline(g, cols, r0=0, r1=CH - 1):
    for c in cols:
        for r in range(r0, r1 + 1):
            g[r][c] = 1


def fill(g, r0, r1, c0, c1):
    for r in range(r0, r1 + 1):
        for c in range(c0, c1 + 1):
            g[r][c] = 1


# --- light lines and their joins ---------------------------------------

def light(name):
    g = blank()
    if name == "h":
        hline(g, [HROW])
    elif name == "v":
        vline(g, [VCOL])
    elif name == "dr":       # down and right  ┌
        hline(g, [HROW], VCOL, CW - 1); vline(g, [VCOL], HROW, CH - 1)
    elif name == "dl":       # down and left   ┐
        hline(g, [HROW], 0, VCOL); vline(g, [VCOL], HROW, CH - 1)
    elif name == "ur":       # up and right    └
        hline(g, [HROW], VCOL, CW - 1); vline(g, [VCOL], 0, HROW)
    elif name == "ul":       # up and left     ┘
        hline(g, [HROW], 0, VCOL); vline(g, [VCOL], 0, HROW)
    elif name == "vr":       # vertical + right  ├
        vline(g, [VCOL]); hline(g, [HROW], VCOL, CW - 1)
    elif name == "vl":       # vertical + left   ┤
        vline(g, [VCOL]); hline(g, [HROW], 0, VCOL)
    elif name == "hd":       # horizontal + down  ┬
        hline(g, [HROW]); vline(g, [VCOL], HROW, CH - 1)
    elif name == "hu":       # horizontal + up    ┴
        hline(g, [HROW]); vline(g, [VCOL], 0, HROW)
    elif name == "cross":
        hline(g, [HROW]); vline(g, [VCOL])
    return g


# --- heavy lines -------------------------------------------------------
#
# Two dots wide, and there are only ten rows to work with. The heavy pair is
# offset one dot from the light rule so a light and a heavy line on adjacent
# rows do not collide, which is why HHEAVY is (4,5) and not (5,6).

def heavy(name):
    g = blank()
    if name == "h":
        hline(g, HHEAVY)
    elif name == "v":
        vline(g, VHEAVY)
    elif name == "dr":
        hline(g, HHEAVY, VHEAVY[0], CW - 1); vline(g, VHEAVY, HHEAVY[0], CH - 1)
    elif name == "dl":
        hline(g, HHEAVY, 0, VHEAVY[1]); vline(g, VHEAVY, HHEAVY[0], CH - 1)
    elif name == "ur":
        hline(g, HHEAVY, VHEAVY[0], CW - 1); vline(g, VHEAVY, 0, HHEAVY[1])
    elif name == "ul":
        hline(g, HHEAVY, 0, VHEAVY[1]); vline(g, VHEAVY, 0, HHEAVY[1])
    elif name == "vr":
        vline(g, VHEAVY); hline(g, HHEAVY, VHEAVY[0], CW - 1)
    elif name == "vl":
        vline(g, VHEAVY); hline(g, HHEAVY, 0, VHEAVY[1])
    elif name == "hd":
        hline(g, HHEAVY); vline(g, VHEAVY, HHEAVY[0], CH - 1)
    elif name == "hu":
        hline(g, HHEAVY); vline(g, VHEAVY, 0, HHEAVY[1])
    elif name == "cross":
        hline(g, HHEAVY); vline(g, VHEAVY)
    return g


# --- double lines ------------------------------------------------------
#
# Two rules with a one-dot gap. In ten rows that leaves the gap on a single row,
# which is the tightest thing in this whole set and the reason it is worth
# looking at rather than assuming it works.

def double(name):
    g = blank()
    if name == "h":
        hline(g, DBL_H)
    elif name == "v":
        vline(g, DBL_V)
    elif name == "dr":       # ╔
        hline(g, (DBL_H[0],), DBL_V[0], CW - 1)
        hline(g, (DBL_H[1],), DBL_V[1], CW - 1)
        vline(g, (DBL_V[0],), DBL_H[0], CH - 1)
        vline(g, (DBL_V[1],), DBL_H[1], CH - 1)
    elif name == "dl":       # ╗
        hline(g, (DBL_H[0],), 0, DBL_V[1])
        hline(g, (DBL_H[1],), 0, DBL_V[0])
        vline(g, (DBL_V[0],), DBL_H[1], CH - 1)
        vline(g, (DBL_V[1],), DBL_H[0], CH - 1)
    elif name == "ur":       # ╚
        hline(g, (DBL_H[0],), DBL_V[0], CW - 1)
        hline(g, (DBL_H[1],), DBL_V[1], CW - 1)
        vline(g, (DBL_V[0],), 0, DBL_H[1])
        vline(g, (DBL_V[1],), 0, DBL_H[0])
    elif name == "ul":       # ╝
        hline(g, (DBL_H[0],), 0, DBL_V[1])
        hline(g, (DBL_H[1],), 0, DBL_V[0])
        vline(g, (DBL_V[0],), 0, DBL_H[1])
        vline(g, (DBL_V[1],), 0, DBL_H[0])
    elif name == "vr":       # ╠
        vline(g, DBL_V)
        hline(g, (DBL_H[0],), DBL_V[0], CW - 1)
        hline(g, (DBL_H[1],), DBL_V[1], CW - 1)
    elif name == "vl":       # ╣
        vline(g, DBL_V)
        hline(g, (DBL_H[0],), 0, DBL_V[1])
        hline(g, (DBL_H[1],), 0, DBL_V[0])
    elif name == "hd":       # ╦
        hline(g, DBL_H)
        vline(g, (DBL_V[0],), DBL_H[0], CH - 1)
        vline(g, (DBL_V[1],), DBL_H[1], CH - 1)
    elif name == "hu":       # ╩
        hline(g, DBL_H)
        vline(g, (DBL_V[0],), 0, DBL_H[1])
        vline(g, (DBL_V[1],), 0, DBL_H[0])
    elif name == "cross":    # ╬
        hline(g, DBL_H); vline(g, DBL_V)
        g[DBL_H[0]][DBL_V[0]] = 0; g[DBL_H[0]][DBL_V[1]] = 0
        g[DBL_H[1]][DBL_V[0]] = 0; g[DBL_H[1]][DBL_V[1]] = 0
    return g


def block(name):
    g = blank()
    if name == "full":
        fill(g, 0, CH - 1, 0, CW - 1)
    elif name == "upper":
        fill(g, 0, 4, 0, CW - 1)
    elif name == "lower":
        fill(g, 5, CH - 1, 0, CW - 1)
    elif name == "left":
        fill(g, 0, CH - 1, 0, 3)
    elif name == "right":
        fill(g, 0, CH - 1, 4, CW - 1)
    elif name == "shade25":
        for r in range(CH):
            for c in range(CW):
                if c % 2 == 0 and r % 2 == 0:
                    g[r][c] = 1
    elif name == "shade50":
        for r in range(CH):
            for c in range(CW):
                if (c + r) % 2 == 0:
                    g[r][c] = 1
    elif name == "shade75":
        for r in range(CH):
            for c in range(CW):
                if not (c % 2 == 0 and r % 2 == 0):
                    g[r][c] = 1
    return g


SET = [
    (0x2500, "\u2500", "light horizontal", light("h")),
    (0x2502, "\u2502", "light vertical", light("v")),
    (0x250C, "\u250C", "down and right", light("dr")),
    (0x2510, "\u2510", "down and left", light("dl")),
    (0x2514, "\u2514", "up and right", light("ur")),
    (0x2518, "\u2518", "up and left", light("ul")),
    (0x251C, "\u251C", "vertical, right", light("vr")),
    (0x2524, "\u2524", "vertical, left", light("vl")),
    (0x252C, "\u252C", "horiz, down", light("hd")),
    (0x2534, "\u2534", "horiz, up", light("hu")),
    (0x253C, "\u253C", "cross", light("cross")),
    (0x2501, "\u2501", "heavy horizontal", heavy("h")),
    (0x2503, "\u2503", "heavy vertical", heavy("v")),
    (0x250F, "\u250F", "heavy down-right", heavy("dr")),
    (0x2513, "\u2513", "heavy down-left", heavy("dl")),
    (0x2517, "\u2517", "heavy up-right", heavy("ur")),
    (0x251B, "\u251B", "heavy up-left", heavy("ul")),
    (0x2523, "\u2523", "heavy vert, right", heavy("vr")),
    (0x252B, "\u252B", "heavy vert, left", heavy("vl")),
    (0x2533, "\u2533", "heavy horiz, down", heavy("hd")),
    (0x253B, "\u253B", "heavy horiz, up", heavy("hu")),
    (0x254B, "\u254B", "heavy cross", heavy("cross")),
    (0x2550, "\u2550", "double horizontal", double("h")),
    (0x2551, "\u2551", "double vertical", double("v")),
    (0x2554, "\u2554", "double down-right", double("dr")),
    (0x2557, "\u2557", "double down-left", double("dl")),
    (0x255A, "\u255A", "double up-right", double("ur")),
    (0x255D, "\u255D", "double up-left", double("ul")),
    (0x2560, "\u2560", "double vert, right", double("vr")),
    (0x2563, "\u2563", "double vert, left", double("vl")),
    (0x2566, "\u2566", "double horiz, down", double("hd")),
    (0x2569, "\u2569", "double horiz, up", double("hu")),
    (0x256C, "\u256C", "double cross", double("cross")),
    (0x2588, "\u2588", "full block", block("full")),
    (0x2580, "\u2580", "upper half", block("upper")),
    (0x2584, "\u2584", "lower half", block("lower")),
    (0x258C, "\u258C", "left half", block("left")),
    (0x2590, "\u2590", "right half", block("right")),
    (0x2591, "\u2591", "shade 25%", block("shade25")),
    (0x2592, "\u2592", "shade 50%", block("shade50")),
    (0x2593, "\u2593", "shade 75%", block("shade75")),
]


# --- rendering ---------------------------------------------------------

MONO = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"


def _font(size):
    for cand in (MONO, "/usr/share/fonts/TTF/DejaVuSansMono.ttf"):
        if os.path.exists(cand):
            return ImageFont.truetype(cand, size)
    return ImageFont.load_default()


def rasterise_reference(code, size=12, baseline=9, threshold=110):
    """A real font's own glyph for the same codepoint, forced into our cell.

    This is the honest comparison. It answers "what does the character look like
    when a font that actually contains it draws it at our cell size?", which is
    the thing a terminal would do, rather than comparing against our idealised
    sketch and calling the difference a win.
    """
    f = _font(size)
    img = Image.new("L", (CW, CH), 0)
    ImageDraw.Draw(img).text((0, baseline), chr(code), font=f, fill=255, anchor="ls")
    return [[1 if img.getpixel((c, r)) > threshold else 0 for c in range(CW)] for r in range(CH)]


def draw_cell(d, x, y, g, scale, ink, off, outline=None):
    for r in range(CH):
        for c in range(CW):
            gx, gy = x + c * scale, y + r * scale
            d.rectangle([gx, gy, gx + scale - 1, gy + scale - 1],
                        fill=ink if g[r][c] else off)
    if outline:
        d.rectangle([x - 1, y - 1, x + CW * scale, y + CH * scale], outline=outline)


def draw_text_row(d, x, y, s, g, scale, ink, off):
    """Draws a string of our glyphs as one continuous row of cells."""
    for i, ch in enumerate(s):
        code = ord(ch)
        g2 = next((gg for cc, _, _, gg in SET if cc == code), None)
        if g2 is None:
            continue
        cx = x + i * CW * scale
        for r in range(CH):
            for c in range(CW):
                gx, gy = cx + c * scale, y + r * scale
                d.rectangle([gx, gy, gx + scale - 1, gy + scale - 1],
                            fill=ink if g2[r][c] else off)


LUMEN = os.path.join(REPO, "kernel", "src", "drivers", "font_lumen.rs")


def load_lumen():
    """The committed text table, so the demo shows real text beside real rules.

    Parsed rather than imported for the same reason font_sheet.py parses it: the
    authority is the file the firmware compiles, and a demo that used a different
    font would not answer "what will the screen look like?".
    """
    text = open(LUMEN).read()
    body = text[text.index("pub static FONT"):]
    table = {}
    for line in body.splitlines():
        mc = re.search(r"/\*\s*0x([0-9A-Fa-f]{2})", line)
        mr = re.search(r"\[([0-9A-Fa-fx,\s]+)\]\s*,?\s*$", line)
        if not (mc and mr):
            continue
        code = int(mc.group(1), 16)
        table[code] = [int(v, 16) for v in re.findall(r"0x([0-9A-Fa-f]{2})", mr.group(1))]
    return table


def cell_of(ch, lumen):
    """A 2D grid for this character, from our box table or the Lumen table.

    The two tables store different things: ours are grids of 0/1, Lumen's are
    one byte of bitmask per row with bit 6 as the leftmost of seven columns.
    Unpacking Lumen here keeps every caller working in one representation.
    """
    code = ord(ch)
    for cc, _, _, g in SET:
        if cc == code:
            return g
    bits = lumen.get(code)
    if bits is None:
        return None
    return [[1 if bits[r] & (1 << (CW - 1 - c)) else 0 for c in range(CW)] for r in range(CH)]


def draw_line(d, x, y, s, lumen, scale, ink, off, box_ink=None):
    """Draws one screen line: box glyphs in one colour, text glyphs in another."""
    for i, ch in enumerate(s):
        g = cell_of(ch, lumen)
        if g is None:
            continue
        is_box = ord(ch) > 0x7E
        col = (box_ink or ink) if is_box else ink
        cx = x + i * CW * scale
        for r in range(CH):
            for c in range(CW):
                gx, gy = cx + c * scale, y + r * scale
                d.rectangle([gx, gy, gx + scale - 1, gy + scale - 1],
                            fill=col if g[r][c] else off)


def render(out, scale=16):
    ink = (150, 255, 170)
    boxink = (120, 210, 255)
    off = (22, 28, 22)
    grid = (30, 40, 32)
    grey = (115, 125, 115)
    white = (230, 240, 230)
    accent = (255, 200, 120)

    f_h1 = _font(26)
    f_h2 = _font(15)
    f_lab = _font(14)
    f_sm = _font(12)
    f_tiny = _font(11)

    lumen = load_lumen()

    cols = 11
    n = len(SET)
    rows = (n + cols - 1) // cols
    pw = CW * scale + 22
    ph = CH * scale + 48
    margin = 48

    grid_h = rows * ph
    cmp_h = 150
    demo_scale = 4
    demo_h = 7 * CH * demo_scale + 90

    W = margin * 2 + cols * pw
    H = margin + 120 + grid_h + cmp_h + demo_h + 140

    img = Image.new("RGB", (W, H), (8, 10, 8))
    d = ImageDraw.Draw(img)

    d.text((margin, margin - 6), "U+2500 box drawing — designed for a 7x10 dot cell", font=f_h1, fill=ink)
    d.text((margin, margin + 30),
           "New artwork, full bleed: horizontals touch columns 0 and 6, verticals touch rows 0 and 9.",
           font=f_h2, fill=grey)
    d.text((margin, margin + 52),
           "Real Unicode codepoints. Lumen contains none of these — they are ours, addressed where a terminal expects them.",
           font=f_h2, fill=grey)
    d.text((margin, margin + 80),
           "Light rule: row 5, column 3.  Heavy: two dots wide.  Double: two rules, one-dot gap.",
           font=f_sm, fill=accent)

    y0 = margin + 120
    for i, (code, ch, name, g) in enumerate(SET):
        cx = margin + (i % cols) * pw
        cy = y0 + (i // cols) * ph
        draw_cell(d, cx, cy, g, scale, ink, off, outline=grid)
        d.text((cx, cy + CH * scale + 5), f"{ch}  U+{code:04X}", font=f_lab, fill=white)
        d.text((cx, cy + CH * scale + 23), name, font=f_tiny, fill=grey)

    # ---- our glyph vs the font's own glyph --------------------------
    cy = y0 + grid_h + 30
    d.text((margin, cy), "Same codepoint: our design vs a real font forced into the same cell", font=f_h2, fill=ink)
    d.text((margin, cy + 20),
           "Left is our sketch. Right is DejaVu Sans Mono at 12px — what a font that contains the character produces here.",
           font=f_tiny, fill=grey)
    cy += 46

    sample = [0x2500, 0x2502, 0x250C, 0x2518, 0x253C, 0x2550, 0x2554, 0x2588]
    sc = 8
    step = CW * sc * 2 + 34
    for i, code in enumerate(sample):
        ours = next(g for cc, _, _, g in SET if cc == code)
        ref = rasterise_reference(code)
        cx = margin + i * step
        draw_cell(d, cx, cy, ours, sc, ink, off, outline=(40, 60, 42))
        d.text((cx, cy + CH * sc + 4), f"U+{code:04X}", font=f_tiny, fill=white)
        rx = cx + CW * sc + 10
        draw_cell(d, rx, cy, ref, sc, accent, off, outline=(60, 50, 30))
        d.text((rx, cy + CH * sc + 4), chr(code), font=f_tiny, fill=accent)

    # ---- the payoff: a frame with real text inside ------------------
    cy = y0 + grid_h + cmp_h + 40
    d.text((margin, cy), "As a frame at 24 columns — the panel's width — with real Lumen text inside", font=f_h2, fill=ink)
    d.text((margin, cy + 20),
           "Rules are blue, text is green. The rule sits on row 5; text baseline is row 8, so they never collide.",
           font=f_tiny, fill=grey)
    cy += 44

    # Built from padded content rather than typed by hand: every line has to be
    # exactly 24 cells or the right edge lands one column out of step with the
    # left, which is precisely the kind of error this sheet exists to catch.
    L, R, T, B = "\u2502", "\u2502", "\u2500", "\u2500"
    H24 = T * 22

    def row(text):
        return L + text[:22].ljust(22) + R

    demo = [
        "\u250C" + H24 + "\u2510",
        row(""),
        row(" ESPRESSO NODE 0.2.0"),
        row(" 7c:0c:5f  ready"),
        "\u251C" + H24 + "\u2524",
        row(" ble wifi ssh seat0"),
        "\u2514" + H24 + "\u2518",
    ]
    for ri, line in enumerate(demo):
        draw_line(d, margin, cy + ri * CH * demo_scale, line, lumen, demo_scale, ink, off, boxink)

    # double-line frame beside it
    dx = margin + 25 * CW * demo_scale
    d.text((dx, cy - 22), "double-line", font=f_tiny, fill=grey)
    demo2 = [
        "\u2554" + "\u2550" * 12 + "\u2557",
        "\u2551" + " " * 12 + "\u2551",
        "\u2551" + " seat0 up   "[:12].ljust(12) + "\u2551",
        "\u255A" + "\u2550" * 12 + "\u255D",
    ]
    for ri, line in enumerate(demo2):
        draw_line(d, dx, cy + 6 + ri * CH * demo_scale, line, lumen, demo_scale, ink, off, boxink)

    d.text((margin, H - margin - 20),
           "tools/box_glyphs.py — left of the comparison is design intent; right is the reality check.",
           font=f_tiny, fill=(70, 80, 70))

    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
    img.save(out)
    return W, H



# --- Rust table emission -----------------------------------------------

HEADER = """/// Box-drawing glyphs for the 7x10 cell, addressed at their real Unicode
/// codepoints.
///
/// Generated by tools/box_glyphs.py. Do not edit by hand: run the tool instead,
/// because a hand edit cannot be reproduced and the sheet the operator approved
/// would no longer describe what ships.
///
/// These are new artwork, not part of the Lumen typeface -- the face carries no
/// U+2500-series codepoints at all, so nothing here is derived from it and
/// THIRD_PARTY.md's attribution of the Lumen table does not extend to this file.
///
/// Why a separate table
/// --------------------
/// Lumen's text glyphs keep their ink inside columns 1..5 and leave columns 0
/// and 6 as side bearing. A rule built from them is therefore dashed -- five
/// dots on, two off -- at every cell boundary. Every glyph here is FULL BLEED:
/// horizontal rules reach column 0 and column 6, vertical rules reach row 0 and
/// row 9, so adjacent cells join. Mixing the two in one table would put the
/// bleed rule and the bearing rule side by side with nothing to distinguish
/// them, which is why this is its own array with its own lookup.
///
/// Layout: best-fit by codepoint, {n} entries. Rows: bit 6 is the leftmost of
/// the seven columns, matching font_lumen.rs exactly so one unpacker serves both.
"""


def emit_rust(path):
    glyphs = sorted(SET, key=lambda s: s[0])
    out = [HEADER.format(n=len(glyphs)).rstrip()]
    out.append(f"pub const BOX_FIRST: u16 = 0x{glyphs[0][0]:04X};")
    out.append(f"pub const BOX_LAST: u16 = 0x{glyphs[-1][0]:04X};")
    out.append("")
    out.append(f"pub static BOX: [(u16, [u8; {CH}]); {len(glyphs)}] = [")
    for code, ch, name, g in glyphs:
        rows = [sum(1 << (CW - 1 - c) for c in range(CW) if g[r][c]) for r in range(CH)]
        body = ", ".join(f"0x{r:02x}" for r in rows)
        out.append(f"    (0x{code:04X}, [{body}]), // {ch}  {name}")
    out.append("];")
    with open(path, "w") as f:
        f.write("\n".join(out) + "\n")
    return path, len(glyphs)



# --- banner preview ----------------------------------------------------

PANELTERM = os.path.join(REPO, "kernel", "src", "drivers", "panelterm.rs")


def load_welcome():
    """Reads WELCOME out of panelterm.rs and decodes its Rust escapes.

    Parsed rather than duplicated: the string that ships is the one the firmware
    compiles, so a preview that disagreed with it would be a picture of something
    that does not exist. This is the same rule font_sheet.py follows for the
    glyph table.
    """
    import re as _re

    src = open(PANELTERM).read()
    m = _re.search(r'const WELCOME: &str = "\\\n(.*?)";', src, _re.S)
    if not m:
        raise SystemExit("could not find WELCOME in panelterm.rs")
    body = m.group(1)
    out = []
    i = 0
    while i < len(body):
        if body.startswith("\\u{", i):
            end = body.index("}", i)
            out.append(chr(int(body[i + 3:end], 16)))
            i = end + 1
        elif body.startswith("\\n", i):
            out.append("\n")
            i += 2
        elif body[i] == "\\" and i + 1 < len(body) and body[i + 1] == "\n":
            i += 2
        else:
            out.append(body[i])
            i += 1
    return "".join(out)


def render_banner(out, scale=9):
    lumen = load_lumen()
    text = load_welcome()
    lines = [ln for ln in text.split("\n")]

    ink = (150, 255, 170)
    boxink = (120, 210, 255)
    off = (22, 28, 22)
    grey = (115, 125, 115)
    white = (230, 240, 230)
    f_h1 = _font(24)
    f_sm = _font(13)
    f_tiny = _font(11)

    margin = 44
    nrows = len(lines)
    W = margin * 2 + max(24, max(len(l) for l in lines)) * CW * scale
    H = margin * 2 + 96 + nrows * CH * scale + 40

    img = Image.new("RGB", (W, H), (8, 10, 8))
    d = ImageDraw.Draw(img)
    d.text((margin, margin - 6), "Welcome banner as the panel will draw it", font=f_h1, fill=ink)
    d.text((margin, margin + 26),
           "Parsed out of WELCOME in panelterm.rs, drawn with the real Lumen and box tables.",
           font=f_sm, fill=grey)
    d.text((margin, margin + 48),
           f"{nrows} lines, {max(len(l) for l in lines)} columns wide (the grid is 24).",
           font=f_tiny, fill=grey)

    y = margin + 84
    for ri, line in enumerate(lines):
        draw_line(d, margin, y + ri * CH * scale, line, lumen, scale, ink, off, boxink)

    d.text((margin, H - margin - 14),
           "tools/box_glyphs.py --banner", font=f_tiny, fill=(70, 80, 70))
    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
    img.save(out)
    return W, H, nrows, max(len(l) for l in lines)



def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", default=os.path.join(REPO, "ci-artifacts", "box-glyphs.png"))
    ap.add_argument("--scale", type=int, default=16)
    ap.add_argument("--emit-rust", metavar="PATH",
                    help="write kernel/src/drivers/font_box.rs instead of the sheet")
    ap.add_argument("--banner", action="store_true",
                    help="preview the WELCOME banner from panelterm.rs")
    ap.add_argument("--banner-out", default=os.path.join(REPO, "ci-artifacts", "welcome-banner.png"))
    args = ap.parse_args()

    if args.banner:
        w, h, nrows, cols = render_banner(args.banner_out, args.scale)
        print(f"wrote {args.banner_out} ({w}x{h}, {nrows} lines, {cols} cols)")
        return 0

    if args.emit_rust:
        path, n = emit_rust(args.emit_rust)
        print(f"wrote {path} ({n} glyphs)")
        return 0

    w, h = render(args.out, args.scale)
    print(f"wrote {args.out} ({w}x{h}, {len(SET)} glyphs, cell {CW}x{CH})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
