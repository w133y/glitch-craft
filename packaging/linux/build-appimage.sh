#!/bin/sh
# Builds Glitch Craft-<version>-<arch>.AppImage from a release build:
#   cargo build --release --locked -p gc-app -p gc-mcp
#   APPIMAGETOOL=/path/to/appimagetool packaging/linux/build-appimage.sh
# The AppImage carries only the two programs: glibc, the GPU driver and the display
# libraries come from the system (they are loaded at run time), so build it on the oldest
# distribution you want to support (CI uses Ubuntu 22.04).
set -eu
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)
ARCH=${ARCH:-$(uname -m)}
APPDIR=$ROOT/target/appimage/GlitchCraft.AppDir
TOOL=${APPIMAGETOOL:-appimagetool}
ID=io.github.w133y.GlitchCraft

rm -rf "$APPDIR"
DESTDIR=$APPDIR PREFIX=/usr "$ROOT/packaging/linux/install.sh" >/dev/null
cp "$ROOT/packaging/linux/$ID.desktop" "$APPDIR/$ID.desktop"
cp "$ROOT/packaging/icon/glitch-craft-256.png" "$APPDIR/$ID.png"
ln -sf "$ID.png" "$APPDIR/.DirIcon"
cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
exec "$HERE/usr/bin/glitch-craft" "$@"
RUN
chmod +x "$APPDIR/AppRun"
OUT=$ROOT/target/appimage/glitch-craft-$VERSION-linux-$ARCH.AppImage
ARCH=$ARCH "$TOOL" --no-appstream "$APPDIR" "$OUT"
echo "$OUT"
