#!/usr/bin/env python3
"""Render every glyph in the committed Lumen table as a labelled sheet.

The firmware draws text from `kernel/src/drivers/font_lumen.rs`, not from a font
file, so the question "what can I actually put on the glass?" can only be
answered from that table. This script reads it and draws it, which is the point:
the sheet is evidence about the firmware rather than an illustration of the
typeface the firmware was generated from.

It parses the table rather than importing it, because there is nothing to
import -- the table is Rust source. Two facts are taken from the file itself
instead of being assumed: the cell height and width come from `FONT_CELL_H` and
`FONT_CELL_W`, and the codepoint of each glyph comes from the `/* 0xNN */`
comment on its line. Guessing either would let the sheet disagree with the
driver, which is exactly the failure a reference sheet must not have.

Usage
-----
    tools/font_sheet.py                        # writes ci-artifacts/font-sheet.png
    tools/font_sheet.py --out /tmp/sheet.png
    tools/font_sheet.py --scale 14             # bigger dots
"""

import argparse
import os
import re
import sys
import unicodedata

from PIL import Image, ImageDraw, ImageFont

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SOURCE = os.path.join(REPO, "kernel", "src", "drivers", "font_lumen.rs")

# Names short enough to fit under a glyph. The letters and digits name
# themselves; everything else gets the spelling a person would say out loud,
# because "LATIN CAPITAL LETTER A" under a cell 70 pixels wide is unreadable
# and "0x41 'A'" alone does not say what the glyph is meant to be.
PUNCT_NAMES = {
    " ": "space", "!": "exclam", '"': "quote", "#": "hash", "$": "dollar",
    "%": "percent", "&": "ampersand", "'": "apos", "(": "lparen",
    ")": "rparen", "*": "star", "+": "plus", ",": "comma", "-": "hyphen",
    ".": "period", "/": "slash", ":": "colon", ";": "semicolon", "<": "lt",
    "=": "eq", ">": "gt", "?": "question", "@": "at", "[": "lbracket",
    "\\": "backslash", "]": "rbracket", "^": "caret", "_": "underscore",
    "`": "backtick", "{": "lbrace", "|": "pipe", "}": "rbrace", "~": "tilde",
}


SYMBOL_NAMES = {
    "\u00b0": "degree", "\u2022": "bullet", "\u2026": "ellipsis",
    "\u2190": "arrow left", "\u2191": "arrow up", "\u2192": "arrow right",
    "\u2193": "arrow down", "\u2605": "star", "\u2665": "heart",
}


def short_name(ch: str) -> str:
    if ch in SYMBOL_NAMES:
        return SYMBOL_NAMES[ch]
    if ch in PUNCT_NAMES:
        return PUNCT_NAMES[ch]
    if ch.isdigit():
        return f"digit {ch}"
    if ch.isupper():
        return f"cap {ch}"
    if ch.islower():
        return f"lower {ch}"
    return "?"


def load_font_table(path: str):
    """Returns (cell_w, cell_h, [(codepoint, [row bits...]), ...])."""
    with open(path) as f:
        text = f.read()

    cell_w = int(re.search(r"FONT_CELL_W:\s*usize\s*=\s*(\d+)", text).group(1))
    cell_h = int(re.search(r"FONT_CELL_H:\s*usize\s*=\s*(\d+)", text).group(1))

    start = text.index("pub static FONT")
    body = text[start:]
    glyphs = []
    # One glyph per line: an identifying comment then the row array. The rows
    # are parsed from the bracketed list on that same line so a comment that
    # happens to contain brackets cannot confuse it.
    for line in body.splitlines():
        m_code = re.search(r"/\*\s*0x([0-9A-Fa-f]{2})", line)
        m_rows = re.search(r"\[([0-9A-Fa-fx,\s]+)\]\s*,?\s*$", line)
        if not m_code or not m_rows:
            continue
        code = int(m_code.group(1), 16)
        rows = [int(v, 16) for v in re.findall(r"0x([0-9A-Fa-f]{2})", m_rows.group(1))]
        if len(rows) != cell_h:
            raise SystemExit(
                f"glyph 0x{code:02X} has {len(rows)} rows, expected {cell_h}"
            )
        glyphs.append((code, rows))

    if not glyphs:
        raise SystemExit(f"no glyphs parsed from {path}")
    return cell_w, cell_h, glyphs


def label_font(size: int):
    for cand in (
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    ):
        if os.path.exists(cand):
            return ImageFont.truetype(cand, size)
    return ImageFont.load_default()


