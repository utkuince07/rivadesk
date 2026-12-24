#!/usr/bin/env bash
# Android APK'sını Gradle olmadan derler. Gerekenler: JDK 17+, ANDROID_HOME altında
# platforms;android-35, build-tools;35.0.1 ve bir NDK; rustup hedefleri.
# Kullanım: android/build.sh [abi...]   (varsayılan: bütün telefonlar)
# Video kitaplığı için ayrıca git, make, perl ve nasm (paket/vpx/build.sh).
# İmza: RIVADESK_KEYSTORE ve RIVADESK_KEYSTORE_PASSWORD
set -euo pipefail
cd "$(dirname "$0")/.."
: "${ANDROID_HOME:?ANDROID_HOME ayarlanmalı}" "${RIVADESK_KEYSTORE:?imza dosyası}" "${RIVADESK_KEYSTORE_PASSWORD:?imza parolası}"
export RIVADESK_KEYSTORE_PASSWORD
tools=$ANDROID_HOME/build-tools/35.0.1
jar=$ANDROID_HOME/platforms/android-35/android.jar
clang=$(ls -d "$ANDROID_HOME"/ndk/*/toolchains/llvm/prebuilt/* | tail -1)/bin
export ANDROID_NDK_HOME=$(ls -d "$ANDROID_HOME"/ndk/* | tail -1)
abis=("$@"); [ ${#abis[@]} -gt 0 ] || abis=(arm64-v8a armeabi-v7a x86_64)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
IFS=. read -r a b c <<<"$version"
out=target/apk; rm -rf "$out"; mkdir -p "$out"/{gen,classes,dex,lib,assets}

for abi in "${abis[@]}"; do
  case $abi in
    arm64-v8a) t=aarch64-linux-android cc=aarch64-linux-android26-clang ;;
    armeabi-v7a) t=armv7-linux-androideabi cc=armv7a-linux-androideabi26-clang ;;
    x86_64) t=x86_64-linux-android cc=x86_64-linux-android26-clang ;;
    *) echo "bilinmeyen abi: $abi" >&2; exit 1 ;;
  esac
  var=$(echo "$t" | tr a-z- A-Z_)
  low=${t//-/_}
  env "CARGO_TARGET_${var}_LINKER=$clang/$cc" "CC_$low=$clang/$cc" "AR_$low=$clang/llvm-ar" CARGO_TARGET_DIR=target/android \
    cargo rustc --quiet --release --lib --crate-type cdylib --target "$t" -- -C link-arg=-Wl,-z,max-page-size=16384
  mkdir -p "$out/lib/$abi"
  cp "target/android/$t/release/librivadesk.so" "$out/lib/$abi/"
done
cp assets/*.ttf assets/*LICENSE.txt "$out/assets/"

"$tools/aapt2" compile --dir android/res -o "$out/res.zip"
"$tools/aapt2" link -o "$out/base.apk" -I "$jar" --manifest android/AndroidManifest.xml -A "$out/assets" \
  --java "$out/gen" --min-sdk-version 26 --target-sdk-version 35 \
  --version-code $((a * 10000 + b * 100 + c)) --version-name "$version" "$out/res.zip"
javac -Xlint:all,-options,-deprecation,-serial -Werror --release 17 -encoding UTF-8 -cp "$jar" -d "$out/classes" \
  $(find android/java "$out/gen" -name '*.java')
"$tools/d8" --release --min-api 26 --lib "$jar" --output "$out/dex" $(find "$out/classes" -name '*.class')
(cd "$out" && zip -q -j base.apk dex/classes.dex && zip -q -0 -r base.apk lib)
"$tools/zipalign" -f -P 16 4 "$out/base.apk" "$out/aligned.apk"
"$tools/apksigner" sign --ks "$RIVADESK_KEYSTORE" --ks-pass env:RIVADESK_KEYSTORE_PASSWORD \
  --out "$out/RivaDesk.apk" "$out/aligned.apk"
"$tools/apksigner" verify "$out/RivaDesk.apk"
ls -lh "$out/RivaDesk.apk"
