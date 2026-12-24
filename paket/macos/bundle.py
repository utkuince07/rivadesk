#!/usr/bin/env python3
"""Riva Desk.app paketini ve zip dosyasını yazar.

Kullanım: bundle.py <universal program> <Riva Desk.app>        paketi kurar
          bundle.py --zip <Riva Desk.app> <çıktı.zip>          çalıştırma iznini koruyarak sıkıştırır
"""
import pathlib
import re
import shutil
import stat
import struct
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
ICONS = {b"icp4": 16, b"icp5": 32, b"icp6": 64, b"ic07": 128, b"ic08": 256, b"ic09": 512,
         b"ic10": 1024, b"ic11": 32, b"ic12": 64, b"ic13": 256, b"ic14": 512}


def icns() -> bytes:
    body = b""
    for kind, size in ICONS.items():
        png = (ROOT / f"assets/icons/mac/{size}.png").read_bytes()
        body += kind + struct.pack(">I", len(png) + 8) + png
    return b"icns" + struct.pack(">I", len(body) + 8) + body


def bundle(program: pathlib.Path, app: pathlib.Path) -> None:
    if app.exists():
        shutil.rmtree(app)
    (app / "Contents/MacOS").mkdir(parents=True)
    (app / "Contents/Resources").mkdir()
    version = re.search(r'^version = "(.+?)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
    plist = (ROOT / "paket/macos/Info.plist").read_text().replace("@SURUM@", version)
    (app / "Contents/Info.plist").write_text(plist)
    (app / "Contents/PkgInfo").write_text("APPL????")
    for lic in pathlib.Path("assets").glob("*LICENSE.txt"):
        shutil.copy(lic, app / "Contents/Resources" / lic.name)
    (app / "Contents/Resources/rivadesk.icns").write_bytes(icns())
    target = app / "Contents/MacOS/rivadesk"
    shutil.copy(program, target)
    target.chmod(0o755)


def pack(app: pathlib.Path, out: pathlib.Path) -> None:
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in sorted(p for p in app.rglob("*") if p.is_file()):
            info = zipfile.ZipInfo.from_file(f, str(f.relative_to(app.parent)))
            info.create_system = 3
            info.external_attr = (stat.S_IFREG | stat.S_IMODE(f.stat().st_mode)) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, f.read_bytes())


if sys.argv[1] == "--zip":
    pack(pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]))
else:
    bundle(pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]))
