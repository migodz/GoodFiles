#!/usr/bin/env python3
"""Draws goodfiles.ico from the shapes of docs/design/icons/logo.svg, on a white tile that
stands out on every taskbar. Needs Pillow. Run after a change of the logo.

    python3 make.py
"""

import re
import struct
import xml.etree.ElementTree as ET
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
LOGO = HERE.parent.parent / "docs/design/icons/logo.svg"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
# Pixels drawn for one of the result, in each direction.
DETAIL = 16

INK = (31, 29, 26)  # text-primary
LINE = (40, 34, 28, 0.16)  # ring, a little stronger because nothing else surrounds it
# Parts of the size of the icon.
TILE_RADIUS = 0.225


def logo_size(size):
    """Small icons leave less around the logo."""
    return 0.98 if size <= 24 else 0.88 if size <= 48 else 0.78


def cubic(a, b, c, d, steps=24):
    for step in range(1, steps + 1):
        t = step / steps
        u = 1 - t
        yield tuple(
            u**3 * p + 3 * u * u * t * q + 3 * u * t * t * r + t**3 * s
            for p, q, r, s in zip(a, b, c, d)
        )


def outline(path):
    """The corners of the path in the logo, which uses only these commands."""
    parts = re.findall(r"[A-Za-z]|-?\d*\.\d+|-?\d+", path)
    points, at, command, index = [], (0.0, 0.0), "", 0

    def take(count):
        nonlocal index
        numbers = [float(part) for part in parts[index : index + count]]
        index += count
        return numbers

    while index < len(parts):
        if parts[index].isalpha():
            command = parts[index]
            index += 1
            if command == "Z":
                break
        if command == "M":
            at = tuple(take(2))
        elif command == "h":
            at = (at[0] + take(1)[0], at[1])
        elif command == "H":
            at = (take(1)[0], at[1])
        elif command == "v":
            at = (at[0], at[1] + take(1)[0])
        elif command == "l":
            x, y = take(2)
            at = (at[0] + x, at[1] + y)
        elif command == "c":
            x1, y1, x2, y2, x, y = take(6)
            end = (at[0] + x, at[1] + y)
            near = (at[0] + x1, at[1] + y1), (at[0] + x2, at[1] + y2)
            points += list(cubic(at, *near, end))[:-1]
            at = end
        elif command in "Aa":
            # Always a quarter of a circle, clockwise.
            radius, _, _, _, _, x, y = take(7)
            end = (x, y) if command == "A" else (at[0] + x, at[1] + y)
            k = 0.5523
            dx, dy = end[0] - at[0], end[1] - at[1]
            if (dx > 0) == (dy > 0):  # leaves level
                near = (at[0] + dx * k, at[1]), (end[0], end[1] - dy * k)
            else:  # leaves upright
                near = (at[0], at[1] + dy * k), (end[0] - dx * k, end[1])
            points += list(cubic(at, *near, end))[:-1]
            at = end
        else:
            raise ValueError(command)
        points.append(at)
    return points


def layer(size, paint):
    mask = Image.new("L", (size * DETAIL, size * DETAIL), 0)
    paint(ImageDraw.Draw(mask))
    return mask.resize((size, size), Image.Resampling.BOX)


def over(picture, color, mask, alpha=1.0):
    top = Image.new("RGBA", picture.size, (*color, 255))
    top.putalpha(mask.point(lambda value: round(value * alpha)))
    return Image.alpha_composite(picture, top)


def draw(size):
    large = size * DETAIL
    root = ET.parse(LOGO).getroot()
    rect = next(node for node in root if node.tag.endswith("rect"))
    path = next(node for node in root if node.tag.endswith("path"))
    unit = large * logo_size(size) / 20
    start = large * (1 - logo_size(size)) / 2
    place = lambda x, y: (start + x * unit, start + y * unit)
    x, y, w, h, radius = (float(rect.get(name)) for name in ("x", "y", "width", "height", "rx"))

    def tile(by, radius):
        area = [by, by, large - by - 1, large - by - 1]
        return layer(size, lambda draw: draw.rounded_rectangle(area, radius - by, 255))

    corner = large * TILE_RADIUS
    width = max(1, round(size / 64)) * DETAIL
    picture = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    picture = over(picture, (255, 255, 255), tile(0, corner))
    ring = Image.eval(tile(width, corner), lambda value: 255 - value)
    ring = Image.composite(tile(0, corner), Image.new("L", ring.size, 0), ring)
    picture = over(picture, LINE[:3], ring, LINE[3])
    back = [place(x, y), place(x + w, y + h)]
    back = layer(size, lambda draw: draw.rounded_rectangle([*back[0], *back[1]], radius * unit, 255))
    picture = over(picture, INK, back, float(rect.get("fill-opacity")))
    front = [place(*point) for point in outline(path.get("d"))]
    return over(picture, INK, layer(size, lambda draw: draw.polygon(front, 255)))


def bitmap(picture):
    """The format that every program reads: from bottom to top, and a mask that alpha replaces."""
    size = picture.width
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = picture.transpose(Image.Transpose.FLIP_TOP_BOTTOM).tobytes("raw", "BGRA")
    return header + pixels + bytes((size + 31) // 32 * 4 * size)


def png(picture):
    data = BytesIO()
    picture.save(data, "PNG", optimize=True)
    return data.getvalue()


def main():
    pictures = [draw(size) for size in SIZES]
    files = [bitmap(picture) if picture.width < 256 else png(picture) for picture in pictures]
    offset = 6 + 16 * len(files)
    header = struct.pack("<HHH", 0, 1, len(files))
    for size, file in zip(SIZES, files):
        header += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(file), offset)
        offset += len(file)
    (HERE / "goodfiles.ico").write_bytes(header + b"".join(files))


main()
