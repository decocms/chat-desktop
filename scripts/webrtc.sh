#!/bin/sh
# The prebuilt libwebrtc the `calls` feature links (crate webrtc-sys, LiveKit's build of Google's WebRTC), fetched here
# and checked against a pinned SHA-256 instead of by webrtc-sys's build script (which downloads whatever the release
# holds, unchecked). Prints the folder to give webrtc-sys as LK_CUSTOM_WEBRTC; in GitHub Actions it also writes it to
# $GITHUB_ENV.
#   scripts/webrtc.sh <target triple> [dir]     (dir: where to unpack; default target/webrtc)
# The tag is webrtc-sys-build's WEBRTC_TAG for the libwebrtc crate in Cargo.lock: bump the crate, bump these pins
# (the release's assets list their sha256 digests: `gh release view <tag> -R livekit/rust-sdks --json assets`).
set -eu
TAG=webrtc-a545de4
TARGET="${1:?target triple}"
DIR="${2:-target/webrtc}"
case "$TARGET" in
  aarch64-apple-darwin) NAME=mac-arm64; SUM=153a1f1a268b812b4a501deda6505037f29481691efec52be817f560ff09e206 ;;
  x86_64-apple-darwin) NAME=mac-x64; SUM=c53d7d20277f7729956854f1268c372360f08732520136b559034eedae0980a2 ;;
  x86_64-pc-windows-msvc) NAME=win-x64; SUM=862403fcb248c7d8803487e4c22b8821c6130e89100cb9c69be95ef45ff46146 ;;
  x86_64-unknown-linux-gnu) NAME=linux-x64; SUM=2ece73b9a72a2cacd73d0c62ac3a414e202f37885c3c8f49dddb43c1443ac0bd ;;
  *) echo "webrtc.sh: no pinned libwebrtc for $TARGET" >&2; exit 1 ;;
esac
ZIP="webrtc-$NAME-release.zip"
OUT="$DIR/$TAG/$NAME-release"
if [ ! -f "$OUT/.verified" ]; then
  mkdir -p "$DIR/$TAG"
  curl -fsSL --retry 3 -o "$DIR/$TAG/$ZIP" "https://github.com/livekit/rust-sdks/releases/download/$TAG/$ZIP"
  # from stdin: given a Windows path, sha256sum escapes its output line with a leading backslash
  if command -v sha256sum >/dev/null 2>&1; then got=$(sha256sum < "$DIR/$TAG/$ZIP" | cut -d' ' -f1); else got=$(shasum -a 256 < "$DIR/$TAG/$ZIP" | cut -d' ' -f1); fi
  if [ "$got" != "$SUM" ]; then
    echo "webrtc.sh: $ZIP has sha256 $got, pinned $SUM" >&2
    rm -f "$DIR/$TAG/$ZIP"
    exit 1
  fi
  rm -rf "$OUT" "$DIR/$TAG/unpack"
  mkdir -p "$DIR/$TAG/unpack"
  # the zip's root is one folder (the build's name); 7z where unzip is missing (Windows runners)
  if command -v unzip >/dev/null 2>&1; then unzip -q "$DIR/$TAG/$ZIP" -d "$DIR/$TAG/unpack"; else 7z x -y -o"$DIR/$TAG/unpack" "$DIR/$TAG/$ZIP" >/dev/null; fi
  root=$(find "$DIR/$TAG/unpack" -mindepth 1 -maxdepth 1 -type d | head -n 1)
  [ -d "$root/lib" ] && [ -d "$root/include" ] || { echo "webrtc.sh: unexpected layout in $ZIP" >&2; exit 1; }
  mv "$root" "$OUT"
  rm -rf "$DIR/$TAG/unpack" "$DIR/$TAG/$ZIP"
  touch "$OUT/.verified"
fi
ABS=$(cd "$OUT" && pwd)
if [ -n "${GITHUB_ENV:-}" ]; then
  case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) ABS=$(cygpath -m "$ABS") ;; esac
  echo "LK_CUSTOM_WEBRTC=$ABS" >> "$GITHUB_ENV"
fi
echo "$ABS"
