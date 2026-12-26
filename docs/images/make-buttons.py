#!/usr/bin/env python3
"""Draws the download buttons of the README files.

GitHub shows an SVG without the fonts of the reader's computer, so the text is turned into outlines.
Usage: make-buttons.py NotoSans-Bold.ttf NotoSans-Regular.ttf   (needs python3-fonttools)
"""
import sys
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

# The second line carries the status, so that it stays with its button on a narrow screen.
LABELS = {
    "en": {
        "macos": ("Download for macOS", "DMG · Experimental"),
        "windows": ("Download for Windows", "Installer · Beta on Windows 11"),
        "linux": ("Download for Linux", "DEB, RPM, TAR.GZ · Beta"),
    },
    "tr": {
        "macos": ("macOS için indir", "DMG · Deneysel"),
        "windows": ("Windows için indir", "Kurulum · Windows 11'de Beta"),
        "linux": ("Linux için indir", "DEB, RPM, TAR.GZ · Beta"),
    },
}
WIDTH, HEIGHT, PADDING, ICON, GAP = 256, 64, 16, 28, 12
BLUE = "#1D5FD6"  # the accent of DESIGN.md; white on it has a contrast of 5.7:1

# Own drawings on a 24 x 24 grid. The logos of Apple and Microsoft need permission, so each symbol shows something people
# know from that system: the sign of the command key, two windows, and a penguin.
LINE = 'fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"'
ICONS = {
    "macos": f'<path d="M8 8V5a3 3 0 1 0-3 3h14a3 3 0 1 0-3-3v14a3 3 0 1 0 3-3H5a3 3 0 1 0 3 3z" {LINE}/>',
    "windows": f'<path d="M7 7V5a2 2 0 0 1 2-2h11a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2" {LINE}/>'
    f'<rect x="2" y="8" width="15" height="13" rx="2" {LINE}/><path d="M2 10a2 2 0 0 1 2-2h11a2 2 0 0 1 2 2v2.5H2z" fill="#fff"/>',
    "linux": '<path d="M12 1.5c-3 0-4.7 2.2-4.7 5.2 0 2.6-.5 3.6-1.9 5.6C4.2 14 3.5 15.8 3.5 17.5c0 3 3.5 4.5 8.5 4.5'
    's8.5-1.5 8.5-4.5c0-1.7-.7-3.5-1.9-5.2-1.4-2-1.9-3-1.9-5.6 0-3-1.7-5.2-4.7-5.2z" fill="#fff"/>'
    f'<path d="M12 10.5c-2.7 0-5 3.6-5 6.6 0 2 2 3 5 3s5-1 5-3c0-3-2.3-6.6-5-6.6z" fill="{BLUE}"/>'
    f'<circle cx="10.3" cy="5.8" r="1" fill="{BLUE}"/><circle cx="13.7" cy="5.8" r="1" fill="{BLUE}"/>'
    f'<path d="M10.2 7.9h3.6L12 9.7z" fill="{BLUE}"/>'
    '<path d="M4.5 22.2h5M14.5 22.2h5" stroke="#fff" stroke-width="2.2" stroke-linecap="round"/>',
}


def outline(font: TTFont, text: str, size: float, x: float, baseline: float) -> str:
    glyphs, cmap, scale = font.getGlyphSet(), font.getBestCmap(), size / font["head"].unitsPerEm
    pen = SVGPathPen(glyphs, ntos=lambda v: f"{v:.2f}".rstrip("0").rstrip("."))
    for name in (cmap[ord(c)] for c in text):
        glyphs[name].draw(TransformPen(pen, (scale, 0, 0, -scale, x, baseline)))
        x += glyphs[name].width * scale
    if x > WIDTH - PADDING / 2:
        sys.exit(f"too long for the button: {text}")
    return pen.getCommands()


bold, regular = TTFont(sys.argv[1]), TTFont(sys.argv[2])
for language, labels in LABELS.items():
    for system, (label, note) in labels.items():
        left, top = PADDING, (HEIGHT - ICON) / 2
        text = left + ICON + GAP
        Path(__file__).with_name(f"download-{system}.{language}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" role="img">'
            f"<title>{label} ({note})</title>"
            f'<rect width="{WIDTH}" height="{HEIGHT}" rx="8" fill="{BLUE}"/>'
            f'<g transform="translate({left} {top:g}) scale({ICON / 24:.4g})">{ICONS[system]}</g>'
            f'<path d="{outline(bold, label, 16.5, text, 29)}{outline(regular, note, 12.5, text, 48)}" fill="#fff"/></svg>\n',
            encoding="utf-8",
        )
