#!/bin/sh
# Installs (or updates) deco.chat.app in /Applications from the newest release of decocms/chat-desktop.
# Needs the GitHub CLI logged in with access to decocms (`gh auth login`). Apple Silicon Macs.
#   gh api repos/decocms/chat-desktop/contents/scripts/install.sh --jq .content | base64 -d | sh
set -eu
[ "$(uname -m)" = arm64 ] || { echo "deco.chat desktop runs on Apple Silicon Macs only for now"; exit 1; }
TMP=$(mktemp -d)
trap 'rm -rf "${TMP:?}"' EXIT
gh release download -R decocms/chat-desktop -p 'deco.chat-*-arm64.zip' -D "$TMP"
ditto -x -k "$TMP"/deco.chat-*-arm64.zip "$TMP"
# Not notarized yet: drop the download quarantine so macOS opens it.
xattr -dr com.apple.quarantine "$TMP/deco.chat.app" 2>/dev/null || true
APP=/Applications/deco.chat.app
if [ -e "$APP" ]; then
  # only replace our own app, never another deco.chat.app
  [ "$(defaults read "$APP/Contents/Info" CFBundleIdentifier 2>/dev/null)" = com.decocms.chat.desktop ] \
    || { echo "$APP exists and is another app; move it away first"; exit 1; }
  rm -rf "$APP"
fi
mv "$TMP/deco.chat.app" /Applications/
echo "Installed /Applications/deco.chat.app"
open /Applications/deco.chat.app
