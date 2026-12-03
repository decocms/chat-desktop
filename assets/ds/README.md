# Design-system sources (vendored)

`scripts/gen-tokens.ts` reads these two files and writes `src/ds/tokens.rs`. Both are verbatim copies from
decocms/chat; do not edit them here.

| file | from decocms/chat | at |
|---|---|---|
| `studio-tokens.json` | `scripts/data/studio-tokens.json` (the Studio design system's CSS variables, with its url, capturedAt and sha256) | `af4aaa7` (2026-11-18) |
| `tailwind.css` | `web/styles/tailwind.css` (the web's tokens on top of the Studio's, and its radius/type/weight scales) | `dbae92b` (2026-12-02) |

Refresh:

```bash
gh api repos/decocms/chat/contents/scripts/data/studio-tokens.json -H "Accept: application/vnd.github.raw" > assets/ds/studio-tokens.json
gh api repos/decocms/chat/contents/web/styles/tailwind.css -H "Accept: application/vnd.github.raw" > assets/ds/tailwind.css
bun scripts/gen-tokens.ts          # writes src/ds/tokens.rs; stops if the web and the Studio disagree on a color
cargo test ds::                    # the digests in tokens.rs match the files
```

Update the table's commits when you refresh. The gallery of what came out: `DECO_DS_GALLERY=1` (AGENTS.md "Run").
