#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
mkdir -p .build
openssl_home=${OPENSSL_HOME:-/opt/homebrew/opt/openssl@3}
xcrun clang -Wall -Wextra -Werror -I"$openssl_home/include" -L"$openssl_home/lib" Verification/bwpair_tls.c -lssl -lcrypto -o .build/bwpair_tls
.build/bwpair_tls
sdk=$(xcrun --sdk iphoneos --show-sdk-path)
SDKROOT="$sdk" xcrun --sdk iphoneos swiftc -typecheck -sdk "$sdk" -target arm64-apple-ios17.0 -module-cache-path .build/identity-cache Verification/BWExport.swift
python3 Verification/bwpair.py
