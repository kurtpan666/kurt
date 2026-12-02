#!/bin/bash
# Builds Kurt.app and Kurt.dmg for Apple silicon, from the repository root
# or from macos/:
#
#   macos/scripts/build-app.sh            # build/Kurt.app and build/Kurt-<version>.dmg
#   macos/scripts/build-app.sh --no-dmg   # only the application
#
# Needs Xcode (or its command line tools), Rust with the
# aarch64-apple-darwin target, and Node for the typeset preview.
#
# Signing: with KURT_SIGN_IDENTITY set (a "Developer ID Application"
# identity in the keychain) the app is signed with the hardened runtime;
# with KURT_NOTARY_PROFILE also set (a profile saved by
# `xcrun notarytool store-credentials`) the disk image is notarized and
# stapled. Without them the app is signed ad hoc, which runs on the
# machine that built it and, after the usual confirmation, elsewhere.

set -euo pipefail

cd "$(dirname "$0")/.."
MACOS="$(pwd)"
ROOT="$(cd .. && pwd)"
BUILD="$MACOS/build"
TARGET=aarch64-apple-darwin
MAKE_DMG=1
[[ "${1:-}" == "--no-dmg" ]] && MAKE_DMG=0

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
BUILD_NUMBER="${KURT_BUILD_NUMBER:-$(git -C "$ROOT" rev-list --count HEAD 2>/dev/null || echo 1)}"
export MACOSX_DEPLOYMENT_TARGET=14.0

echo "==> Kurt $VERSION ($BUILD_NUMBER)"
rm -rf "$BUILD"
mkdir -p "$BUILD"

echo "==> The engine (Rust, $TARGET)"
(cd "$ROOT" && cargo build --release --locked -p kurt-ffi --target "$TARGET")
LIB_DIR="$ROOT/target/$TARGET/release"
test -f "$LIB_DIR/libkurt_ffi.a"

echo "==> The typeset preview"
(cd "$ROOT/preview" && npm ci --no-audit --no-fund && npm run build)

echo "==> The application (Swift)"
export KURT_LIB_DIR="$LIB_DIR"
swift build -c release --arch arm64 --product Kurt
BIN="$(swift build -c release --arch arm64 --show-bin-path)/Kurt"

echo "==> The bundle"
APP="$BUILD/Kurt.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/Kurt"
sed -e "s/__VERSION__/$VERSION/" -e "s/__BUILD__/$BUILD_NUMBER/" Info.plist > "$APP/Contents/Info.plist"
cp -R "$ROOT/preview/dist" "$APP/Contents/Resources/Preview"
swift scripts/make-icon.swift "$BUILD/AppIcon.iconset"
iconutil -c icns "$BUILD/AppIcon.iconset" -o "$APP/Contents/Resources/AppIcon.icns"
printf 'APPL????' > "$APP/Contents/PkgInfo"

echo "==> Signing"
if [[ -n "${KURT_SIGN_IDENTITY:-}" ]]; then
  codesign --force --options runtime --timestamp --entitlements scripts/Kurt.entitlements --sign "$KURT_SIGN_IDENTITY" "$APP"
else
  codesign --force --sign - "$APP"
fi
codesign --verify --strict --verbose=2 "$APP"

if [[ "$MAKE_DMG" == 1 ]]; then
  echo "==> The disk image"
  DMG="$BUILD/Kurt-$VERSION.dmg"
  STAGE="$BUILD/dmg"
  mkdir -p "$STAGE"
  cp -R "$APP" "$STAGE/"
  ln -s /Applications "$STAGE/Applications"
  hdiutil create -volname "Kurt" -srcfolder "$STAGE" -fs HFS+ -format ULFO -ov "$DMG" >/dev/null
  rm -rf "$STAGE"
  if [[ -n "${KURT_SIGN_IDENTITY:-}" ]]; then
    codesign --force --timestamp --sign "$KURT_SIGN_IDENTITY" "$DMG"
    if [[ -n "${KURT_NOTARY_PROFILE:-}" ]]; then
      xcrun notarytool submit "$DMG" --keychain-profile "$KURT_NOTARY_PROFILE" ${KURT_NOTARY_KEYCHAIN:+--keychain "$KURT_NOTARY_KEYCHAIN"} --wait
      xcrun stapler staple "$DMG"
    fi
  fi
  ls -l "$DMG"
fi
echo "==> Done: $APP"
