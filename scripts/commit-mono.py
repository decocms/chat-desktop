# Cuts the web's CommitMono to what the app draws code with: assets/CommitMono.md says what, why and how to run it.
import sys
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from fontTools import subset
src, out = sys.argv[1:3]
f = TTFont(src); f.flavor = None
f = instancer.instantiateVariableFont(f, {"wght": 400, "ital": 0}, updateFontNames=False)
keep = [c for c in f.getBestCmap() if c < 0x500 or 0x1E00 <= c < 0x2300 or 0x2500 <= c < 0x2600 or c in (0x2713, 0x2717)]
o = subset.Options(); o.layout_features = []; o.name_IDs = ["*"]; o.hinting = False; o.notdef_outline = True
o.drop_tables += ["GSUB", "GPOS", "GDEF", "STAT"]
s = subset.Subsetter(o); s.populate(unicodes=keep); s.subset(f)
n = f["name"]
n.names = [r for r in n.names if r.nameID <= 14 or r.nameID == 25]
for i, v in {1: "CommitMono", 2: "Regular", 4: "CommitMono Regular", 6: "CommitMono-Regular"}.items():
    n.setName(v, i, 3, 1, 0x409)
f.save(out)
print(len(keep), "chars")
