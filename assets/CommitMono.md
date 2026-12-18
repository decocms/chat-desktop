# CommitMono

`CommitMono-Regular.ttf` draws the app's code (`FontId::monospace`, `install_fonts` in src/main.rs), as the web's
`font-mono`. It is decocms/chat's `public/fonts/studio/CommitMono-f342ca6c3f.woff2` (CommitMono 1.143, variable), cut to
what the app needs: weight 400, upright, no hinting or layout tables, and Latin, Greek, Cyrillic, punctuation, arrows,
math, box drawing and geometric shapes (812 characters, 58 KB; the whole font has 1175, with Braille and icons).
egui's own Hack draws the rest.

License: SIL Open Font License 1.1 (`CommitMono-LICENSE.txt`, also in the font's `name` table). It reserves no font
name, so the cut keeps the name.

Make it again:

```bash
curl -fsSLo /tmp/cm.woff2 https://raw.githubusercontent.com/decocms/chat/main/public/fonts/studio/CommitMono-f342ca6c3f.woff2
uv run --with fonttools --with brotli python3 -I scripts/commit-mono.py /tmp/cm.woff2 assets/CommitMono-Regular.ttf
```
