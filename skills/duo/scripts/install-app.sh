#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_NAME="Duo.app"
DEST_DIR="${DUO_APP_DIR:-$HOME/Applications}"
DEST_APP="${DEST_DIR}/${APP_NAME}"
BOARD_SCRIPT="${DUO_BOARD_SCRIPT:-$SCRIPT_DIR/board.sh}"
USAGE_SCRIPT="${DUO_USAGE_SCRIPT:-$SCRIPT_DIR/duo-usage.py}"

command -v swiftc >/dev/null 2>&1 || { echo "error: swiftc not found" >&2; exit 1; }
command -v iconutil >/dev/null 2>&1 || { echo "error: iconutil not found" >&2; exit 1; }

BUILD_DIR="$(mktemp -d)"
trap 'rm -rf "$BUILD_DIR"' EXIT

STAGE_APP="${BUILD_DIR}/${APP_NAME}"
mkdir -p "${STAGE_APP}/Contents/MacOS" "${STAGE_APP}/Contents/Resources"

swiftc -O "${SCRIPT_DIR}/duo-app.swift" \
  -framework AppKit \
  -framework WebKit \
  -o "${STAGE_APP}/Contents/MacOS/Duo"

ICONSET="${BUILD_DIR}/AppIcon.iconset"
mkdir -p "$ICONSET"
swift - "$ICONSET" <<'SWIFT'
import AppKit
import CoreGraphics

let outDir = CommandLine.arguments[1]
let sizes = [16, 32, 64, 128, 256, 512, 1024]

func renderIcon(px: Int) -> Data {
  let s = CGFloat(px)
  let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
  )!
  NSGraphicsContext.saveGraphicsState()
  let ctx = NSGraphicsContext(bitmapImageRep: rep)!.cgContext
  NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)

  let pad = s * 0.08
  let rect = CGRect(x: pad, y: pad, width: s - pad * 2, height: s - pad * 2)
  let bg = CGPath(roundedRect: rect, cornerWidth: s * 0.21, cornerHeight: s * 0.21, transform: nil)
  ctx.addPath(bg)
  ctx.setFillColor(CGColor(red: 0, green: 0.2, blue: 1, alpha: 1))
  ctx.fillPath()

  let left = CGPoint(x: s * 0.28, y: s * 0.50)
  let topR = CGPoint(x: s * 0.69, y: s * 0.68)
  let botR = CGPoint(x: s * 0.69, y: s * 0.32)

  ctx.setStrokeColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.72))
  ctx.setLineWidth(max(1.2, s * 0.055))
  ctx.setLineCap(.round)
  for end in [topR, botR] {
    let midX = (left.x + end.x) / 2
    ctx.move(to: left)
    ctx.addCurve(to: end, control1: CGPoint(x: midX, y: left.y), control2: CGPoint(x: midX, y: end.y))
    ctx.strokePath()
  }

  let r = s * 0.095
  ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
  for p in [left, topR, botR] {
    ctx.fillEllipse(in: CGRect(x: p.x - r, y: p.y - r, width: r * 2, height: r * 2))
  }

  NSGraphicsContext.restoreGraphicsState()
  return rep.representation(using: .png, properties: [:])!
}

for px in sizes {
  let data = renderIcon(px: px)
  if px <= 512 {
    try! data.write(to: URL(fileURLWithPath: "\(outDir)/icon_\(px)x\(px).png"))
  }
  if px >= 32 {
    let half = px / 2
    try! data.write(to: URL(fileURLWithPath: "\(outDir)/icon_\(half)x\(half)@2x.png"))
  }
}
SWIFT

iconutil -c icns "$ICONSET" -o "${STAGE_APP}/Contents/Resources/AppIcon.icns"

cat > "${STAGE_APP}/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>Duo</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>io.samzong.duo.board</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Duo</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>DuoBoardScript</key>
  <string>${BOARD_SCRIPT}</string>
  <key>DuoUsageScript</key>
  <string>${USAGE_SCRIPT}</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsLocalNetworking</key>
    <true/>
  </dict>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$STAGE_APP" >/dev/null 2>&1

mkdir -p "$DEST_DIR"
rm -rf "$DEST_APP"
mv "$STAGE_APP" "$DEST_APP"
touch "$DEST_APP"

echo "$DEST_APP"
