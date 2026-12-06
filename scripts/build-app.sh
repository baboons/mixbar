#!/usr/bin/env bash
# Builds build/Mixbar.app: the Rust engine (static lib) linked into the Swift menu bar app, with
# the `mixbar` CLI bundled in Contents/Helpers.
#
#   SIGN_IDENTITY  codesigning identity (default "-": ad-hoc). With ad-hoc signing macOS asks for
#                  audio-capture permission again after every rebuild; a stable identity
#                  (e.g. "Apple Development: …") avoids that.
#   BUNDLE_ID      bundle identifier (default com.baboons.mixbar; the CLI's launcher expects it).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

SIGN_IDENTITY="${SIGN_IDENTITY:--}"
BUNDLE_ID="${BUNDLE_ID:-com.baboons.mixbar}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
BUILD="$(git rev-list --count HEAD 2>/dev/null || echo 1)"
export MACOSX_DEPLOYMENT_TARGET=14.2

echo "==> Building Rust engine and CLI ($VERSION)"
cargo build --release -p mixbar-ffi -p mixbar-cli

echo "==> Building Swift app"
(cd apps/macos && MIXBAR_RUST_LIB_DIR="$ROOT/target/release" swift build -c release 2>&1 | grep -v "ld: warning: search path" || true)
SWIFT_BIN="$(cd apps/macos && swift build -c release --show-bin-path)/Mixbar"
[[ -x "$SWIFT_BIN" ]] || { echo "Swift build failed" >&2; exit 1; }

APP="$ROOT/build/Mixbar.app"
echo "==> Assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Helpers" "$APP/Contents/Resources"
cp "$SWIFT_BIN" "$APP/Contents/MacOS/Mixbar"
cp "target/release/mixbar" "$APP/Contents/Helpers/mixbar"
cp "apps/macos/Resources/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
sed -e "s/__BUNDLE_ID__/$BUNDLE_ID/" -e "s/__VERSION__/$VERSION/" -e "s/__BUILD__/$BUILD/" \
    apps/macos/Resources/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist" >/dev/null

echo "==> Signing ($SIGN_IDENTITY)"
codesign --force --sign "$SIGN_IDENTITY" --timestamp=none "$APP/Contents/Helpers/mixbar"
codesign --force --sign "$SIGN_IDENTITY" --timestamp=none "$APP"
codesign --verify --strict "$APP"

echo "==> Done: $APP"
