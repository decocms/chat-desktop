# Update hosting and publishing — PROPOSAL, NOT ACTIVE

> Status: waiting for a human decision. Nothing in this file runs. No public repo, bucket, route or GitHub workflow
> exists for it yet. The scripts below are drafts kept as text: do not copy them to `scripts/` or `.github/workflows/`
> until the hosting is decided.

## What the app already does (src/update.rs)
At launch and every 30 min the app GETs a manifest, by default `update::MANIFEST_URL`:

```
https://github.com/decocms/chat-desktop-releases/releases/latest/download/latest.json
```

(a placeholder: that repo doesn't exist, the URL 404s and the app stays quiet; `DECO_UPDATE_URL` overrides it).
The manifest:

```json
{ "version": "0.4.0", "url": "https://…/deco.chat-0.4.0-arm64.zip", "sha256": "<64 hex>", "notes": "optional" }
```

- `version`: semver, compared with the build's `CARGO_PKG_VERSION`; only a greater one shows the card.
- `url`: https (redirects are followed); the zip `scripts/release.sh` makes (`ditto -c -k --keepParent` of
  `deco.chat Desktop.app`).
- `sha256`: of that zip. The app refuses a mismatch, an app inside whose `CFBundleIdentifier` isn't
  `com.decocms.chat.desktop`, and one whose `CFBundleShortVersionString` isn't `version` (else the card would come back
  after the reopen).

decocms/chat-desktop is private, so neither the app nor a teammate without `gh` can read its releases: the manifest and
the zip must be somewhere public.

## Options
- **A (recommended): a public repo `decocms/chat-desktop-releases` with only release assets.** GitHub serves
  `releases/latest/download/<asset>` as a redirect to the newest (non-draft, non-prerelease) release's asset, so the
  app's constant needs no change and there is no infra to run. The code stays private; only the zip and `latest.json`
  are public.
- **B: an R2 bucket / a route on chat.decocms.com** (e.g. `https://chat.decocms.com/desktop/latest.json`). Same
  manifest; change `MANIFEST_URL` and the upload step (wrangler / S3 API instead of `gh release create`).

Either way the trust is HTTPS to the manifest host plus who can write there: the zip is ad hoc signed and not
notarized. A later step could sign the manifest (an ed25519 key whose public half is compiled into the app).

## Draft: `scripts/publish-latest.sh` (option A)

```sh
#!/bin/sh
# DRAFT, not active. Writes target/latest.json for the zip scripts/release.sh made; with --publish, uploads the zip
# and the manifest as a release of the public releases repo (the app reads releases/latest/download/latest.json).
#   scripts/release.sh && scripts/publish-latest.sh [--publish]
set -eu
cd "$(dirname "$0")/.."
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
ZIP="target/deco.chat-$VERSION-arm64.zip"
[ -f "$ZIP" ] || { echo "$ZIP missing: run scripts/release.sh first"; exit 1; }
REPO=decocms/chat-desktop-releases   # pending the hosting decision
URL="https://github.com/$REPO/releases/download/v$VERSION/deco.chat-$VERSION-arm64.zip"
SHA=$(shasum -a 256 "$ZIP" | cut -d' ' -f1)
NOTES=${NOTES:-"deco.chat desktop $VERSION"}
python3 -I -c 'import json, sys; print(json.dumps(dict(zip(["version", "url", "sha256", "notes"], sys.argv[1:])), ensure_ascii=False))' \
  "$VERSION" "$URL" "$SHA" "$NOTES" > target/latest.json
cat target/latest.json
if [ "${1:-}" = --publish ]; then
  gh release create "v$VERSION" "$ZIP" target/latest.json -R "$REPO" --title "deco.chat desktop $VERSION" --notes "$NOTES"
fi
```

## Draft: `.github/workflows/release.yml` (option A)

```yaml
# DRAFT, not active: needs the releases repo and a RELEASES_TOKEN secret (contents: write on it).
name: release
on:
  push:
    tags: ["v*"]
jobs:
  macos-arm64:
    runs-on: macos-14 # Apple Silicon
    permissions:
      contents: write # the private release on this repo (what scripts/install.sh reads today)
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - name: The tag is Cargo.toml's version
        run: test "v$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)" = "$GITHUB_REF_NAME"
      - run: cargo test
      - name: Bundle and zip (scripts/release.sh without its gh step)
        run: |
          scripts/bundle.sh
          ditto -c -k --keepParent "target/deco.chat Desktop.app" "target/deco.chat-${GITHUB_REF_NAME#v}-arm64.zip"
      - name: Private release
        env:
          GH_TOKEN: ${{ github.token }}
        run: gh release create "$GITHUB_REF_NAME" target/deco.chat-*-arm64.zip --generate-notes
      - name: Public zip + latest.json (what the app reads)
        env:
          GH_TOKEN: ${{ secrets.RELEASES_TOKEN }}
        run: scripts/publish-latest.sh --publish
```

## Once decided
- Create the public source, put the scripts above in place, and set `MANIFEST_URL` if it isn't option A's URL.
- README: an install that doesn't need `gh` (download the public zip, or a public `install.sh` that reads
  `latest.json`).
