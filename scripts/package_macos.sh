#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(tr -d '[:space:]' < "$ROOT/packaging/release-version.txt")"
VERSION="${VERSION#v}"
APP_DIR="$ROOT/dist/Hutr.app"

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  cargo build --release --locked -p hutr-desktop -p hutr-mcp -p hutr-daemon
fi

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$ROOT/target/release/hutr-browser" "$APP_DIR/Contents/MacOS/hutr-browser"
cp "$ROOT/target/release/hutr-mcp" "$APP_DIR/Contents/MacOS/hutr-mcp"
cp "$ROOT/target/release/hutr-daemon" "$APP_DIR/Contents/MacOS/hutr-daemon"
chmod +x "$APP_DIR/Contents/MacOS/hutr-browser" "$APP_DIR/Contents/MacOS/hutr-mcp" "$APP_DIR/Contents/MacOS/hutr-daemon"

if command -v iconutil >/dev/null 2>&1; then
  ICONSET="$ROOT/dist/AppIcon.iconset"
  rm -rf "$ICONSET"
  mkdir -p "$ICONSET"
  python3 - "$ICONSET" <<'PY'
import struct
import sys
import zlib
from pathlib import Path

def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

def render_png(size):
    rows = bytearray()
    for y in range(size):
        rows.append(0)
        hr = 222 - (y * 92 // size)
        hg = 169 - (y * 88 // size)
        hb = 255 - (y * 10 // size)
        for x in range(size):
            sr = 0.0
            sg = 0.0
            sb = 0.0
            sa = 0
            for sy in range(4):
                py = (y * 4 + sy + 0.5) * 8.0 / size
                qy = abs(py - 16.0) - 8.5
                oy = qy if qy > 0.0 else 0.0
                for sx in range(4):
                    px = (x * 4 + sx + 0.5) * 8.0 / size
                    qx = abs(px - 16.0) - 8.5
                    ox = qx if qx > 0.0 else 0.0
                    inside_max = qx if qx > qy else qy
                    dist = (ox * ox + oy * oy) ** 0.5 + (inside_max if inside_max < 0.0 else 0.0) - 6.5
                    if dist <= 0.0:
                        v = (py - 16.0) / 0.72 + 16.0
                        u = (px - 16.0) / 0.72 + 13.5 - (16.0 - v) * 0.2
                        if 3.0 <= v < 29.0 and (
                            (1.5 <= u < 8.5)
                            or (18.5 <= u < 25.5)
                            or (8.5 <= u < 18.5 and 13.0 <= v < 19.0)
                        ):
                            sr += hr
                            sg += hg
                            sb += hb
                        elif dist > -1.0:
                            sr += 76.0
                            sg += 59.0
                            sb += 120.0
                        else:
                            t = (py - 1.0) / 30.0
                            if t < 0.0:
                                t = 0.0
                            elif t > 1.0:
                                t = 1.0
                            sr += 15.0 + 11.0 * t
                            sg += 20.0 + 14.0 * t
                            sb += 32.0 + 22.0 * t
                        sa += 1
            if sa > 0:
                r = min(255, max(0, round(sr / sa)))
                g = min(255, max(0, round(sg / sa)))
                b = min(255, max(0, round(sb / sa)))
                a = min(255, (sa * 255 + 8) // 16)
                rows.extend((r, g, b, a))
            else:
                rows.extend((0, 0, 0, 0))
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")

out = Path(sys.argv[1])
for name, size in [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]:
    (out / name).write_bytes(render_png(size))
PY
  iconutil -c icns "$ICONSET" -o "$APP_DIR/Contents/Resources/AppIcon.icns"
  rm -rf "$ICONSET"
fi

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
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
EOF

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_DIR"
  codesign --verify --deep --strict "$APP_DIR"
fi

echo "Packaged $APP_DIR"
