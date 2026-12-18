#!/bin/sh
# Notarizes a signed deco.chat.app or .dmg with Apple and staples the ticket to it, so a downloaded copy opens without
# the Gatekeeper warning, offline too:
#   scripts/notarize-mac.sh <app or dmg>
# release.yml runs it twice per Mac: on the .app signed by scripts/sign-mac.sh (stapled before it goes into the
# .app.tar.gz and the .dmg), then on the .dmg made from that stapled app (signed with the same identity).
# Credentials, the first that is set (release.yml passes them from the repository's secrets):
# - App Store Connect team API key: APPLE_API_KEY_PATH (the AuthKey_<id>.p8 file), APPLE_API_KEY (key id),
#   APPLE_API_ISSUER (issuer id). Individual API keys cannot notarize (Apple's docs): it must be a Team key.
# - Apple ID: APPLE_ID, APPLE_PASSWORD (an app-specific password), APPLE_TEAM_ID.
# - Locally: NOTARY_PROFILE, a keychain profile made once with `xcrun notarytool store-credentials`.
set -eu
P="${1:?usage: notarize-mac.sh <app or dmg>}"
P="${P%/}"
if [ -n "${APPLE_API_KEY_PATH:-}" ]; then
  set -- --key "$APPLE_API_KEY_PATH" --key-id "${APPLE_API_KEY:?}" --issuer "${APPLE_API_ISSUER:?}"
elif [ -n "${APPLE_ID:-}" ]; then
  set -- --apple-id "$APPLE_ID" --password "${APPLE_PASSWORD:?}" --team-id "${APPLE_TEAM_ID:?}"
elif [ -n "${NOTARY_PROFILE:-}" ]; then
  set -- --keychain-profile "$NOTARY_PROFILE"
else
  echo "notarize-mac.sh: no credentials (APPLE_API_KEY_PATH, APPLE_ID or NOTARY_PROFILE)" >&2
  exit 1
fi
case "$P" in
  *.app)
    # notarytool takes a .zip, .pkg or .dmg: the app goes up as a zip (ditto keeps the bundle as codesign sealed it)
    tmp=$(mktemp -d)
    trap 'rm -rf "${tmp:?}"' EXIT
    up="$tmp/$(basename "$P").zip"
    ditto -c -k --keepParent "$P" "$up"
    ;;
  *.dmg) up="$P" ;;
  *) echo "notarize-mac.sh: $P is neither a .app nor a .dmg" >&2; exit 1 ;;
esac
out=$(xcrun notarytool submit "$up" "$@" --wait --timeout 45m --output-format json) || true
echo "$out"
id=$(printf %s "$out" | sed -n 's/.*"id" *: *"\([^"]*\)".*/\1/p' | head -n 1)
status=$(printf %s "$out" | sed -n 's/.*"status" *: *"\([^"]*\)".*/\1/p' | head -n 1)
if [ "$status" != Accepted ]; then
  # notarytool can exit 0 with "Invalid": the log says which file and why
  [ -z "$id" ] || xcrun notarytool log "$id" "$@" || true
  echo "notarize-mac.sh: notarization ${status:-failed} for $P" >&2
  exit 1
fi
xcrun stapler staple "$P"
xcrun stapler validate "$P"
# What Gatekeeper decides for a downloaded copy
case "$P" in
  *.app) spctl --assess --type execute -vv "$P" ;;
  *.dmg) spctl --assess --type open --context context:primary-signature -vv "$P" ;;
esac
echo "notarize-mac.sh: $P notarized and stapled"
