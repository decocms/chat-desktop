#!/bin/sh
# Builds deco.chat Desktop.app (scripts/bundle.sh), zips it and publishes it as a GitHub release of decocms/chat-desktop,
# tagged v<Cargo.toml version>. Bump the version in Cargo.toml first. Apple Silicon only (built on this Mac).
#   scripts/release.sh
set -eu
cd "$(dirname "$0")/.."
scripts/bundle.sh
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
ZIP="target/deco.chat-$VERSION-arm64.zip"
rm -f "$ZIP"
ditto -c -k --keepParent "target/deco.chat Desktop.app" "$ZIP"
gh release create "v$VERSION" "$ZIP" -R decocms/chat-desktop --title "deco.chat desktop $VERSION" --generate-notes
