#!/bin/sh
# This Mac's /Applications/deco.chat Desktop.app ← the current checkout. A running copy notices its executable
# changed and reopens itself (src/update.rs): after 10 s without input, in the background unless it has focus.
#   scripts/dev-install.sh
set -eu
cd "$(dirname "$0")/.."
scripts/bundle.sh
ditto "target/deco.chat Desktop.app" "/Applications/deco.chat Desktop.app"
echo "installed /Applications/deco.chat Desktop.app"
