#!/bin/sh
# Builds ecoba.app next to this script.
set -eu
cd "$(dirname "$0")"
# One app for both Apple silicon and Intel Macs, macOS 11 or later.
export MACOSX_DEPLOYMENT_TARGET=11.0
# Keeps the builder's home folder out of the finished app.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build"
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin --target x86_64-apple-darwin
mkdir -p ecoba.app/Contents/MacOS ecoba.app/Contents/Resources
# Removed first: overwriting the file in place would crash a running copy.
rm -f ecoba.app/Contents/MacOS/ecoba
lipo -create -output ecoba.app/Contents/MacOS/ecoba \
    target/aarch64-apple-darwin/release/ecoba target/x86_64-apple-darwin/release/ecoba
cp assets/ecoba.icns ecoba.app/Contents/Resources/ecoba.icns
cat > ecoba.app/Contents/Info.plist <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>ecoba</string>
<key>CFBundleIdentifier</key><string>local.ecoba</string>
<key>CFBundleExecutable</key><string>ecoba</string>
<key>CFBundleIconFile</key><string>ecoba</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.4.0</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
codesign --force --sign - ecoba.app
echo "Built $PWD/ecoba.app"
