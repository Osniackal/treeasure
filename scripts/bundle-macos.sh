#!/bin/sh
# Builds target/Treeasure.app, signed for this machine only.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
app=target/Treeasure.app

cargo build --release --locked
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
iconset=target/Treeasure.iconset
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=""
        if [ "$scale" = 2 ]; then suffix="@2x"; fi
        pixels=$((size * scale))
        sips -z "$pixels" "$pixels" assets/Treeasure.png \
            --out "$iconset/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Treeasure.icns"
cp target/release/treeasure "$app/Contents/MacOS/treeasure"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Treeasure</string>
    <key>CFBundleIconFile</key><string>Treeasure.icns</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleIdentifier</key><string>dev.treeasure.app</string>
    <key>CFBundleExecutable</key><string>treeasure</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Built $app"

if [ -t 0 ]; then
    sh scripts/offer-install.sh "$app" /Applications
fi
