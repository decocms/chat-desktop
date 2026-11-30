#!/bin/sh
# deco.chat GPUI.app in gpui/target/: the GPUI build (gpui/) wrapped in a macOS bundle, like scripts/bundle.sh does
# for the egui app. Its own bundle id, so both apps can be open side by side; the person session file is shared.
# Ad hoc signed, not notarized: it runs on this Mac.
#   scripts/bundle-gpui.sh && open "gpui/target/deco.chat GPUI.app"
set -eu
cd "$(dirname "$0")/../gpui"
cargo build --release
APP="target/deco.chat GPUI.app"
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
rm -rf "${APP:?}"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/deco-chat-gpui "$APP/Contents/MacOS/deco-chat-gpui"
cp ../assets/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>deco.chat GPUI</string>
  <key>CFBundleDisplayName</key><string>deco.chat GPUI</string>
  <key>CFBundleIdentifier</key><string>com.decocms.chat.desktop.gpui</string>
  <key>CFBundleExecutable</key><string>deco-chat-gpui</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.social-networking</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
codesign --force --sign - "$APP"
echo "gpui/$APP ($VERSION, $(du -sh "$APP" | cut -f1))"
