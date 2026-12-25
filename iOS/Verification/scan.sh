#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
export SDKROOT="$(xcrun --sdk iphonesimulator --show-sdk-path)"
mkdir -p .build/scan
sed 's/^@main struct PrintDeckApp/struct PrintDeckApp/' PrintDeck/PrintDeckApp.swift > .build/scan/Dashboard.swift
sources=()
for f in PrintDeck/*.swift; do
    if [[ "$f" != PrintDeck/PrintDeckApp.swift ]]; then sources+=("$f"); fi
done
xcrun --sdk iphonesimulator swiftc -D SCAN_TEST -sdk "$SDKROOT" -target arm64-apple-ios17.0-simulator \
  -module-cache-path .build/identity-cache -import-objc-header BWPair/Bridge.h \
  -L .build/target/aarch64-apple-ios-sim/release -lbwpair -framework Security \
  .build/scan/Dashboard.swift "${sources[@]}" Verification/ScanRoute.swift -o .build/scan/check
xcrun simctl spawn "$(cat .build/sim)" "$PWD/.build/scan/check"
