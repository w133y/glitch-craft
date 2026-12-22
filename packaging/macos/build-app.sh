#!/bin/bash
# Builds "Glitch Craft.app" (Apple Silicon + Intel in one) and a .dmg. Run on a Mac:
#   packaging/macos/build-app.sh
# Signing: ad hoc by default (the app runs, but the first launch needs right-click → Open).
# With a Developer ID certificate set MACOS_SIGN_ID="Developer ID Application: …"; to also
# notarize set MACOS_NOTARY_PROFILE to a profile saved with `xcrun notarytool store-credentials`.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
cd "$ROOT"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
OUT=target/macos
APP="$OUT/Glitch Craft.app"
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)

for t in "${TARGETS[@]}"; do
  rustup target add "$t" >/dev/null
  cargo build --release --locked -p gc-app -p gc-mcp --target "$t"
done

rm -rf "$OUT" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
for bin in glitch-craft glitch-craft-mcp; do
  lipo -create -output "$APP/Contents/MacOS/$bin" \
    "target/aarch64-apple-darwin/release/$bin" "target/x86_64-apple-darwin/release/$bin"
done
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
cp LICENSE THIRD-PARTY-LICENSES.txt "$APP/Contents/Resources/"

# The icon: every size macOS asks for, from the 1024 px picture.
ICONSET="$OUT/GlitchCraft.iconset"
mkdir -p "$ICONSET"
for n in 16 32 128 256 512; do
  sips -z $n $n packaging/icon/glitch-craft-1024.png --out "$ICONSET/icon_${n}x${n}.png" >/dev/null
  sips -z $((n * 2)) $((n * 2)) packaging/icon/glitch-craft-1024.png \
    --out "$ICONSET/icon_${n}x${n}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/GlitchCraft.icns"
rm -rf "$ICONSET"

SIGN_ID=${MACOS_SIGN_ID:--}
OPTS=(--force --timestamp --options runtime)
[ "$SIGN_ID" = "-" ] && OPTS=(--force)
codesign "${OPTS[@]}" --sign "$SIGN_ID" "$APP/Contents/MacOS/glitch-craft-mcp"
codesign "${OPTS[@]}" --sign "$SIGN_ID" "$APP"

DMG="$OUT/glitch-craft-$VERSION-macos-universal.dmg"
STAGE="$OUT/dmg"
mkdir -p "$STAGE" && cp -R "$APP" "$STAGE/" && ln -s /Applications "$STAGE/Applications"
# The image size is given, with room to spare: left to itself hdiutil sometimes sizes the image
# too small for the app ("create failed - No space left on device" with the disk half empty).
SIZE_MB=$(( $(du -sm "$STAGE" | cut -f1) * 5 / 4 + 20 ))
hdiutil create -volname "Glitch Craft" -srcfolder "$STAGE" -fs HFS+ -size "${SIZE_MB}m" \
  -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"

if [ -n "${MACOS_NOTARY_PROFILE:-}" ] && [ "$SIGN_ID" != "-" ]; then
  xcrun notarytool submit "$DMG" --keychain-profile "$MACOS_NOTARY_PROFILE" --wait
  xcrun stapler staple "$DMG"
fi
echo "$DMG"
