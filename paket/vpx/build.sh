#!/usr/bin/env bash
# libvpx'i (yalnızca VP9) istenen hedefler için derler: target/vpx/<rust hedefi>/libvpx.a
# Kullanım: paket/vpx/build.sh [hedef...]
# Gerekenler: git, make, perl, nasm; Windows için mingw-w64, Android için ANDROID_NDK_HOME,
# macOS için ZIG (ziglang; Mac başlıkları onunla gelir) ve llvm-ar.
set -euo pipefail
cd "$(dirname "$0")/../.."
VPX=v1.17.0
SUM=6df3ec34557879fff673706f4a1d9fbd0f3a6f0e
O=$PWD/target/vpx
SRC=$O/src
mkdir -p "$O"
[ -d "$SRC" ] || git -c advice.detachedHead=false clone -q --depth 1 -b $VPX https://github.com/webmproject/libvpx "$SRC"
[ "$(git -C "$SRC" rev-parse HEAD)" = $SUM ] || { echo "beklenmeyen libvpx sürümü" >&2; exit 1; }
LLVM_AR=$(command -v llvm-ar || ls /usr/lib/llvm-*/bin/llvm-ar 2>/dev/null | tail -1 || true)
NDK=$(ls -d "${ANDROID_NDK_HOME:-/yok}"/toolchains/llvm/prebuilt/*/bin 2>/dev/null | head -1 || true)

[ $# -gt 0 ] || set -- x86_64-unknown-linux-gnu
for t in "$@"; do
    [ -f "$O/$t/libvpx.a" ] && [ "$O/$t/libvpx.a" -nt paket/vpx/build.sh ] \
        && [ "$O/$t/libvpx.a" -nt src/video/rv.c ] && continue
    echo "libvpx: $t"
    extra=()
    unset MAKEFLAGS MFLAGS CC CXX LD AR AS STRIP NM CROSS CFLAGS LDFLAGS RANLIB
    case $t in
    x86_64-unknown-linux-gnu) v=x86_64-linux-gcc;;
    x86_64-pc-windows-gnu) v=x86_64-win64-gcc; export CROSS=x86_64-w64-mingw32-;;
    aarch64-apple-darwin | x86_64-apple-darwin)
        arch=${t%%-*}
        if [ "$(uname)" = Darwin ]; then
            v=${arch/aarch64/arm64}-darwin21-gcc
            export CC="clang -arch ${arch/aarch64/arm64}" AR=ar
        else
        : "${ZIG:?ziglang yolu}"
        # configure Xcode aramasın: araçlar zig ve llvm.
        B=$O/arac-$arch; mkdir -p "$B"
        # zig -march=armv8-a yazımını tanımaz; Apple hedefi NEON'u zaten içerir.
        cat > "$B/cc" <<X
#!/usr/bin/env bash
a=(); for x in "\$@"; do case \$x in -march=*) ;; *) a+=("\$x");; esac; done
exec "$ZIG" cc -target $arch-macos.12.3 "\${a[@]}"
X
        chmod +x "$B/cc"
        export CC=$B/cc CXX=$B/cc LD=$B/cc AR=$LLVM_AR RANLIB=true STRIP=true NM=nm
        case $arch in
        aarch64) v=arm64-linux-gcc; extra=(--disable-runtime-cpu-detect --disable-neon-dotprod --disable-neon-i8mm --disable-sve --disable-sve2);;
        x86_64) v=x86_64-darwin21-gcc;;
        esac
        fi;;
    aarch64-linux-android) v=arm64-android-gcc; cc=aarch64-linux-android26-clang;;
    armv7-linux-androideabi) v=armv7-android-gcc; cc=armv7a-linux-androideabi26-clang;;
    x86_64-linux-android) v=x86_64-android-gcc; cc=x86_64-linux-android26-clang;;
    *) echo "bilinmeyen hedef: $t" >&2; exit 1;;
    esac
    case $t in *android*)
        export CC=$NDK/$cc CXX=$NDK/$cc++ LD=$NDK/$cc AR=$NDK/llvm-ar STRIP=$NDK/llvm-strip NM=$NDK/llvm-nm RANLIB=true
        case $t in x86_64*) ;; *) export AS=$NDK/$cc;; esac;;
    esac
    rm -rf "${O:?}/$t"; mkdir -p "$O/$t"
    (
        cd "$O/$t"
        ../src/configure --target=$v --disable-vp8 --enable-realtime-only --enable-pic --enable-static \
            --disable-shared --disable-examples --disable-tools --disable-docs --disable-unit-tests \
            --disable-webm-io --disable-libyuv --enable-multithread --enable-runtime-cpu-detect "${extra[@]}" > yapi.log 2>&1 \
            || { tail -20 yapi.log config.log; exit 1; }
        # Windows'ta iş parçacıkları winpthread DLL'i istemesin.
        case $t in *windows*) sed -i 's/HAVE_PTHREAD_H 1/HAVE_PTHREAD_H 0/' vpx_config.h;; esac
        make -j"$(nproc)" libvpx.a >> yapi.log 2>&1 || { grep -iE "error|hata" yapi.log | head -20; exit 1; }
        ${CC:-${CROSS:-}gcc} -O2 -fPIC -Wall -Wextra -Werror -I../src -I. -c ../../../src/video/rv.c -o rv.o
        case $t in *apple*|*android*) "$AR" rs libvpx.a rv.o 2>/dev/null;; *) "${CROSS:-}ar" rs libvpx.a rv.o 2>/dev/null;; esac
    )
done
