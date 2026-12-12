#!/bin/sh
# Installs Glitch Craft built from source into a prefix (default /usr/local):
#   cargo build --release --locked -p gc-app -p gc-mcp
#   sudo packaging/linux/install.sh            # or: PREFIX=~/.local packaging/linux/install.sh
# Used by the Arch package and the Flatpak build too (with DESTDIR / PREFIX).
set -eu
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
PREFIX=${PREFIX:-/usr/local}
DEST=${DESTDIR:-}$PREFIX
BIN=${BIN:-$ROOT/target/release}
ID=io.github.w133y.GlitchCraft

install -Dm755 "$BIN/glitch-craft" "$DEST/bin/glitch-craft"
install -Dm755 "$BIN/glitch-craft-mcp" "$DEST/bin/glitch-craft-mcp"
install -Dm644 "$ROOT/packaging/linux/$ID.desktop" "$DEST/share/applications/$ID.desktop"
install -Dm644 "$ROOT/packaging/linux/$ID.metainfo.xml" "$DEST/share/metainfo/$ID.metainfo.xml"
for n in 16 32 48 64 128 256 512; do
  install -Dm644 "$ROOT/packaging/icon/glitch-craft-$n.png" \
    "$DEST/share/icons/hicolor/${n}x${n}/apps/$ID.png"
done
install -Dm644 "$ROOT/packaging/icon/glitch-craft.svg" "$DEST/share/icons/hicolor/scalable/apps/$ID.svg"
install -Dm644 "$ROOT/LICENSE" "$DEST/share/licenses/glitch-craft/LICENSE"
install -Dm644 "$ROOT/THIRD-PARTY-LICENSES.txt" "$DEST/share/licenses/glitch-craft/THIRD-PARTY-LICENSES.txt"
echo "Installed to $DEST"
