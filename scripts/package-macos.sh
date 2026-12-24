#!/bin/bash
# Build a locally signed macOS app with all standard and Retina icon sizes.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --release
out="${CARGO_TARGET_DIR:-target}/release"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
icons="$work/Pentine.iconset"
bundle="$work/Pentine.app/Contents"
mkdir -p "$icons" "$bundle/MacOS" "$bundle/Resources"
for size in 16 32 128 256 512; do
    rsvg-convert -w "$size" assets/icon.svg -o "$icons/icon_${size}x${size}.png"
    rsvg-convert -w "$((size*2))" assets/icon.svg -o "$icons/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$icons" -o "$bundle/Resources/AppIcon.icns"
cp "$out/pentine" "$bundle/MacOS/Pentine"
version=$("$out/pentine" --version | cut -d ' ' -f 2)
cat > "$bundle/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Pentine</string>
  <key>CFBundleDisplayName</key><string>Pentine</string>
  <key>CFBundleIdentifier</key><string>app.pentine.desktop</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleExecutable</key><string>Pentine</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Pentine records lectures and notes from the microphone.</string>
</dict>
</plist>
PLIST
codesign --force --sign - "$work/Pentine.app"
ditto "$work/Pentine.app" "$out/Pentine.app"
codesign --verify --strict "$out/Pentine.app"
