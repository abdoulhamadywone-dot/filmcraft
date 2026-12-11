#!/usr/bin/env python3
"""Draw the Diagnostic Studio app icon and the Diagnostic Production wordmark.

Writes, from the bundled Inter fonts (text turned into outlines, so every renderer draws the same
letters):

  assets/app-icon/filmcraft.svg          the app icon (canonical; packaging/icons.sh renders the rest)
  assets/app-icon/filmcraft-small.svg    the same icon, for the Linux scalable slot
  assets/brand/diagnostic-production.svg        wordmark, dark ink (light interface)
  assets/brand/diagnostic-production-white.svg  wordmark, white ink (dark interface)

Needs: pip install fonttools.  Usage: python3 packaging/brand/make_logo.py
"""

from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[2]
FONTS = ROOT / "assets" / "fonts"

NAVY_TOP = "#141b3c"
NAVY_BOTTOM = "#05070f"
ACCENT = "#ff4b2b"
ACCENT_2 = "#ffb02e"
PAPER = "#f5f3ee"


def text_path(font_file: str, text: str, size: float, x: float, baseline: float, tracking: float = 0.0, anchor: str = "middle"):
    """Outline `text` at `size` px with its baseline at `baseline`; `anchor` middle centres it on `x`.

    Returns (svg path data, width)."""
    font = TTFont(FONTS / font_file)
    glyphs = font.getGlyphSet()
    cmap = font.getBestCmap()
    upm = font["head"].unitsPerEm
    scale = size / upm
    hmtx = font["hmtx"]
    names = [cmap[ord(c)] for c in text]
    width = sum(hmtx[n][0] for n in names) * scale + tracking * (len(names) - 1)
    start = x - width / 2 if anchor == "middle" else x
    pen = SVGPathPen(glyphs)
    cursor = start
    for n in names:
        # font units are y-up; SVG is y-down
        glyphs[n].draw(TransformPen(pen, (scale, 0, 0, -scale, cursor, baseline)))
        cursor += hmtx[n][0] * scale + tracking
    return pen.getCommands(), width


def emblem(cx: float, cy: float, r: float) -> str:
    """A lens ring with a play mark: a film camera's eye, for a production studio."""
    ring = r * 0.16
    tri = r * 0.48
    # play triangle, optically centred (nudged right)
    p1 = (cx - tri * 0.42, cy - tri * 0.62)
    p2 = (cx - tri * 0.42, cy + tri * 0.62)
    p3 = (cx + tri * 0.72, cy)
    return f"""
  <circle cx="{cx}" cy="{cy}" r="{r - ring / 2:.2f}" fill="none" stroke="url(#accent)" stroke-width="{ring:.2f}"/>
  <circle cx="{cx}" cy="{cy}" r="{r * 0.62:.2f}" fill="#ffffff" fill-opacity="0.06"/>
  <path d="M{p1[0]:.2f} {p1[1]:.2f}L{p3[0]:.2f} {p3[1]:.2f}L{p2[0]:.2f} {p2[1]:.2f}Z" fill="{PAPER}" stroke="{PAPER}" stroke-width="{r * 0.06:.2f}" stroke-linejoin="round"/>"""


def icon() -> str:
    diag, _ = text_path("Inter-Bold.ttf", "DIAGNOSTIC", 64, 256, 376, tracking=1.0)
    prod, _ = text_path("Inter-SemiBold.ttf", "PRODUCTION", 33, 256, 424, tracking=7.0)
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
  <defs>
    <clipPath id="t"><rect width="512" height="512" rx="112"/></clipPath>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="{NAVY_TOP}"/><stop offset="1" stop-color="{NAVY_BOTTOM}"/>
    </linearGradient>
    <linearGradient id="accent" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="{ACCENT_2}"/><stop offset="1" stop-color="{ACCENT}"/>
    </linearGradient>
  </defs>
  <g clip-path="url(#t)">
  <rect width="512" height="512" fill="url(#bg)"/>{emblem(256, 186, 118)}
  <path d="{diag}" fill="{PAPER}"/>
  <rect x="96" y="394" width="320" height="4" rx="2" fill="url(#accent)"/>
  <path d="{prod}" fill="url(#accent)"/>
  </g>
</svg>
"""


def wordmark(ink: str) -> str:
    """The emblem beside DIAGNOSTIC / PRODUCTION, on a transparent ground."""
    diag, w1 = text_path("Inter-Bold.ttf", "DIAGNOSTIC", 56, 132, 70, tracking=1.0, anchor="start")
    prod, w2 = text_path("Inter-SemiBold.ttf", "PRODUCTION", 26, 134, 110, tracking=9.0, anchor="start")
    width = 132 + max(w1, w2) + 8
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:.0f} 128">
  <defs>
    <linearGradient id="accent" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="{ACCENT_2}"/><stop offset="1" stop-color="{ACCENT}"/>
    </linearGradient>
  </defs>
  <circle cx="60" cy="64" r="52" fill="{NAVY_TOP}"/>{emblem(60, 64, 50).replace(PAPER, "#ffffff")}
  <path d="{diag}" fill="{ink}"/>
  <path d="{prod}" fill="url(#accent)"/>
</svg>
"""


def main() -> None:
    svg = icon()
    (ROOT / "assets/app-icon/filmcraft.svg").write_text(svg)
    (ROOT / "assets/app-icon/filmcraft-small.svg").write_text(svg)
    brand = ROOT / "assets/brand"
    brand.mkdir(parents=True, exist_ok=True)
    (brand / "diagnostic-production.svg").write_text(wordmark("#10131f"))
    (brand / "diagnostic-production-white.svg").write_text(wordmark("#ffffff"))
    print("logo written")


if __name__ == "__main__":
    main()
