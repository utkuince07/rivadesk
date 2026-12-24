#!/usr/bin/env bash
# Linux paketlerini üretir: target/linux/*.deb, *.rpm ve *.AppImage
# Gerekenler: dpkg-deb, rpmbuild, mksquashfs; AppImage çalışma parçası APPIMAGE_RUNTIME ile verilir
# (https://github.com/AppImage/type2-runtime/releases içindeki runtime-x86_64).
set -euo pipefail
cd "$(dirname "$0")/../.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
O=target/linux
cargo build --release
rm -rf "$O"; mkdir -p "$O/kok/usr/bin" "$O/kok/usr/share/applications" "$O/kok/usr/share/doc/rivadesk"
R=$O/kok

install -m755 target/release/rivadesk "$R/usr/bin/rivadesk"
strip "$R/usr/bin/rivadesk"
python3 paket/linux/eski_glibc.py "$R/usr/bin/rivadesk" 2.35
install -m644 paket/linux/rivadesk.desktop "$R/usr/share/applications/"
for n in 16 32 48 64 128 256 512; do
    install -Dm644 "assets/icons/$n.png" "$R/usr/share/icons/hicolor/${n}x$n/apps/rivadesk.png"
done
install -Dm644 assets/icon.svg "$R/usr/share/icons/hicolor/scalable/apps/rivadesk.svg"
install -m644 assets/Inter-LICENSE.txt assets/Phosphor-LICENSE.txt "$R/usr/share/doc/rivadesk/"

# --- .deb ---
D=$O/deb; cp -r "$R" "$D"; mkdir -p "$D/DEBIAN"
cat > "$D/DEBIAN/control" <<X
Package: rivadesk
Version: $V
Architecture: amd64
Maintainer: Riva Desk <rivadesk@localhost>
Installed-Size: $(du -sk "$R" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libxcb1, libpipewire-0.3-0t64 | libpipewire-0.3-0, libegl1, libgl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libwayland-client0
Recommends: xdg-desktop-portal
Section: net
Priority: optional
Description: Uzak masaüstü
 Başka bir bilgisayarın ekranını görün, faresini ve klavyesini kullanın,
 dosya gönderin. Bağlantı uçtan uca şifrelidir.
X
dpkg-deb --root-owner-group --build "$D" "$O/rivadesk_${V}_amd64.deb" >/dev/null

# --- .rpm ---
cat > "$O/rivadesk.spec" <<X
Name: rivadesk
Version: $V
Release: 1
Summary: Uzak masaustu
License: LicenseRef-RivaDesk AND MIT AND OFL-1.1
AutoReq: no
Requires: libc.so.6(GLIBC_2.35)(64bit), libxcb.so.1()(64bit), libpipewire-0.3.so.0()(64bit), libgcc_s.so.1()(64bit), libEGL.so.1()(64bit), libGL.so.1()(64bit), libxkbcommon.so.0()(64bit), libxkbcommon-x11.so.0()(64bit), libX11.so.6()(64bit), libX11-xcb.so.1()(64bit), libXcursor.so.1()(64bit), libXi.so.6()(64bit), libwayland-client.so.0()(64bit)
Recommends: xdg-desktop-portal
%define __os_install_post %{nil}
%define _build_id_links none
%description
Baska bir bilgisayarin ekranini gorun, faresini ve klavyesini kullanin, dosya gonderin.
%install
cp -r $PWD/$R/. %{buildroot}/
%files
/usr/bin/rivadesk
/usr/share/applications/rivadesk.desktop
/usr/share/icons/hicolor/*/apps/rivadesk.*
/usr/share/doc/rivadesk
X
rpmbuild -bb --quiet --define "_topdir $PWD/$O/rpm" --define "_rpmdir $PWD/$O/rpm" "$O/rivadesk.spec"
mv "$O"/rpm/x86_64/*.rpm "$O/rivadesk-$V-1.x86_64.rpm"

# --- AppImage ---
if [ -n "${APPIMAGE_RUNTIME:-}" ]; then
    A=$O/AppDir; cp -r "$R" "$A"
    cp paket/linux/rivadesk.desktop assets/icons/256.png "$A/"; mv "$A/256.png" "$A/rivadesk.png"
    ln -s rivadesk.png "$A/.DirIcon"; ln -s usr/bin/rivadesk "$A/AppRun"
    mksquashfs "$A" "$O/a.sqfs" -root-owned -noappend -comp zstd -quiet -no-progress
    cat "$APPIMAGE_RUNTIME" "$O/a.sqfs" > "$O/RivaDesk-$V-x86_64.AppImage"
    chmod +x "$O/RivaDesk-$V-x86_64.AppImage"
fi
rm -rf "$O"/{kok,deb,rpm,AppDir,a.sqfs,rivadesk.spec}
ls -lh "$O"
