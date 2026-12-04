#!/bin/sh
# The deco.chat app for Windows and Linux (scripts/bundle.sh is macOS): a release build with the deco-chat CLI and
# herdr-core (hc) beside the executable (tray.rs runs that deco-chat as the menu bar core), versioned as the release
# (DECO_CHAT_APP_VERSION, the version the core compares; no Info.plist here). .github/workflows/release.yml runs it
# on its Windows and Linux runners, with the files of scripts/bins.ts:
#   APP_VERSION=1.11.0 APP_TARGET=<triple> APP_CLI=<deco-chat[.exe]> APP_HC=<hc[.exe]> \
#     APP_LICENSES=<herdr-core's LICENSE, THIRD-PARTY-NOTICES> [APP_CONPTY=<hc's conpty/, Windows>] scripts/package.sh
# Out, in target/:
#   Windows: deco.chat.msi (WiX 4+ `wix` on PATH; per machine in Program Files\deco.chat, a Start menu shortcut, and the
#            Tauri tray's UpgradeCode, so installing it replaces that app)
#   Linux:   deco.chat.AppImage (appimagetool on PATH or APPIMAGETOOL=<path>) and deco.chat.deb (dpkg-deb)
# The folder that goes in either is target/deco.chat/ (the app, deco-chat, hc, licenses/, conpty/).
# No signature (as the Tauri tray's: Windows SmartScreen asks once). No bundled WebView2 or WebKit: see AGENTS.md.
set -eu
cd "$(dirname "$0")/.."
: "${APP_VERSION:?x.y.z}" "${APP_TARGET:?target triple}" "${APP_CLI:?deco-chat binary}" "${APP_HC:?hc binary}"
case "$APP_VERSION" in [0-9]*.[0-9]*.[0-9]*) ;; *) echo "package.sh: version '$APP_VERSION' is not x.y.z" >&2; exit 1 ;; esac
case "$APP_TARGET" in *windows*) EXE=.exe ;; *) EXE= ;; esac
DECO_CHAT_APP_VERSION="$APP_VERSION" cargo build --release --target "$APP_TARGET" ${APP_FEATURES:+--features "$APP_FEATURES"}
DIR=target/deco.chat
rm -rf "${DIR:?}"
mkdir -p "$DIR"
cp "target/$APP_TARGET/release/deco-chat-desktop$EXE" "$DIR/"
cp "$APP_CLI" "$DIR/deco-chat$EXE"
cp "$APP_HC" "$DIR/hc$EXE"
chmod 755 "$DIR"/*
if [ -n "${APP_LICENSES:-}" ]; then
  mkdir -p "$DIR/licenses"
  cp -R "$APP_LICENSES" "$DIR/licenses/herdr-core"
fi
[ -z "${APP_CONPTY:-}" ] || cp -R "$APP_CONPTY" "$DIR/conpty"

if [ -n "$EXE" ]; then
  # wix wants Windows paths (Git Bash on the runner)
  win() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
  wix build -arch x64 -d Version="$APP_VERSION" -d AppDir="$(win "$PWD/$DIR")" -d Icon="$(win "$PWD/assets/icon.ico")" \
    -o target/deco.chat.msi scripts/deco.chat.wxs
  echo "target/deco.chat.msi ($APP_VERSION)"
  exit 0
fi

DESKTOP="[Desktop Entry]
Type=Application
Name=deco.chat
Comment=deco.chat rooms, and your agents from the menu bar
Exec=deco-chat-desktop
Icon=deco.chat
Categories=Network;Chat;
StartupWMClass=deco-chat-desktop
"
# AppImage: the folder as usr/bin, AppRun starts the app from there (its deco-chat and hc beside it).
APPDIR=target/deco.chat.AppDir
rm -rf "${APPDIR:?}"
mkdir -p "$APPDIR/usr"
cp -R "$DIR" "$APPDIR/usr/bin"
printf '%s' "$DESKTOP" > "$APPDIR/deco.chat.desktop"
cp assets/icon.png "$APPDIR/deco.chat.png"
printf '#!/bin/sh\nexec "$(dirname "$(readlink -f "$0")")/usr/bin/deco-chat-desktop" "$@"\n' > "$APPDIR/AppRun"
chmod 755 "$APPDIR/AppRun"
ARCH=x86_64 "${APPIMAGETOOL:-appimagetool}" --no-appstream "$APPDIR" target/deco.chat.AppImage
# .deb: /usr/bin as the Tauri tray's (the app, deco-chat, hc), licenses in /usr/share/doc.
DEB=target/deco.chat.deb.d
rm -rf "${DEB:?}"
mkdir -p "$DEB/DEBIAN" "$DEB/usr/bin" "$DEB/usr/share/applications" "$DEB/usr/share/icons/hicolor/256x256/apps" "$DEB/usr/share/doc/deco-chat"
cp "$DIR/deco-chat-desktop" "$DIR/deco-chat" "$DIR/hc" "$DEB/usr/bin/"
[ ! -d "$DIR/licenses" ] || cp -R "$DIR/licenses" "$DEB/usr/share/doc/deco-chat/"
printf '%s' "$DESKTOP" > "$DEB/usr/share/applications/deco.chat.desktop"
cp assets/icon.png "$DEB/usr/share/icons/hicolor/256x256/apps/deco.chat.png"
cat > "$DEB/DEBIAN/control" <<CONTROL
Package: deco-chat
Version: $APP_VERSION
Architecture: amd64
Maintainer: decocms <noreply@decocms.com>
Section: net
Priority: optional
Homepage: https://chat.decocms.com
Depends: libc6 (>= 2.35), libgl1, libegl1, libxkbcommon-x11-0, xdg-utils
Description: deco.chat
 Your deco.chat rooms in a window, and the menu bar app that keeps your agents running.
CONTROL
dpkg-deb --root-owner-group --build "$DEB" target/deco.chat.deb
echo "target/deco.chat.AppImage target/deco.chat.deb ($APP_VERSION)"
