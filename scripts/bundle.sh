#!/bin/sh
# deco.chat Desktop.app in target/: a release build wrapped in a macOS bundle by hand (Info.plist, and the icon of
# decocms/chat's own tray app, tray/icons/icon.icns, copied to assets/AppIcon.icns). No bun, no cargo-bundle.
# Not signed with a certificate and not notarized (only the linker's ad hoc signature): it runs on this Mac.
# Copy it to /Applications yourself if you want it there.
#   scripts/bundle.sh          → target/deco.chat Desktop.app
#   open "target/deco.chat Desktop.app"
set -eu
cd "$(dirname "$0")/.."
cargo build --release
APP="target/deco.chat Desktop.app"
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
rm -rf "${APP:?}"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/deco-chat-desktop "$APP/Contents/MacOS/deco-chat-desktop"
cp assets/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>deco.chat Desktop</string>
  <key>CFBundleDisplayName</key><string>deco.chat Desktop</string>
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
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
# ad hoc signature over the whole bundle (Info.plist and resources sealed), so other Macs open it
codesign --force --sign - "$APP"
echo "$APP ($VERSION, $(du -sh "$APP" | cut -f1))"
