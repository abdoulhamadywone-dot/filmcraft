#!/usr/bin/env bash
# Package a built Diagnostic Studio for Linux: a .deb and a portable .tar.gz in $DIST.
# Usage: packaging/diagnostic/linux.sh <version>   (after `cargo build --release -p filmcraft -p filmcraft-cli`)
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VERSION="$1"
DIST="${DIST:-$ROOT/dist}"
BIN="${CARGO_TARGET_DIR:-$ROOT/target}/release/filmcraft"
# the command line and MCP server for AI assistants (`diagnostic-studio-cli mcp`)
CLI="${CARGO_TARGET_DIR:-$ROOT/target}/release/filmcraft-cli"
APP_ID="com.diagnosticproduction.studio"
NAME="diagnostic-studio"
mkdir -p "$DIST"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

# --- files, in the layout the .deb installs ---
install -Dm755 "$BIN" "$STAGE/opt/$NAME/$NAME"
install -Dm755 "$CLI" "$STAGE/opt/$NAME/$NAME-cli"
install -Dm644 "$ROOT/NOTICE" "$STAGE/opt/$NAME/NOTICE"
install -Dm644 "$ROOT/LICENSE-MIT" "$STAGE/opt/$NAME/LICENSE-MIT"
install -Dm644 "$ROOT/LICENSE-APACHE" "$STAGE/opt/$NAME/LICENSE-APACHE"
mkdir -p "$STAGE/usr/bin"
ln -s "/opt/$NAME/$NAME" "$STAGE/usr/bin/$NAME"
ln -s "/opt/$NAME/$NAME-cli" "$STAGE/usr/bin/$NAME-cli"
for dir in "$ROOT"/assets/app-icon/hicolor/*/apps; do
  size="$(basename "$(dirname "$dir")")"
  src="$(ls "$dir"/ai.storyteller.filmcraft.* | head -1)"
  install -Dm644 "$src" "$STAGE/usr/share/icons/hicolor/$size/apps/$APP_ID.${src##*.}"
done
install -d "$STAGE/usr/share/applications"
cat >"$STAGE/usr/share/applications/$APP_ID.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Diagnostic Studio
GenericName=Video Editor
Comment=Video editor by Diagnostic Production
Exec=$NAME %F
TryExec=$NAME
Icon=$APP_ID
Terminal=false
StartupNotify=true
StartupWMClass=$APP_ID
Categories=AudioVideo;Video;AudioVideoEditing;
MimeType=video/mp4;video/quicktime;video/x-matroska;video/webm;
Keywords=video;editor;reels;montage;
DESKTOP

# --- portable archive ---
TAR_DIR="$(mktemp -d)/DiagnosticStudio-$VERSION-linux-x64"
mkdir -p "$TAR_DIR"
cp -r "$STAGE/opt/$NAME/." "$TAR_DIR/"
cp "$STAGE/usr/share/applications/$APP_ID.desktop" "$TAR_DIR/"
cp "$ROOT/packaging/diagnostic/MCP.md" "$TAR_DIR/CONNECTER-UNE-IA-MCP.txt"
cp "$STAGE/usr/share/icons/hicolor/256x256/apps/$APP_ID.png" "$TAR_DIR/"
tar -C "$(dirname "$TAR_DIR")" -czf "$DIST/DiagnosticStudio-$VERSION-linux-x64.tar.gz" "$(basename "$TAR_DIR")"

# --- .deb ---
mkdir -p "$STAGE/DEBIAN"
cat >"$STAGE/DEBIAN/control" <<CONTROL
Package: $NAME
Version: $VERSION
Section: video
Priority: optional
Architecture: amd64
Maintainer: Diagnostic Production
Depends: libc6 (>= 2.35), libgcc-s1, libxkbcommon0, libvulkan1 | libegl1, libasound2 | libasound2t64
Recommends: libwayland-client0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, mesa-vulkan-drivers, xdg-desktop-portal
Homepage: https://github.com/abdoulhamadywone-dot/filmcraft
Description: Diagnostic Studio, video editor by Diagnostic Production
 Video editing, color and sound, with one-click Reels formats.
 Conception: Abdoulhamady Wone. Based on FilmCraft (MIT OR Apache-2.0).
CONTROL
dpkg-deb --root-owner-group --build "$STAGE" "$DIST/${NAME}_${VERSION}_amd64.deb"
ls -la "$DIST"
