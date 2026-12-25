#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
mkdir -p .build
tmp=$(mktemp -d .build/localtests.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
(
 cd "$tmp"
 openssl req -x509 -newkey rsa:2048 -nodes -subj /CN=TestRoot -days 2 -keyout ca.key -out ca.pem -addext 'basicConstraints=critical,CA:TRUE' 2>/dev/null
 openssl req -new -newkey rsa:2048 -nodes -subj /CN=UNITTEST1234567 -keyout leaf.key -out leaf.csr 2>/dev/null
 printf '%s\n' 'subjectAltName=DNS:UNITTEST1234567' 'extendedKeyUsage=serverAuth' 'basicConstraints=CA:FALSE' > ext
 openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 1 -extfile ext -out leaf.pem 2>/dev/null
)
xcrun swiftc -module-cache-path .build/swiftcache PrintDeck/{SampleData,Transport,MQTT,Camera,Video,Fleet,Diagnostics}.swift Verification/main.swift -o "$tmp/test"
"$tmp/test" "$tmp"
