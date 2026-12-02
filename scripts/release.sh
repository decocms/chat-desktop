#!/bin/sh
# Builds deco.chat Desktop.app (scripts/bundle.sh), zips it and publishes it as a GitHub release of decocms/chat-desktop,
# tagged v<Cargo.toml version>. Bump the version in Cargo.toml first. Apple Silicon only (built on this Mac).
# The release also carries the update manifest the app reads (src/selfupdate.rs): latest-macos-arm64.json,
# {version, url, sha256, notes}; the app fetches it from releases/latest/download/ (the repo is public: no token).
#   scripts/release.sh
#   NO_PUBLISH=1 scripts/release.sh   # only the zip and the manifest in target/ (a local feed for tests)
set -eu
cd "$(dirname "$0")/.."
scripts/bundle.sh
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
VERSION="${APP_VERSION:-$VERSION}"
ZIP="target/deco.chat-$VERSION-arm64.zip"
MANIFEST="target/latest-macos-arm64.json"
rm -f "$ZIP" "$MANIFEST"
ditto -c -k --keepParent "target/deco.chat Desktop.app" "$ZIP"
SHA=$(shasum -a 256 "$ZIP" | cut -d ' ' -f 1)
URL="${UPDATE_URL:-https://github.com/decocms/chat-desktop/releases/download/v$VERSION/deco.chat-$VERSION-arm64.zip}"
printf '{"version":"%s","url":"%s","sha256":"%s","notes":""}\n' "$VERSION" "$URL" "$SHA" > "$MANIFEST"
echo "$MANIFEST: $(cat "$MANIFEST")"
[ -z "${NO_PUBLISH:-}" ] || exit 0
gh release create "v$VERSION" "$ZIP" "$MANIFEST" -R decocms/chat-desktop --title "deco.chat desktop $VERSION" --generate-notes
