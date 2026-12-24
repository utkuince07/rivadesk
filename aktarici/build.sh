#!/usr/bin/env bash
# Sunucu programını Intel/AMD ve ARM için derler: dagitim/rivadesk-aktarici-{x86_64,aarch64}
# Gerekenler: rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p dagitim
for a in x86_64 aarch64; do
    var=CARGO_TARGET_$(echo "$a" | tr a-z A-Z)_UNKNOWN_LINUX_MUSL
    env "${var}_LINKER=rust-lld" "${var}_RUSTFLAGS=-Clinker-flavor=ld.lld -Clink-self-contained=yes" \
        cargo build --quiet --release --manifest-path aktarici/Cargo.toml \
        --target-dir target/aktarici --target "$a-unknown-linux-musl"
    install -m755 "target/aktarici/$a-unknown-linux-musl/release/rivadesk-aktarici" "dagitim/rivadesk-aktarici-$a"
done
ls -lh dagitim/rivadesk-aktarici-*
