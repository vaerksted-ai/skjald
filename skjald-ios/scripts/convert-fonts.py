#!/usr/bin/env python3
"""Converts the web app's variable woff2 fonts (frontend/public/fonts, latin subset: covers
Danish/German/Swedish/French) into the static TTF instances iOS needs, in Resources/Fonts.
Needs: python3 -m pip install --user fonttools brotli. All three families are SIL OFL."""
import os
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
SRC = os.path.join(ROOT, "frontend", "public", "fonts")
OUT = os.path.join(ROOT, "skjald-ios", "Resources", "Fonts")
WEIGHTS = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold"}


def set_names(t, ps, full):
    n = t["name"]
    for rec in list(n.names):
        if rec.nameID in (1, 2, 3, 4, 6, 16, 17, 21, 22, 25):
            n.removeNames(nameID=rec.nameID)
    for pid, eid, lid in ((3, 1, 0x409), (1, 0, 0)):
        n.setName(full, 1, pid, eid, lid)
        n.setName("Regular", 2, pid, eid, lid)
        n.setName(ps, 3, pid, eid, lid)
        n.setName(full, 4, pid, eid, lid)
        n.setName(ps, 6, pid, eid, lid)


def make(src, base, fam, weights):
    for w in weights:
        t = instancer.instantiateVariableFont(TTFont(os.path.join(SRC, src)), {"wght": w})
        name = WEIGHTS[w]
        ps = f"{base}-{name}"
        set_names(t, ps, fam if name == "Regular" else f"{fam} {name}")
        t["OS/2"].usWeightClass = w
        t.flavor = None
        t.save(os.path.join(OUT, ps + ".ttf"))
        print(ps)


os.makedirs(OUT, exist_ok=True)
make("SchibstedGrotesk-latin.woff2", "SchibstedGrotesk", "Schibsted Grotesk", [400, 500, 600, 700])
make("SourceSerif4-latin.woff2", "SourceSerif4", "Source Serif 4", [400, 500, 600])
make("JetBrainsMono-latin.woff2", "JetBrainsMono", "JetBrains Mono", [400, 500])
t = TTFont(os.path.join(SRC, "SourceSerif4-Italic-latin.woff2"))
set_names(t, "SourceSerif4-Italic", "Source Serif 4 Italic")
t.flavor = None
t.save(os.path.join(OUT, "SourceSerif4-Italic.ttf"))
print("SourceSerif4-Italic")
