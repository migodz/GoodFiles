#!/usr/bin/env python3
"""Cuts the fonts of the installer down to the characters of its messages.

Needs fontTools. Sources, from https://github.com/google/fonts, commit SOURCE_COMMIT:
    ofl/inter/Inter[opsz,wght].ttf
    ofl/notosanssc/NotoSansSC[wght].ttf
Run after a change of messages/*.json; a test fails when a character is missing.

    python3 subset.py <folder with both files>
"""

import hashlib
import json
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

SOURCE_COMMIT = "d50d12f162efc7bde4ce60f64b03949c56c9f317"
HERE = Path(__file__).resolve().parent
WEIGHTS = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold"}
LATIN = [chr(code) for code in range(0x20, 0x7F)] + list("\u00a0“”‘’…–—·×")
FONTS = [
    (
        "Inter",
        "Inter[opsz,wght].ttf",
        "29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031",
        # The size for which the application's own copy of the font is drawn.
        {"opsz": 14},
    ),
    (
        "NotoSansSC",
        "NotoSansSC[wght].ttf",
        "a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da",
        {},
    ),
]


def characters():
    found = set()
    for file in sorted((HERE / "../../messages").glob("*.json")):
        for text in json.loads(file.read_text("utf-8")).values():
            found.update(text)
    return found


def main():
    sources = Path(sys.argv[1])
    messages = characters()
    latin = set(LATIN)
    for name, file, digest, axes in FONTS:
        source = sources / file
        if hashlib.sha256(source.read_bytes()).hexdigest() != digest:
            sys.exit(f"{file} is not the expected version")
        # Noto Sans SC draws only what Inter does not have.
        wanted = latin if name == "Inter" else messages - latin
        for weight, style in WEIGHTS.items():
            font = TTFont(source, recalcTimestamp=False)
            options = subset.Options()
            options.layout_features = ["kern", "calt", "ccmp", "tnum", "mark"]
            options.name_IDs = [0, 1, 2, 4, 6, 13, 14, 16, 17]
            options.hinting = False
            subsetter = subset.Subsetter(options)
            subsetter.populate(unicodes=[ord(character) for character in wanted])
            subsetter.subset(font)
            font = instancer.instantiateVariableFont(font, {"wght": weight, **axes})
            font["OS/2"].usWeightClass = weight
            family = font["name"].getBestFamilyName()
            for number, text in {
                1: family if weight in (400, 700) else f"{family} {style}",
                2: style if weight in (400, 700) else "Regular",
                4: f"{family} {style}",
                6: f"{name}-{style}",
                16: family,
                17: style,
            }.items():
                font["name"].setName(text, number, 3, 1, 0x409)
            if "STAT" in font:
                del font["STAT"]
            target = HERE / f"{name}-{style}.ttf"
            font.save(target)
            print(target.name, target.stat().st_size)


main()
