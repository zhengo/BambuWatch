#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
if [[ -x "$PWD/.build/cargo/bin/cargo" ]]; then
    export RUSTUP_HOME="$PWD/.build/rustup" CARGO_HOME="$PWD/.build/cargo"
    export PATH="$CARGO_HOME/bin:$PATH"
fi
export CARGO_TARGET_DIR="$PWD/.build/target" IPHONEOS_DEPLOYMENT_TARGET=17.0
cd BWPair
cargo test --locked --release
cargo build --locked --release --target aarch64-apple-ios --target aarch64-apple-ios-sim
