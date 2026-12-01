#!/bin/sh
# Puts the deco layout, its themes and its mod into Herdr's folder (~/.config/herdr-app, or $HERDR_APP_HOME).
# Idempotent: overwrites only deco's own files; never touches settings.json, keys.json or the shown layout.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
dest=${HERDR_APP_HOME:-"$HOME/.config/herdr-app"}
[ -d "$dest" ] || { echo "no Herdr folder at $dest" >&2; exit 1; }

mkdir -p "$dest/layouts" "$dest/themes" "$dest/mods/deco/fonts"
cp "$here/layouts/deco.json" "$here/layouts/deco.svg" "$dest/layouts/"
cp "$here/themes/deco-light.json" "$here/themes/deco-dark.json" "$dest/themes/"
# the mod's own files only: mods/deco/.rooms (room icons the mod copies there) stays
cp "$here/mods/deco/main.js" "$here/mods/deco/mod.json" "$here/mods/deco/star.svg" "$here/mods/deco/plus.svg" "$dest/mods/deco/"
# Inter, as the desktop app and the web use (OFL), from this repo's assets
cp "$here/../assets/Inter-Regular.ttf" "$here/../assets/Inter-SemiBold.ttf" "$here/../assets/Inter-LICENSE.txt" "$dest/mods/deco/fonts/"

echo "installed in $dest: layouts/deco.json, themes/deco-{light,dark}.json, mods/deco/"
if command -v herdr-app >/dev/null 2>&1; then
  herdr-app check "$dest/mods/deco"
fi
echo 'switch: herdr-app do layout.switch --name deco   (or Settings → Look, or ctrl-shift-l)'
