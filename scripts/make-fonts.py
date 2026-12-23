"""Makes Grif's window fonts: three fixed weights of Inter, cut down to the scripts Grif's own text
and most file names use. Windows fills in the rest from its fonts.

    pip install fonttools
    python scripts/make-fonts.py path/to/InterVariable.ttf

InterVariable.ttf comes with Inter 4 (https://github.com/rsms/inter, SIL Open Font License 1.1).
"""

import pathlib
import sys

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

# The names are Grif's own, so a font the user installed is never taken for one of these.
# A little heavier than the theme asks for (440, 530 and 600), because pkg/ui draws letters thinner.
WEIGHTS = {"regular": 470, "medium": 565, "semibold": 630}
# Latin, Greek, Cyrillic, punctuation, currency, arrows, mathematics and the shapes in the controls.
RANGES = [(0x20, 0x24F), (0x370, 0x52F), (0x1E00, 0x1EFF), (0x2000, 0x214F), (0x2190, 0x22FF), (0x25A0, 0x26FF)]

out = pathlib.Path(__file__).parent.parent / "assets" / "fonts"
for name, weight in WEIGHTS.items():
    font = instantiateVariableFont(TTFont(sys.argv[1]), {"wght": weight, "opsz": 14})
    options = Options()
    options.layout_features = ["kern", "mark", "mkmk", "ccmp", "calt", "locl"]
    options.hinting = False
    options.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]
    subsetter = Subsetter(options)
    subsetter.populate(unicodes=[c for a, b in RANGES for c in range(a, b + 1)])
    subsetter.subset(font)
    family = f"Grif Inter {name}"
    names = {1: family, 2: "Regular", 3: f"{family} {weight}", 4: family, 6: family.replace(" ", "")}
    for number, text in names.items():
        font["name"].setName(text, number, 3, 1, 0x409)
    font["OS/2"].usWeightClass = 400
    font["OS/2"].fsSelection = 0x40 | (font["OS/2"].fsSelection & 0x80)
    font["head"].macStyle = 0
    # Otherwise the same input gives a different file each time.
    font.recalcTimestamp = False
    path = out / f"inter-{name}.ttf"
    font.save(path)
    print(path, path.stat().st_size)
