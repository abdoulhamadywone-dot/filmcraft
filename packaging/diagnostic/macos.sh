#!/usr/bin/env bash
# Package Diagnostic Studio.app (universal: Apple silicon and Intel) on a .dmg in $DIST.
# Usage: packaging/diagnostic/macos.sh <version>
#   after `cargo build --release -p filmcraft -p filmcraft-cli --target aarch64-apple-darwin` and `--target x86_64-apple-darwin`.
# Signed ad hoc (no paid Apple certificate): the first launch asks to confirm (right-click ▸ Open).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$ROOT/packaging/diagnostic"
VERSION="$1"
SHORT_VERSION="${VERSION%%-*}"
DIST="${DIST:-$ROOT/dist}"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
mkdir -p "$DIST"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
APP="$WORK/stage/Diagnostic Studio.app"

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/Diagnostic Studio" \
  "$TARGET/aarch64-apple-darwin/release/filmcraft" "$TARGET/x86_64-apple-darwin/release/filmcraft"
# the command line and MCP server for AI assistants, inside the bundle so it can start the app
lipo -create -output "$APP/Contents/MacOS/diagnostic-studio-cli" \
  "$TARGET/aarch64-apple-darwin/release/filmcraft-cli" "$TARGET/x86_64-apple-darwin/release/filmcraft-cli"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHORT_VERSION@/$SHORT_VERSION/g" "$HERE/Info.plist" >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
cp "$ROOT/assets/app-icon/filmcraft.icns" "$APP/Contents/Resources/DiagnosticStudio.icns"
cp "$ROOT/NOTICE" "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$APP/Contents/Resources/"
cp "$HERE/MCP.md" "$WORK/stage/Connecter une IA (MCP).txt"
codesign --force --deep --sign - "$APP"
codesign --verify --verbose "$APP"

ln -s /Applications "$WORK/stage/Applications"
DMG="$DIST/DiagnosticStudio-$VERSION-macos-universal.dmg"
hdiutil create -volname "Diagnostic Studio" -srcfolder "$WORK/stage" -ov -format UDZO "$DMG"
ls -la "$DIST"
