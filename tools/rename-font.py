"""Renames a font, and with --tabular makes its digits equally wide by default.

The shell draws text without OpenType features, so tabular digits have to be the default ones.
"""

import sys

from fontTools.ttLib import TTFont

source, family, target = sys.argv[1:4]
font = TTFont(source)

if "--tabular" in sys.argv:
    substitutions = {}
    table = font["GSUB"].table
    for record in table.FeatureList.FeatureRecord:
        if record.FeatureTag != "tnum":
            continue
        for index in record.Feature.LookupListIndex:
            for subtable in table.LookupList.Lookup[index].SubTable:
                subtable = getattr(subtable, "ExtSubTable", subtable)
                substitutions.update(getattr(subtable, "mapping", {}))
    for cmap in font["cmap"].tables:
        for digit in range(ord("0"), ord("9") + 1):
            if digit in cmap.cmap:
                cmap.cmap[digit] = substitutions.get(cmap.cmap[digit], cmap.cmap[digit])

names = font["name"]
names.names = [record for record in names.names if record.nameID not in (16, 17, 21, 22, 25)]
for identifier, text in ((1, family), (2, "Regular"), (3, family), (4, family), (6, family.replace(" ", ""))):
    names.setName(text, identifier, 3, 1, 0x409)
    names.setName(text, identifier, 1, 0, 0)
font.save(target)
