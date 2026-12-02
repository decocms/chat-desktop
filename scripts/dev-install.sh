#!/bin/sh
# This Mac's deco.chat app ← the current checkout's binary. The installed app is the release's
# ~/Applications/deco.chat.app (setup.sh: the desktop binary + the deco-chat CLI + hc); only its executable is
# replaced, the CLI and hc stay the release's. The app is quit and opened again (its core and runner restart; the
# agents in herdr-core keep running). Without an installed app it falls back to /Applications/deco.chat Desktop.app.
#   scripts/dev-install.sh
set -eu
cd "$(dirname "$0")/.."
APP="$HOME/Applications/deco.chat.app"
if [ ! -x "$APP/Contents/MacOS/deco-chat" ]; then
  scripts/bundle.sh
  ditto "target/deco.chat Desktop.app" "/Applications/deco.chat Desktop.app"
  echo "installed /Applications/deco.chat Desktop.app"
  exit 0
fi
cargo build --release --quiet
osascript -e 'quit app id "com.decocms.chat.desktop"' 2>/dev/null || true
for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -qf "$APP/Contents/MacOS/deco-chat-desktop" || break; sleep 1; done
# a quit event can be taken as a close (the app hides to the menu bar): then end it, and its core with it
if pgrep -qf "$APP/Contents/MacOS/deco-chat-desktop"; then
  pkill -TERM -f "$APP/Contents/MacOS/deco-chat-desktop" || true
  sleep 2
  pkill -TERM -f "$APP/Contents/MacOS/deco-chat watch" || true
fi
cp target/release/deco-chat-desktop "$APP/Contents/MacOS/deco-chat-desktop"
codesign --force --deep -s - "$APP" 2>/dev/null
open "$APP"
echo "installed into $APP ($(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist"), binary from $(git rev-parse --short HEAD))"
