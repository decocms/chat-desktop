#!/bin/sh
# Packs Twemoji's 72x72 PNGs (unmodified, CC-BY 4.0) into assets/emoji/twemoji.bin, read by src/emoji.rs:
# a u32 LE index length, the index ("<codepoints hex, '-'-joined> <png length>\n" per emoji), then the PNGs.
#   scripts/twemoji.sh [tag]     (default v17.0.3, jdecked/twemoji)
set -eu
TAG="${1:-v17.0.3}"
OUT="$(cd "$(dirname "$0")/.." && pwd)/assets/emoji/twemoji.bin"
TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT
curl -fsSL -o "$TMP/tw.tgz" "https://codeload.github.com/jdecked/twemoji/tar.gz/refs/tags/$TAG"
tar xzf "$TMP/tw.tgz" -C "$TMP" '*/assets/72x72/*'
python3 -I - "$TMP"/twemoji-*/assets/72x72 "$OUT" <<'EOF'
import os, struct, sys
src, out = sys.argv[1], sys.argv[2]
names = sorted(n for n in os.listdir(src) if n.endswith(".png"))
data = [open(os.path.join(src, n), "rb").read() for n in names]
index = "".join(f"{n[:-4]} {len(d)}\n" for n, d in zip(names, data)).encode()
with open(out, "wb") as f:
    f.write(struct.pack("<I", len(index)) + index + b"".join(data))
print(f"{len(names)} emoji, {os.path.getsize(out)} bytes -> {out}")
EOF
