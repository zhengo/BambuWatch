#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin ]] || { echo "macOS and Xcode required" >&2; exit 2; }
arch=$(uname -m)
[[ "$arch" == arm64 || "$arch" == x86_64 ]] || exit 2
mkdir -p macOS/.build
work=$(mktemp -d "$PWD/macOS/.build/build.XXXXXXXX")
app="$work/BambuWatch.app"
resources="$app/Contents/Resources"
mkdir -p "$resources" "$app/Contents/MacOS" "$work/BambuWatch.iconset"
cp macOS/Info.plist "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp iOS/Reference/printer.pem LICENSE "$resources/"
git rev-parse HEAD > "$resources/SourceRevision.txt"
if [[ -n "$(git status --porcelain -- macOS iOS/PrintDeck iOS/Reference)" ]]; then
    echo 'modified sources' >> "$resources/SourceRevision.txt"
fi
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        pixels=$((size * scale))
        suffix=''
        if [[ $scale == 2 ]]; then suffix='@2x'; fi
        sips -z "$pixels" "$pixels" iOS/PrintDeck/Assets.xcassets/BrandMark.imageset/BrandMark.png \
            --out "$work/BambuWatch.iconset/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil -c icns "$work/BambuWatch.iconset" -o "$resources/BambuWatch.icns"
xcrun --sdk macosx swiftc -swift-version 5 -parse-as-library -D BAMBUWATCH_MAC \
    -target "$arch-apple-macosx14.0" -module-name BambuWatch -O -whole-module-optimization \
    -file-prefix-map "$PWD=." -module-cache-path "$PWD/macOS/.build/cache" \
    iOS/PrintDeck/{SampleData,Transport,MQTT}.swift macOS/Sources/*.swift \
    -o "$app/Contents/MacOS/BambuWatch"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --deep "$app"
ln -sfn "$app" macOS/.build/BambuWatch.app
echo "Built macOS/.build/BambuWatch.app ($arch, ad hoc)"
