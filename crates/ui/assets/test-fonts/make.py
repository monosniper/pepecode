#!/usr/bin/env python3
"""Собирает шрифты тестов из DejaVu Sans Mono: make.py <DejaVuSansMono.ttf>. Нужен fonttools.

Test Plain Mono - латиница и кириллица без лигатур.
Test Tall Mono - то же, но "=>" и "!=" слиты в один глиф, а строка выше обычной.
"""

import sys
from pathlib import Path

from fontTools import subset
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.ttLib import TTFont

LIGATURES = """
feature liga {{
    sub equal greater by {arrow};
    sub exclam equal by {not_equal};
}} liga;
"""


def make(source, family, is_tall):
    font = TTFont(source)
    options = subset.Options(layout_features=[], hinting=False, name_IDs=[1, 2, 4, 6], glyph_names=True)
    subsetter = subset.Subsetter(options)
    letters = [*range(0x20, 0x7F), *range(0x401, 0x452), 0x2026, 0x2260, 0x21D2]
    subsetter.populate(unicodes=letters)
    subsetter.subset(font)
    for record in font["name"].names:
        style = {1: family, 2: "Regular", 4: family, 6: family.replace(" ", "")}
        record.string = style[record.nameID]
    if is_tall:
        names = font.getBestCmap()
        signs = LIGATURES.format(arrow=names[0x21D2], not_equal=names[0x2260])
        addOpenTypeFeaturesFromString(font, signs)
        font["hhea"].ascent = font["OS/2"].sTypoAscender = font["OS/2"].usWinAscent = 2800
        font["hhea"].descent = font["OS/2"].sTypoDescender = -900
        font["OS/2"].usWinDescent = 900
        font["hhea"].lineGap = font["OS/2"].sTypoLineGap = 0
    font["head"].modified = font["head"].created
    font.recalcTimestamp = False
    font.save(Path(__file__).with_name(family.replace(" ", "") + ".ttf"))


make(sys.argv[1], "Test Plain Mono", is_tall=False)
make(sys.argv[1], "Test Tall Mono", is_tall=True)