def draw_glyph(draw, x, y, rows, cell_w, cell_h, scale, ink, dot, grid):
    """Draws one glyph as a dot matrix, empty positions included.

    Empty positions are drawn faintly rather than left blank so the cell's real
    extent is visible. A glyph floating in white space cannot be measured; one
    sitting in a visible grid shows its own bearing and the cell's baseline.
    """
    for r in range(cell_h):
        bits = rows[r]
        for c in range(cell_w):
            gx = x + c * scale
            gy = y + r * scale
            on = bits & (1 << (cell_w - 1 - c)) != 0
            if on:
                draw.rectangle([gx, gy, gx + scale - 1, gy + scale - 1], fill=ink)
            else:
                draw.rectangle([gx, gy, gx + scale - 1, gy + scale - 1], outline=dot)
    # Cell boundary, one pixel outside the dots, so the grid reads as the cell
    # rather than as the ink.
    draw.rectangle(
        [x - 1, y - 1, x + cell_w * scale, y + cell_h * scale],
        outline=grid,
    )

    return x + cell_w * scale


def render(cell_w, cell_h, glyphs, scale, out):
    cols = 16
    rows = (len(glyphs) + cols - 1) // cols

    f_hex = label_font(13)
    f_name = label_font(10)
    f_head = label_font(20)
    f_sub = label_font(12)
    f_meta = label_font(11)

    cell_px_w = cell_w * scale
    cell_px_h = cell_h * scale
    gap_x = 26
    gap_y = 46
    pitch_x = cell_px_w + gap_x
    pitch_y = cell_px_h + gap_y

    margin = 44
    header_h = 128
    body_w = cols * pitch_x
    body_h = rows * pitch_y

    # The 1:1 strip is the legibility check: the same glyphs at the size they
    # are actually drawn on the panel, laid out 24 to a line because 24 is the
    # panel's real column count. A sheet that only shows magnified dots would
    # answer "what shape is this?" and not "can a person read it?".
    strip_per_line = 24
    strip_lines = (len(glyphs) + strip_per_line - 1) // strip_per_line
    strip_scale = 2  # 2x of one dot, close to the panel's own pixel pitch
    # Room for the strip's own heading, its lines, and the footer beneath it.
    strip_h = 96 + strip_lines * (cell_h * strip_scale + 14)

    width = margin * 2 + body_w
    height = margin * 2 + header_h + body_h + strip_h

    img = Image.new("RGB", (width, height), (10, 12, 10))
    d = ImageDraw.Draw(img)

    ink = (120, 255, 140)      # the panel's green, roughly
    dot = (26, 34, 26)         # empty dot position
    grid = (18, 24, 18)        # cell boundary
    grey = (110, 120, 110)
    white = (225, 235, 225)

    # ---- header -------------------------------------------------------
    d.text((margin, margin - 8), "Lumen 5x7 — every glyph in the firmware", font=f_head, fill=ink)
    d.text(
        (margin, margin + 22),
        f"{len(glyphs)} glyphs  ·  ASCII {glyphs[0][0]}..{glyphs[-1][0]}  ·  "
        f"cell {cell_w}x{cell_h} dots  ·  drawn {scale}x  ·  source kernel/src/drivers/font_lumen.rs",
        font=f_sub,
        fill=grey,
    )
    d.text(
        (margin, margin + 42),
        "Read from the committed table, so this is what the panel can draw — not what the typeface offers.",
        font=f_meta,
        fill=grey,
    )
    d.line([margin, margin + 68, width - margin, margin + 68], fill=(30, 44, 32))

    top = margin + header_h

    # ---- the sheet ----------------------------------------------------
    for i, (code, rows_bits) in enumerate(glyphs):
        col = i % cols
        row = i // cols
        x = margin + col * pitch_x
        y = top + row * pitch_y

        draw_glyph(d, x, y, rows_bits, cell_w, cell_h, scale, ink, dot, grid)

        # Codepoint and the character, then what it is called.
        ch = chr(code)
        shown = ch if ch != "\\" else "\\\\"
        label = f"0x{code:02X} '{shown}'"
        tw = d.textlength(label, font=f_hex)
        d.text((x + (cell_px_w - tw) / 2, y + cell_px_h + 6), label, font=f_hex, fill=white)
        name = short_name(ch)
        tw = d.textlength(name, font=f_name)
        d.text((x + (cell_px_w - tw) / 2, y + cell_px_h + 24), name, font=f_name, fill=grey)

    # ---- 1:1 strip ----------------------------------------------------
    sy = top + body_h + 24
    d.line([margin, sy - 14, width - margin, sy - 14], fill=(30, 44, 32))
    d.text((margin, sy), "At the size the panel actually draws: 1 dot per pixel, 24 columns", font=f_sub, fill=ink)
    sy += 26

    for i, (code, rows_bits) in enumerate(glyphs):
        col = i % strip_per_line
        row = i // strip_per_line
        x = margin + col * (cell_w * strip_scale + 6)
        y = sy + 14 + row * (cell_h * strip_scale + 14)
        # No grid here: at this size the grid would be the dominant feature and
        # the point of the strip is to judge the glyphs, not the cell.
        for r in range(cell_h):
            bits = rows_bits[r]
            for c in range(cell_w):
                if bits & (1 << (cell_w - 1 - c)) != 0:
                    gx = x + c * strip_scale
                    gy = y + r * strip_scale
                    d.rectangle([gx, gy, gx + strip_scale - 1, gy + strip_scale - 1], fill=ink)

    d.text(
        (margin, height - margin - 10),
        "tools/font_sheet.py — regenerate with --scale N for larger dots.",
        font=f_meta,
        fill=(70, 80, 70),
    )

    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
    img.save(out)
    return width, height


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--source", default=SOURCE, help="path to font_lumen.rs")
    ap.add_argument("--out", default=os.path.join(REPO, "ci-artifacts", "font-sheet.png"))
    ap.add_argument("--scale", type=int, default=10, help="pixels per dot in the main sheet")
    ap.add_argument("--face", help="path to lumen-variable.ttf; render the whole face instead of the table")
    ap.add_argument("--face-out", default=os.path.join(REPO, "ci-artifacts", "font-face.png"))
    ap.add_argument("--face-scale", type=int, default=8, help="pixels per dot for the full-face sheet")
    args = ap.parse_args()

    if args.face:
        glyphs = rasterise_face(args.face)
        w, h, lost = render_face(glyphs, args.face_out, args.face_scale)
        print(
            f"wrote {args.face_out} ({w}x{h}, {len(glyphs)} codepoints, "
            f"em {EM_SIZE} wght {int(WEIGHT)} rond {int(ROUNDNESS)})"
        )
        if lost:
            names = ", ".join(f"U+{c:04X} {chr(c)}" for c in sorted(lost))
            print(f"warning: {len(lost)} glyphs lose their accent at this size: {names}")
        return 0

    cell_w, cell_h, glyphs = load_font_table(args.source)
    w, h = render(cell_w, cell_h, glyphs, args.scale, args.out)
    print(f"wrote {args.out} ({w}x{h}, {len(glyphs)} glyphs, cell {cell_w}x{cell_h})")
    return 0




