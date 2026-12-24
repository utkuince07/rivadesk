#!/usr/bin/env bash
# Linux'ta ya da Mac'te macOS paketini üretir: target/RivaDesk-macOS.zip (Intel + Apple Silicon)
# Linux'ta gerekenler: rustup target add aarch64-apple-darwin x86_64-apple-darwin, clang, llvm (lipo, ar), nasm,
# rcodesign ve libvpx için ZIG=<ziglang/zig yolu> (pip install ziglang)
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR=target/mac MACOSX_DEPLOYMENT_TARGET=12.3
APP="target/mac/Riva Desk.app"
if [ "$(uname)" != Darwin ]; then
    export SDKROOT="$PWD/target/mac/sdk"
    python3 paket/macos/sdk.py "$SDKROOT"
    AR=$(command -v llvm-ar || ls /usr/lib/llvm-*/bin/llvm-ar | tail -1)
    for t in aarch64_apple_darwin x86_64_apple_darwin; do
        export "CC_$t=clang" "AR_$t=$AR" "CFLAGS_$t=-isystem $SDKROOT/usr/include"
    done
    export RUSTFLAGS="-C linker=rust-lld -C linker-flavor=ld64.lld -C link-arg=-undefined -C link-arg=dynamic_lookup"
fi
for t in aarch64-apple-darwin x86_64-apple-darwin; do cargo build --release --target "$t"; done
LIPO=$(command -v lipo || command -v llvm-lipo || ls /usr/lib/llvm-*/bin/llvm-lipo | tail -1)
"$LIPO" -create -output target/mac/rivadesk target/mac/{aarch64,x86_64}-apple-darwin/release/rivadesk
python3 paket/macos/bundle.py target/mac/rivadesk "$APP"
if [ "$(uname)" = Darwin ]; then
    codesign --force --sign "${RIVADESK_SIGN:--}" "$APP"
else
    "${RCODESIGN:-rcodesign}" sign "$APP"
fi
python3 paket/macos/bundle.py --zip "$APP" target/RivaDesk-macOS.zip
ls -lh target/RivaDesk-macOS.zip
