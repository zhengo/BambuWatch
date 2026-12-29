#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin ]] || { echo "Run on a Mac" >&2; exit 2; }
sw_vers -productVersion
arch=$(uname -m)
echo "$arch"
xcodebuild -version
xcrun swiftc --version
revision=$(git rev-parse HEAD)
echo "$revision"
bash macOS/build.sh
app=$(readlink macOS/.build/BambuWatch.app)
work=$(dirname "$app")
[[ "$(cat "$app/Contents/Resources/SourceRevision.txt")" == "$revision" ]] || {
    echo 'A clean platform checkout is required for a traceable package.' >&2; exit 3;
}
xcrun --sdk macosx swiftc -swift-version 5 -parse-as-library -D BAMBUWATCH_MAC \
    -target "$arch-apple-macosx14.0" -module-cache-path "$PWD/macOS/.build/cache" \
    iOS/PrintDeck/{SampleData,Transport,MQTT}.swift macOS/Sources/{Status,LocalPath}.swift \
    macOS/Tests/Checks.swift -o "$work/check"
"$work/check"
# Type-check the same three files for iPhone without the Mac conditional.
xcrun --sdk iphoneos swiftc -typecheck -swift-version 5 -target arm64-apple-ios17.0 \
    -sdk "$(xcrun --sdk iphoneos --show-sdk-path)" -module-cache-path "$PWD/macOS/.build/cache" \
    iOS/PrintDeck/{SampleData,Transport,MQTT}.swift
echo "iOS shared source check passed"
# Keep Launch Services and stdout paths short even for deeply nested checkouts.
# Test the archive after extraction, as a user would open the app from Finder.
stage=$(mktemp -d /tmp/BambuWatch.XXXXXXXX)
trap 'if [[ "$stage" == /tmp/BambuWatch.???????? ]]; then rm -rf -- "$stage"; fi' EXIT
version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")
name="BambuWatch-macOS-$version-$arch-${revision:0:12}"
ditto -c -k --keepParent --norsrc "$app" "$stage/$name.zip"
unzip -tq "$stage/$name.zip"
ditto -x -k "$stage/$name.zip" "$stage/unpacked"
unpacked="$stage/unpacked/BambuWatch.app"
codesign --verify --strict --deep "$unpacked"
cmp "$app/Contents/MacOS/BambuWatch" "$unpacked/Contents/MacOS/BambuWatch"
touch "$stage/entry.txt"
if ! open -W -n --stdout "$stage/entry.txt" "$unpacked" --args --check-menu; then
    grep -E '^(STATUS |MENU )' "$stage/entry.txt" || true
    exit 4
fi
grep -E '^(STATUS |MENU )' "$stage/entry.txt" || true
grep -qx BAMBUWATCH_MENU_OK "$stage/entry.txt" || { echo 'Menu verification failed' >&2; exit 4; }
echo "Launch Services: menu opened and closed"
mkdir -p macOS/output
cp "$stage/$name.zip" "macOS/output/$name.zip"
cd macOS/output
shasum -a 256 "$name.zip" | tee "$name.zip.sha256"
echo "Local acceptance build only. Ad hoc, not notarized."