# --- full face ---------------------------------------------------------
#
# The table in the firmware is a subset, so a sheet built from it answers "what
# is committed?" and not "what does the typeface offer?". This second sheet
# answers the second question, at the same settings the table was generated
# with, so what it shows is what would actually appear if a codepoint were added
# to the table rather than an idealised rendering.
#
# The settings are duplicated from tools/mkfont.py rather than imported. Two
# files asserting the same constants is a hazard, and it is the lesser one here:
# importing would make this script fail when mkfont changes its CLI, and the
# failure would be silent in the sense that matters -- a sheet drawn at the wrong
# size still looks like a sheet. `--face` therefore prints the constants it used.

EM_SIZE = 10
WEIGHT = 900.0
ROUNDNESS = 0.0
CELL_W = 7
CELL_H = 10
BASELINE = 8
X_OFFSET = 0
THRESHOLD = 127

GROUPS = [
    ("ASCII — committed to the table", lambda c: 0x20 <= c <= 0x7E),
    ("Latin-1 letters and degree", lambda c: 0xB0 <= c <= 0xFF),
    ("Central European additions", lambda c: 0x0100 <= c <= 0x017F),
    ("Combining marks", lambda c: 0x0300 <= c <= 0x036F),
    ("Symbols", lambda c: 0x2000 <= c <= 0x27FF),
]


def classify(code: int) -> int:
    for i, (_, pred) in enumerate(GROUPS):
        if pred(code):
            return i
    return len(GROUPS)


def rasterise_face(font_path: str):
    """Every codepoint in the face, at the firmware's own settings."""
    from fontTools.ttLib import TTFont

    font = ImageFont.truetype(font_path, EM_SIZE)
    try:
        font.set_variation_by_axes([WEIGHT, ROUNDNESS])
    except Exception:
        print("note: font declares no variable axes; using its default instance", file=sys.stderr)

    cps = sorted(TTFont(font_path)["cmap"].getBestCmap())
    out = []
    for code in cps:
        img = Image.new("L", (CELL_W, CELL_H), 0)
        ImageDraw.Draw(img).text((X_OFFSET, BASELINE), chr(code), font=font, fill=255, anchor="ls")
        rows = []
        for y in range(CELL_H):
            bits = 0
            for x in range(CELL_W):
                if img.getpixel((x, y)) > THRESHOLD:
                    bits |= 1 << (CELL_W - 1 - x)
            rows.append(bits)
        out.append((code, rows))
    return out


