#!/bin/sh
# Signs a built deco.chat.app (scripts/bundle.sh's target/deco.chat.app) for release.yml, inside out:
#   MAC_SIGN_IDENTITY=<Developer ID Application identity: name or SHA-1> scripts/sign-mac.sh <app>
# With an identity: every program in Contents/MacOS with the hardened runtime and a secure timestamp (what
# notarization asks for), each with its own entitlements (scripts/macos/; plain plists: AMFI refuses XML comments):
# - deco-chat (the CLI, `bun build --compile`, JavaScriptCore): allow-jit. Without it the hardened runtime refuses
#   MAP_JIT and JSC falls back to its interpreter: it runs ~9x slower (measured Dec 2026, arm64 and x86_64 under
#   Rosetta); allow-jit alone gives the full speed, as in zapzero's Bun sidecar;
# - hc: none;
# - the bundle (signs the app's executable, seals Info.plist and Resources): device.audio-input, since native calls
#   (--features calls) open the microphone in-process and the hardened runtime refuses it without this entitlement. No --deep when
# signing (Apple: sign each piece with its own options); --deep only to verify.
# Without MAC_SIGN_IDENTITY (no secrets: forks, local builds, the repo before the certificate exists): the ad hoc
# signature as before (Apple Silicon does not run unsigned code; Gatekeeper warns about a downloaded copy).
# Notarizing and stapling are scripts/notarize-mac.sh.
set -eu
APP="${1:?usage: sign-mac.sh <path to .app>}"
[ -d "$APP/Contents/MacOS" ] || { echo "sign-mac.sh: $APP is not an app bundle" >&2; exit 1; }
cd "$(dirname "$0")"
ENT="$PWD/macos"
cd - >/dev/null
ID="${MAC_SIGN_IDENTITY:-}"
MAIN=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$APP/Contents/Info.plist")

if [ -z "$ID" ]; then
  codesign --force --deep --sign - "$APP"
  codesign --verify --deep --strict "$APP"
  echo "sign-mac.sh: $APP ad hoc (no MAC_SIGN_IDENTITY)"
  exit 0
fi

# MAC_KEYCHAIN: the keychain holding the identity (release.yml's temporary one), else the search list
sign() { codesign --force --timestamp --options runtime ${MAC_KEYCHAIN:+--keychain "$MAC_KEYCHAIN"} --sign "$ID" "$@"; }
for f in "$APP/Contents/MacOS/"*; do
  [ "$(basename "$f")" = "$MAIN" ] && continue
  case "$(basename "$f")" in
    deco-chat) sign --entitlements "$ENT/deco-chat.entitlements" "$f" ;;
    *) sign "$f" ;;
  esac
done
sign --entitlements "$ENT/app.entitlements" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
# Every program in it must carry the same team and the hardened runtime, or notarization refuses the whole app.
team=$(codesign -dv "$APP" 2>&1 | sed -n 's/^TeamIdentifier=//p')
case "$ID" in -) ;; *) case "$team" in ""|"not set") echo "sign-mac.sh: $APP has no Team ID" >&2; exit 1 ;; esac ;; esac
for f in "$APP/Contents/MacOS/"*; do
  info=$(codesign -dv "$f" 2>&1)
  printf %s "$info" | grep -q "^TeamIdentifier=$team\$" || { echo "sign-mac.sh: $f is not signed by team $team" >&2; exit 1; }
  printf %s "$info" | grep -q 'flags=.*runtime' || { echo "sign-mac.sh: $f has no hardened runtime" >&2; exit 1; }
done
echo "sign-mac.sh: $APP signed by team $team (hardened runtime)"
