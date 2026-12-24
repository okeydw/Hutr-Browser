#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(tr -d '[:space:]' < "$ROOT/packaging/release-version.txt")"
VERSION="${VERSION#v}"
APP_DIR="$ROOT/dist/Hutr.app"

cargo build --release --locked -p hutr-desktop -p hutr-mcp

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$ROOT/target/release/hutr-browser" "$APP_DIR/Contents/MacOS/hutr-browser"
cp "$ROOT/target/release/hutr-mcp" "$APP_DIR/Contents/MacOS/hutr-mcp"
chmod +x "$APP_DIR/Contents/MacOS/hutr-browser" "$APP_DIR/Contents/MacOS/hutr-mcp"

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>Hutr</string>
  <key>CFBundleDisplayName</key>
  <string>Hutr Browser</string>
  <key>CFBundleIdentifier</key>
  <string>org.hutr.browser</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleExecutable</key>
  <string>hutr-browser</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
EOF

echo "Packaged $APP_DIR"
