#!/usr/bin/env python3
"""Linux'ta macOS için bağlamaya yetecek en küçük "SDK"yı üretir.

Apple'ın SDK'sı kopyalanmaz: her kitaplık için yalnızca macOS'ta kurulu olduğu yol
yazılır. Temel işlevlerin yeri simgeler.txt'dedir; ötekiler program açılırken aranır
(`-undefined dynamic_lookup`).

Kullanım: sdk.py <çıktı klasörü>
"""
import pathlib
import sys

FRAMEWORKS = {
    "AppKit": "C", "ApplicationServices": "A", "AVFoundation": "A", "Carbon": "A", "Cocoa": "A",
    "ColorSync": "A", "CoreFoundation": "A", "CoreGraphics": "A", "CoreMedia": "A", "CoreServices": "A", "CoreText": "A",
    "CoreVideo": "A", "Foundation": "C", "IOKit": "A", "IOSurface": "A", "Metal": "A", "OpenGL": "A",
    "QuartzCore": "A", "ScreenCaptureKit": "A", "Security": "A", "SystemConfiguration": "A", "UniformTypeIdentifiers": "A",
}
TBD = """--- !tapi-tbd
tbd-version: 4
targets: [ x86_64-macos, arm64-macos ]
install-name: '{}'
current-version: 1
compatibility-version: 1
{}...
"""


LIBS = {
    "System": "libSystem.B.dylib", "c": "libSystem.B.dylib", "m": "libSystem.B.dylib",
    "objc": "libobjc.A.dylib", "iconv": "libiconv.2.dylib",
}


def main(out: pathlib.Path) -> None:
    lib = out / "usr/lib"
    lib.mkdir(parents=True, exist_ok=True)
    table = pathlib.Path(__file__).with_name("simgeler.txt").read_text().splitlines()
    symbols = [line.split() for line in table if line and not line.startswith("#")]
    for name, real in LIBS.items():
        owner = "System" if name in "cm" else name
        names = ", ".join(f"'{s}'" for o, s in symbols if o == owner)
        exports = names and f"exports:\n  - targets: [ x86_64-macos, arm64-macos ]\n    symbols: [ {names} ]\n"
        (lib / f"lib{name}.tbd").write_text(TBD.format(f"/usr/lib/{real}", exports))
    for name, version in FRAMEWORKS.items():
        d = out / f"System/Library/Frameworks/{name}.framework"
        d.mkdir(parents=True, exist_ok=True)
        path = f"/System/Library/Frameworks/{name}.framework/Versions/{version}/{name}"
        (d / f"{name}.tbd").write_text(TBD.format(path, ""))


main(pathlib.Path(sys.argv[1]))
