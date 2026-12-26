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
WIDTH, HEIGHT, PADDING, ICON, GAP = 256, 64, 18, 18, 14
BLUE = "#1D5FD6"  # the accent of DESIGN.md; white on it has a contrast of 5.7:1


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
        # An arrow into a tray: these buttons start a download.
        icon = f"M{left + 9} {top + 1:g}v10m-4.5-4.5 4.5 4.5 4.5-4.5M{left + 1} {top + 13:g}v4h16v-4"
        Path(__file__).with_name(f"download-{system}.{language}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" role="img">'
            f"<title>{label} ({note})</title>"
            f'<rect width="{WIDTH}" height="{HEIGHT}" rx="8" fill="{BLUE}"/>'
            f'<path d="{icon}" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>'
            f'<path d="{outline(bold, label, 16.5, text, 29)}{outline(regular, note, 12.5, text, 48)}" fill="#fff"/></svg>\n',
            encoding="utf-8",
        )
