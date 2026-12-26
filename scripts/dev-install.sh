#!/bin/sh
# This Mac's deco.chat app ← the current checkout's binary (a dev tool: releases are .github/workflows/release.yml's,
# AGENTS.md "Release / deploy"). The installed app is the release's deco.chat.app (setup.sh: the desktop binary + the deco-chat
# CLI), in ~/Applications or /Applications (the .dmg), the same places setup.sh looks; DECO_CHAT_APP=<path> picks
# another. Only its executable is replaced: the CLI and Info.plist (the version the core compares) stay the
# release's, and the next update (a newer release) replaces this build. The app is quit and opened again (its core and
# runner restart; the agents end with it and open again with their conversation).
#   scripts/dev-install.sh
set -eu
cd "$(dirname "$0")/.."
APP="${DECO_CHAT_APP:-}"
if [ -z "$APP" ]; then
  for a in "$HOME/Applications/deco.chat.app" "/Applications/deco.chat.app"; do
    if [ -x "$a/Contents/MacOS/deco-chat" ]; then APP="$a"; break; fi
  done
fi
if [ -z "$APP" ] || [ ! -x "$APP/Contents/MacOS/deco-chat" ]; then
  echo "dev-install.sh: no installed deco.chat.app (with its deco-chat CLI) to put this build in. Install it first:" >&2
  echo "  curl -fsSL https://chat.decocms.com/setup.sh | sh" >&2
  echo "(or try a build without installing it: scripts/bundle.sh && open target/deco.chat.app)" >&2
  exit 1
fi
cargo build --release --quiet
# pgrep and pkill -f read a regular expression: escape the path (the dot in deco.chat.app)
RE=$(printf '%s' "$APP" | sed 's/[][\\.*^$+?(){}|]/\\&/g')
osascript -e 'quit app id "com.decocms.chat.desktop"' 2>/dev/null || true
for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -qf "$RE/Contents/MacOS/deco-chat-desktop" || break; sleep 1; done
# a quit event can be taken as a close (the app hides to the menu bar): then end it, and its core with it
if pgrep -qf "$RE/Contents/MacOS/deco-chat-desktop"; then
  pkill -TERM -f "$RE/Contents/MacOS/deco-chat-desktop" || true
  sleep 2
  pkill -TERM -f "$RE/Contents/MacOS/deco-chat watch" || true
fi
cp target/release/deco-chat-desktop "$APP/Contents/MacOS/deco-chat-desktop"
codesign --force --deep -s - "$APP" 2>/dev/null
open "$APP"
echo "installed into $APP ($(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist"), binary from $(git rev-parse --short HEAD))"