def fidelity_losses(glyphs) -> set:
    """Codepoints that rasterise identically to their base letter.

    A diaeresis on a capital sits above cap height, and the cell is ten rows
    tall with the baseline at eight, so those dots fall outside it and vanish.
    Detecting this rather than eyeballing it matters: the glyph still renders,
    still looks correct in isolation, and silently says the wrong letter.
    """
    by_code = dict(glyphs)
    lost = set()
    for code, rows in glyphs:
        nfd = unicodedata.normalize("NFD", chr(code))
        if len(nfd) >= 2 and unicodedata.combining(nfd[1]):
            base = ord(nfd[0])
            if base in by_code and by_code[base] == rows:
                lost.add(code)
    return lost


def render_face(glyphs, out, scale=8):
    lost = fidelity_losses(glyphs)

    buckets = {}
    for code, rows in glyphs:
        buckets.setdefault(classify(code), []).append((code, rows))

    f_head = label_font(20)
    f_sub = label_font(12)
    f_hex = label_font(13)
    f_name = label_font(10)

    cols = 16
    cell_px_w = CELL_W * scale
    cell_px_h = CELL_H * scale
    pitch_x = cell_px_w + 26
    pitch_y = cell_px_h + 46
    margin = 44

    # Measure first so the canvas is one allocation.
    header_h = 132
    total_h = margin * 2 + header_h
    for gi in sorted(buckets):
        rows = (len(buckets[gi]) + cols - 1) // cols
        total_h += 34 + rows * pitch_y + 10

    width = margin * 2 + cols * pitch_x
    img = Image.new("RGB", (width, total_h), (10, 12, 10))
    d = ImageDraw.Draw(img)

    ink = (120, 255, 140)
    dot = (26, 34, 26)
    grid = (18, 24, 18)
    bad = (255, 110, 110)
    grey = (110, 120, 110)
    white = (225, 235, 225)

    d.text((margin, margin - 8), "Lumen — the whole face", font=f_head, fill=ink)
    d.text(
        (margin, margin + 22),
        f"{len(glyphs)} codepoints  ·  drawn {scale}x  ·  em {EM_SIZE}, wght {int(WEIGHT)}, ROND {int(ROUNDNESS)} "
        f"— the settings the committed table was generated with",
        font=f_sub,
        fill=grey,
    )
    d.text(
        (margin, margin + 42),
        "Not what EspressoOS ships. This is what the typeface could give, rasterised exactly as mkfont.py would.",
        font=f_sub,
        fill=grey,
    )
    d.text(
        (margin, margin + 64),
        f"Ink clipped at this cell size: {len(lost)} glyphs render identical to their base letter "
        f"({', '.join(sorted(chr(c) for c in lost)) if lost else 'none'}) — outlined in red below.",
        font=f_name,
        fill=bad if lost else grey,
    )

    y = margin + header_h
    for gi in sorted(buckets):
        items = buckets[gi]
        title = GROUPS[gi][0] if gi < len(GROUPS) else "Other"
        d.text((margin, y), f"{title}  ·  {len(items)}", font=f_sub, fill=ink)
        d.line([margin, y + 20, width - margin, y + 20], fill=(30, 44, 32))
        y += 34

        for i, (code, rows) in enumerate(items):
            col = i % cols
            row = i // cols
            x = margin + col * pitch_x
            gy = y + row * pitch_y
            draw_glyph(d, x, gy, rows, CELL_W, CELL_H, scale, ink, dot, grid)
            if code in lost:
                d.rectangle(
                    [x - 4, gy - 4, x + cell_px_w + 3, gy + cell_px_h + 3],
                    outline=bad,
                )
            ch = chr(code)
            shown = ch if ch.isprintable() and ch != "\\" else "\\"
            label = f"U+{code:04X}"
            tw = d.textlength(label, font=f_hex)
            d.text((x + (cell_px_w - tw) / 2, gy + cell_px_h + 6), label, font=f_hex, fill=white)
            if unicodedata.combining(ch):
                nm = unicodedata.name(ch, "combining").lower().replace("combining ", "")
            else:
                nm = short_name(ch)
            tw = d.textlength(nm, font=f_name)
            d.text((x + (cell_px_w - tw) / 2, gy + cell_px_h + 24), nm, font=f_name, fill=grey)

        y += ((len(items) + cols - 1) // cols) * pitch_y + 10

    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
    img.save(out)
    return width, total_h, lost


if __name__ == "__main__":
    sys.exit(main())
