#!/usr/bin/env bash
# Linux sürümünü üretir: target/linux/RivaDesk-Linux.AppImage (bütün dağıtımlar için tek dosya)
# Gerekenler: mksquashfs ve APPIMAGE_RUNTIME ile verilen AppImage çalışma parçası
# (https://github.com/AppImage/type2-runtime/releases içindeki runtime-x86_64).
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${APPIMAGE_RUNTIME:?AppImage çalışma parçası (runtime-x86_64) gerekli}"
O=target/linux
cargo build --release
rm -rf "$O"; A=$O/AppDir
install -Dm755 target/release/rivadesk "$A/usr/bin/rivadesk"
strip "$A/usr/bin/rivadesk"
python3 paket/linux/eski_glibc.py "$A/usr/bin/rivadesk" 2.35
install -Dm644 paket/linux/rivadesk.desktop "$A/usr/share/applications/rivadesk.desktop"
for n in 16 32 48 64 128 256 512; do
    install -Dm644 "assets/icons/$n.png" "$A/usr/share/icons/hicolor/${n}x$n/apps/rivadesk.png"
done
install -Dm644 assets/icon.svg "$A/usr/share/icons/hicolor/scalable/apps/rivadesk.svg"
install -Dm644 -t "$A/usr/share/doc/rivadesk/" assets/*LICENSE.txt
cp paket/linux/rivadesk.desktop "$A/"; cp assets/icons/256.png "$A/rivadesk.png"
ln -s rivadesk.png "$A/.DirIcon"; ln -s usr/bin/rivadesk "$A/AppRun"
mksquashfs "$A" "$O/a.sqfs" -root-owned -noappend -comp zstd -quiet -no-progress
cat "$APPIMAGE_RUNTIME" "$O/a.sqfs" > "$O/RivaDesk-Linux.AppImage"
chmod +x "$O/RivaDesk-Linux.AppImage"
rm -rf "$A" "$O/a.sqfs"
ls -lh "$O"
