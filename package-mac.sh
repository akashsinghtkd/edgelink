#!/bin/zsh
# Build EdgeLink.app, sign it with the local "EdgeLink Local Signing" certificate
# (so macOS keeps the Accessibility permission across updates), and install it.
# Usage: ./package-mac.sh [--no-install]
set -e
cd "$(dirname "$0")"
export PATH=/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BUILD=$(date +%Y%m%d%H%M)
cargo build --release
cargo build --release --target x86_64-apple-darwin   # Intel Macs
cargo build --release --target x86_64-pc-windows-gnu

A=dist/EdgeLink.app
rm -rf "$A"; mkdir -p "$A/Contents/MacOS"
# One app for Apple silicon and Intel Macs.
lipo -create target/release/edgelink target/x86_64-apple-darwin/release/edgelink -output "$A/Contents/MacOS/edgelink"
cp target/x86_64-pc-windows-gnu/release/edgelink.exe dist/
cat > "$A/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>EdgeLink</string>
  <key>CFBundleDisplayName</key><string>EdgeLink</string>
  <key>CFBundleIdentifier</key><string>com.edgelink.app</string>
  <key>CFBundleExecutable</key><string>edgelink</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$BUILD</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF

IDENTITY=$(security find-identity -p codesigning | awk '/"EdgeLink Local Signing"/ {print $2; exit}')
if [[ -z "$IDENTITY" ]]; then
  echo "No 'EdgeLink Local Signing' certificate found; signing ad-hoc (Accessibility must be re-granted)." >&2
  IDENTITY=-
fi
codesign --force --deep -s "$IDENTITY" "$A"
codesign -v "$A"
echo "Built EdgeLink $VERSION ($BUILD), signed with $IDENTITY"
shasum -a 256 dist/edgelink.exe | awk '{print "Windows exe SHA256: " toupper($1)}'

if [[ "$1" != "--no-install" ]]; then
  rm -rf /Applications/EdgeLink.app
  cp -R "$A" /Applications/
  echo "Installed to /Applications/EdgeLink.app (quit and reopen EdgeLink to use it)"
fi
