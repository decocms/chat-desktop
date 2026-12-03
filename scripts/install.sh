#!/bin/sh
# This script used to install "deco.chat Desktop.app" from this repo's own v0.x releases. That standalone app is
# retired (Dec 2026): the desktop client ships only inside the deco.chat app (window + menu bar in one), built by
# this repo's .github/workflows/release.yml and installed by decocms/chat's setup.sh. Kept so the old one-liner
#   gh api repos/decocms/chat-desktop/contents/scripts/install.sh --jq .content | base64 -d | sh
# tells people where the app went instead of failing. It installs nothing.
cat >&2 <<'EOF'
deco.chat Desktop is retired: the desktop app now ships only as deco.chat (your rooms in a window, and the menu bar
app that keeps your agents running). Install or update it with:

  curl -fsSL https://chat.decocms.com/setup.sh | sh

Windows: https://github.com/decocms/chat/releases/latest/download/deco.chat-windows-x86_64.msi
Then quit "deco.chat Desktop" and move /Applications/deco.chat Desktop.app to the Trash: it gets no more updates.
Your session and room cache carry over (same app id and folders).
EOF
exit 1
