#!/usr/bin/env bash
# Native NSH / GPUI Fast, for the Mac running the build.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "$ROOT"
export CARGO_TARGET_DIR="$ROOT/target"
if [ "${SKIP_BUILD:-0}" != 1 ]; then
  cargo build --locked --release -p conch-desktop
fi
BIN="$ROOT/target/release/conch-desktop"
test -x "$BIN"
DIST="$ROOT/dist/native"
mkdir -p "$DIST"
stage="$(mktemp -d "$DIST/package.XXXXXXXX")"
trap 'rm -rf "$stage"' EXIT
APP="$stage/Conch.app"
RES="$APP/Contents/Resources"
mkdir -p "$APP/Contents/MacOS" "$RES/adb"
cp "$BIN" "$APP/Contents/MacOS/Conch"
adb_dir="$(bash scripts/fetch_adb.sh darwin | tail -1)"
# The app and the embedded helper must cover the same CPU architectures.
# Only thin a universal cached helper on the staging copy, never the source.
archs="$(lipo -archs "$BIN")"
helper="$adb_dir/adb"
case "$archs" in
  arm64|x86_64)
    lipo "$helper" -verify_arch "$archs"
    if [ "$(lipo -archs "$helper")" = "$archs" ]; then
      cp "$helper" "$RES/adb/adb"
    else
      lipo "$helper" -thin "$archs" -output "$RES/adb/adb"
    fi ;;
  *)
    for arch in $archs; do lipo "$helper" -verify_arch "$arch"; done
    cp "$helper" "$RES/adb/adb" ;;
esac
chmod +x "$RES/adb/adb"
version="$(awk -F'"' '/^version = / {print $2; exit}' desktop/Cargo.toml)"
cat >"$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Conch</string>
<key>CFBundleName</key><string>Conch</string>
<key>CFBundleIdentifier</key><string>cn.apizero.rShellDesktop</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleIconFile</key><string>Conch.icns</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$APP/Contents/Info.plist"
icons="$stage/Conch.iconset"
mkdir "$icons"
src=desktop/macos/Runner/Assets.xcassets/AppIcon.appiconset
for n in 16 32 128 256 512; do
  cp "$src/app_icon_$n.png" "$icons/icon_${n}x${n}.png"
  cp "$src/app_icon_$((n*2)).png" "$icons/icon_${n}x${n}@2x.png"
done
iconutil -c icns "$icons" -o "$RES/Conch.icns"
codesign --force --sign - "$RES/adb/adb"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"
ditto -c -k --norsrc --zlibCompressionLevel 9 --keepParent "$APP" "$stage/Conch-macos.zip"
mv -f "$stage/Conch-macos.zip" "$DIST/Conch-macos.zip"
echo "ZIP_READY $DIST/Conch-macos.zip"
