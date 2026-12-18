# Design-system sources (vendored)

`scripts/gen-tokens.ts` reads these two files and writes `src/ds/tokens.rs`. Both are verbatim copies from
decocms/chat (public); do not edit them here. `source.json` records the commit they are from and each file's sha256.

| file | from decocms/chat |
|---|---|
| `studio-tokens.json` | `scripts/data/studio-tokens.json` (the Studio design system's CSS variables, with its url, capturedAt and sha256) |
| `tailwind.css` | `web/styles/tailwind.css` (the web's tokens on top of the Studio's, and its radius/type/weight scales) |

Refresh:

```bash
bun scripts/web-tokens.ts check    # what differs from decocms/chat's main, token by token
bun scripts/web-tokens.ts pull     # copies both files, records the commit, writes src/ds/tokens.rs; stops if the web
                                   # and the Studio disagree on a color
bun scripts/gen-tokens.ts --check  # tokens.rs matches source.json and the generator
```

A new token the app should draw with also needs its row in `COLORS` (`scripts/gen-tokens.ts`).

`gen-tokens.ts --check` only compares these copies with `tokens.rs`. That the web moved on is `.github/workflows/design-tokens.yml`:
once a day it runs `check` and keeps one issue, "The web's design tokens changed", naming each token with both values.
It never fails a pull request. The issue closes by itself when the app catches up; closed by hand, it stays closed
until the list of tokens changes.

The gallery of what came out: `DECO_DS_GALLERY=1` (AGENTS.md "Run").
