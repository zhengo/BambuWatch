#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
mkdir -p .build
tmp=$(mktemp -d "$PWD/.build/identity.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
cp Reference/printer.pem "$tmp/"
(
 cd "$tmp"
 openssl req -x509 -newkey rsa:2048 -nodes -subj /CN=TestRoot -days 4000 -keyout ca.key -out ca.pem -addext 'basicConstraints=critical,CA:TRUE' 2>/dev/null
 for name in san cn other wrong client wild shortNoEKU longEKU longSAN; do
   cn=UNITTEST1234567
   usage=serverAuth
   case "$name" in
     wrong) cn=WRONGTEST123456 ;;
     wild) cn='UNITTEST*' ;;
     client) usage=clientAuth ;;
   esac
   printf '%s\n' "extendedKeyUsage=$usage" 'basicConstraints=CA:FALSE' > ext
   days=1
   if [[ "$name" == cn ]]; then
     echo 'basicConstraints=CA:FALSE' > ext
     days=3650
   fi
   case "$name" in
     san|wrong) echo 'subjectAltName=DNS:UNITTEST1234567' >> ext ;;
     other) echo 'subjectAltName=DNS:printer.local' >> ext ;;
   esac
   if [[ "$name" == shortNoEKU ]]; then echo "basicConstraints=CA:FALSE" > ext; fi
   if [[ "$name" == longEKU || "$name" == longSAN ]]; then days=3650; fi
   if [[ "$name" == longSAN ]]; then echo "subjectAltName=DNS:UNITTEST1234567" >> ext; fi
   openssl req -new -newkey rsa:2048 -nodes -subj "/CN=$cn" -keyout leaf.key -out leaf.csr 2>/dev/null
   if [[ "$name" == cn ]]; then
     /usr/bin/openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -sha256 -days 3650 -out cn.pem 2>/dev/null
     openssl x509 -in cn.pem -noout -text | grep 'Version:'
     continue
   fi
   openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -sha256 -days "$days" -extfile ext -out "$name.pem" 2>/dev/null
 done
)
sdk=$(xcrun --sdk iphonesimulator --show-sdk-path)
SDKROOT="$sdk" xcrun --sdk iphonesimulator swiftc -sdk "$sdk" -target arm64-apple-ios17.0-simulator -module-cache-path .build/identity-cache PrintDeck/{SampleData,Transport,MQTT}.swift Verification/IdentityTests.swift -o "$tmp/test" "$@"
xcrun simctl spawn "$(cat .build/sim)" "$tmp/test" "$tmp"
