"""Builds the Riles logo: the base folder icon plus a settings gear at bottom left.

Usage: python make_logo.py
Reads base.png next to this script and writes riles.png and riles.ico.
"""
import math
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).parent
SIZE = 1024
SCALE = 4  # supersampling for smooth edges


def gear_points(cx, cy, outer, inner, teeth):
    points = []
    step = 2 * math.pi / teeth
    for i in range(teeth):
        start = i * step
        for offset, radius in ((-0.30, inner), (-0.17, outer), (0.17, outer), (0.30, inner)):
            angle = start + offset * step
            points.append((cx + radius * math.cos(angle), cy + radius * math.sin(angle)))
    return points


def main():
    canvas = SIZE * SCALE
    logo = Image.open(HERE / "base.png").convert("RGBA").resize((canvas, canvas), Image.LANCZOS)
    draw = ImageDraw.Draw(logo)

    cx, cy = canvas * 0.245, canvas * 0.735
    badge = canvas * 0.235

    def circle(radius, fill):
        draw.ellipse((cx - radius, cy - radius, cx + radius, cy + radius), fill=fill)

    circle(badge, (58, 34, 110, 255))
    circle(badge * 0.90, (255, 255, 255, 255))
    draw.polygon(gear_points(cx, cy, badge * 0.70, badge * 0.53, 8), fill=(92, 56, 164, 255))
    circle(badge * 0.24, (255, 255, 255, 255))

    logo = logo.resize((SIZE, SIZE), Image.LANCZOS)
    logo.save(HERE / "riles.png")
    logo.save(HERE / "riles.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])


if __name__ == "__main__":
    main()
