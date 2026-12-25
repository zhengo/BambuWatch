#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
export SDKROOT="$(xcrun --sdk iphonesimulator --show-sdk-path)"
xcrun --sdk iphonesimulator swiftc -sdk "$SDKROOT" -target arm64-apple-ios17.0-simulator \
  -module-cache-path .build/identity-cache -import-objc-header BWPair/Bridge.h \
  -L .build/target/aarch64-apple-ios-sim/release -lbwpair -framework Security \
  Verification/PD3Smoke.swift -o .build/pd3smoke
xcrun simctl spawn "$(cat .build/sim)" "$PWD/.build/pd3smoke"
