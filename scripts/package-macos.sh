#!/bin/bash
# Makes Mystify.app out of one or more builds of the binary, and the zip the updater looks for.
#
#   scripts/package-macos.sh target/release/Mystify
#   scripts/package-macos.sh target/{aarch64,x86_64}-apple-darwin/release/Mystify
#
# The signature is ad hoc: on another Mac, macOS asks before it opens the app for the first time.
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: $0 <Mystify binary>..." >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)
out="$root/dist/macos"
app="$out/Mystify.app"
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

if [ "$#" -eq 1 ]; then
    cp "$1" "$app/Contents/MacOS/Mystify"
else
    lipo -create "$@" -output "$app/Contents/MacOS/Mystify"
fi
chmod 755 "$app/Contents/MacOS/Mystify"
archs=$(lipo -archs "$app/Contents/MacOS/Mystify")
case "$archs" in *" "*) archs=universal ;; esac

temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
icons="$temp/Mystify.iconset"
mkdir "$icons"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$root/assets/logo-256.png" --out "$icons/icon_${size}x$size.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$root/assets/logo-256.png" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Mystify.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Mystify</string>
<key>CFBundleIdentifier</key><string>io.github.angelydapeely56.mystify</string>
<key>CFBundleExecutable</key><string>Mystify</string>
<key>CFBundleIconFile</key><string>Mystify</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.music</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>Mystify looks for Cast, Sonos and DLNA speakers on your network.</string>
<key>NSBonjourServices</key><array><string>_googlecast._tcp</string></array>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"

codesign --force --sign - "$app"
codesign --verify --strict "$app"

zip="$out/Mystify-$version-macos-$archs.zip"
ditto -c -k --keepParent "$app" "$zip"
(cd "$out" && shasum -a 256 "$(basename "$zip")" | tee SHA256SUMS.txt)
