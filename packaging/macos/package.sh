#!/usr/bin/env bash
# Makes the universal app and .dmg in ./dist. Usage: package.sh <version>
set -euo pipefail
cd "$(dirname "$0")/../.."
version="$1" app=dist/dmg/Shutproof.app
rm -rf dist/dmg && mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/Shutproof" \
  target/aarch64-apple-darwin/release/shutproof-desktop \
  target/x86_64-apple-darwin/release/shutproof-desktop
cp assets/icon.icns "$app/Contents/Resources/icon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Shutproof</string>
  <key>CFBundleDisplayName</key><string>Shutproof</string>
  <key>CFBundleIdentifier</key><string>io.github.shohagranasuvo.shutproof</string>
  <key>CFBundleExecutable</key><string>Shutproof</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
# Not a paid Apple signature, but Apple silicon refuses to run apps without any.
codesign --force --deep --sign - "$app"
codesign --verify --strict "$app"
ln -s /Applications dist/dmg/Applications
cp LICENSE dist/dmg/
hdiutil create -volname Shutproof -srcfolder dist/dmg -ov -format UDZO "dist/Shutproof-$version-macos-universal.dmg"
