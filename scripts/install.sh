#!/bin/sh
# Installs (or updates) deco.chat Desktop.app in /Applications from the newest release of decocms/chat-desktop (this
# repo's own prototype builds; the app for everyone, every system, is decocms/chat's tray-v release: README.md).
# Needs the GitHub CLI logged in (`gh auth login`). Apple Silicon Macs. Once installed, the app updates itself (the
# sidebar foot's "Nova versão" row, src/selfupdate.rs); rerun this script to install, or to update by hand.
#   gh api repos/decocms/chat-desktop/contents/scripts/install.sh --jq .content | base64 -d | sh
set -eu
[ "$(uname -s)-$(uname -m)" = Darwin-arm64 ] || { echo "this script installs this repo's own Apple Silicon builds; for every system see https://github.com/decocms/chat-desktop#install"; exit 1; }
TMP=$(mktemp -d)
trap 'rm -rf "${TMP:?}"' EXIT
gh release download -R decocms/chat-desktop -p "deco.chat-*-arm64.zip" -D "$TMP"
ditto -x -k "$TMP"/deco.chat-*-arm64.zip "$TMP"
# Not notarized yet: drop the download quarantine so macOS opens it.
xattr -dr com.apple.quarantine "$TMP/deco.chat Desktop.app" 2>/dev/null || true
APP="/Applications/deco.chat Desktop.app"
if [ -e "$APP" ]; then
  # only replace our own app, never another app with that name
  [ "$(defaults read "$APP/Contents/Info" CFBundleIdentifier 2>/dev/null)" = com.decocms.chat.desktop ] \
    || { echo "$APP exists and is another app; move it away first"; exit 1; }
  rm -rf "$APP"
fi
mv "$TMP/deco.chat Desktop.app" /Applications/
echo "Installed $APP"
open "$APP"
