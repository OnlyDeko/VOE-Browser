#!/bin/sh
# Baut "VOE Browser.app" und die DMG nach dist-mac/.
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="$PWD/target/mac"   # Windows-Build in target/release bleibt unberuehrt
# Lokale Pfade (Benutzername!) nicht in die Binary schreiben.
SEP=$(printf '\037')
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home${SEP}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo${SEP}--remap-path-prefix=$PWD=/src"
cargo build --release

OUT=dist-mac
STAGE="$OUT/dmg"
APP="$STAGE/VOE Browser.app"
rm -rf "$OUT"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT/icon.iconset"
cp "$CARGO_TARGET_DIR/release/voe-browser" "$APP/Contents/MacOS/"

sips -s format png icon.ico --out "$OUT/icon.png" >/dev/null
for s in 16 32 128 256 512; do
  sips -z $s $s "$OUT/icon.png" --out "$OUT/icon.iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) "$OUT/icon.png" --out "$OUT/icon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$OUT/icon.iconset" -o "$APP/Contents/Resources/icon.icns"

cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>VOE Browser</string>
  <key>CFBundleIdentifier</key><string>de.voe.browser</string>
  <key>CFBundleExecutable</key><string>voe-browser</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.2</string>
  <key>CFBundleVersion</key><string>0.1.2</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>© 2027 OnlyDeko · GPL-3.0</string>
  <key>NSAppleEventsUsageDescription</key><string>Liest beim Tastenkürzel die Adresse des aktiven Browser-Tabs.</string>
  <key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoadsInWebContent</key><true/></dict>
</dict></plist>
PLIST

# yt-dlp (offizielle Datei von https://github.com/yt-dlp/yt-dlp/releases) nach vendor/ legen.
[ -f vendor/yt-dlp_macos ] || { echo "vendor/yt-dlp_macos fehlt (von den yt-dlp-Releases laden)"; exit 1; }
cp vendor/yt-dlp_macos "$APP/Contents/Resources/yt-dlp"
chmod 755 "$APP/Contents/Resources/yt-dlp"

# ffmpeg samt Bibliotheken mit in die App (aus Homebrew).
python3 -I bundle-ffmpeg.py "$APP"

codesign --force --sign - "$APP"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "VOE Browser" -srcfolder "$STAGE" -ov -format UDZO "$OUT/VOE-Browser.dmg"
