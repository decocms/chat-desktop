#!/bin/sh
# A release build wrapped in a macOS bundle by hand (Info.plist, and the icon of decocms/chat's own tray app,
# tray/icons/icon.icns, copied to assets/AppIcon.icns). No bun, no cargo-bundle.
# Signs ad hoc only; release.yml then signs with Developer ID and notarizes (scripts/sign-mac.sh, notarize-mac.sh).
# The only app is deco.chat, which this repo's .github/workflows/release.yml builds with this script (AGENTS.md,
# "Release / deploy"): the same binary as the app's executable, with the deco-chat CLI beside it in
# Contents/MacOS (tray.rs runs it as the menu bar core; scripts/bins.ts makes it; no hc: it hosts the agents' terminals
# itself), named deco.chat.app,
# versioned as the release (Cargo.toml's version; the core compares it):
#   APP_NAME=deco.chat APP_VERSION=1.11.0 APP_TARGET=aarch64-apple-darwin APP_CLI=<deco-chat> \
#     scripts/bundle.sh   → target/deco.chat.app
# Locally, without APP_*: target/deco.chat.app too, versioned as Cargo.toml, with no CLI inside (so no menu bar icon):
#   scripts/bundle.sh && open target/deco.chat.app
# (scripts/dev-install.sh puts a local build into the installed deco.chat.app instead.)
# APP_FEATURES=calls builds the call engine in (needs LK_CUSTOM_WEBRTC from scripts/webrtc.sh, AGENTS.md "Calls").
# No LSUIElement: the window shows with its Dock icon; in the menu bar only, tray.rs switches the activation policy.
set -eu
cd "$(dirname "$0")/.."
NAME="${APP_NAME:-deco.chat}"
VERSION="${APP_VERSION:-$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)}"
case "$VERSION" in [0-9]*.[0-9]*.[0-9]*) ;; *) echo "bundle.sh: version '$VERSION' is not x.y.z" >&2; exit 1 ;; esac
if [ -n "${APP_TARGET:-}" ]; then
  cargo build --release --target "$APP_TARGET" ${APP_FEATURES:+--features "$APP_FEATURES"}
  EXE="target/$APP_TARGET/release/deco-chat-desktop"
else
  cargo build --release ${APP_FEATURES:+--features "$APP_FEATURES"}
  EXE=target/release/deco-chat-desktop
fi
APP="target/$NAME.app"
rm -rf "${APP:?}"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$EXE" "$APP/Contents/MacOS/deco-chat-desktop"
[ -z "${APP_CLI:-}" ] || install -m 755 "$APP_CLI" "$APP/Contents/MacOS/deco-chat"
cp assets/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
# the deco look for the Herdr app (herdr/README.md): tray.rs install_herdr_look runs its install.sh at launch, which
# takes Inter from ../assets
cp -R herdr "$APP/Contents/Resources/herdr"
mkdir -p "$APP/Contents/Resources/assets"
cp assets/Inter-Regular.ttf assets/Inter-SemiBold.ttf assets/Inter-LICENSE.txt "$APP/Contents/Resources/assets/"
# The microphone's usage text only in a build with native calls: with it, any audio this app opens in-process can make
# macOS ask for the microphone (TCC); without it, a request is refused without a prompt. The speech recognition's text
# with it (dictation's live words, src/speech_mac.rs): without it the app never asks (asking would abort it).
MIC_KEY=
case ",$(printf %s "${APP_FEATURES:-}" | tr " " ,)," in *,calls,*)
  MIC_KEY='  <key>NSMicrophoneUsageDescription</key><string>O deco.chat usa o microfone nas calls das suas salas e para ditar texto.</string>
  <key>NSSpeechRecognitionUsageDescription</key><string>O deco.chat reconhece sua fala neste Mac para mostrar o texto enquanto você dita.</string>
' ;;
esac
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>com.decocms.chat.desktop</string>
  <key>CFBundleExecutable</key><string>deco-chat-desktop</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.social-networking</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
$MIC_KEY  <key>CFBundleURLTypes</key><array><dict>
    <key>CFBundleURLName</key><string>com.decocms.chat.link</string>
    <key>CFBundleURLSchemes</key><array><string>decochat</string></array>
  </dict></array>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
# ad hoc signature over the whole bundle and the programs in it (Info.plist and resources sealed), so other Macs open it
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"
echo "$APP ($VERSION, $(du -sh "$APP" | cut -f1))"
