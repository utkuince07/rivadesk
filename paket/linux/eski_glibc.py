#!/usr/bin/env python3
"""Programın yalnızca varsa kullandığı glibc işlevleri eski dağıtımlarda açılışı engellemesin.

Rust, pidfd_spawnp ve pidfd_getpid'i zayıf (yoksa atlanır) olarak ister ama bağlayıcı
GLIBC_2.39 sürümünü zorunlu yazar. Bu sürümü yalnız zayıf simgeler istiyorsa kaydı
çıkarır; zorunlu bir simge istiyorsa dokunmadan hata verir.

Kullanım: eski_glibc.py <program> [en yeni zorunlu sürüm, örn. 2.35]
"""
import struct
import sys

path, limit = sys.argv[1], tuple(map(int, sys.argv[2].split(".")))
d = bytearray(open(path, "rb").read())
assert d[:6] == b"\x7fELF\x02\x01", "64 bit little-endian ELF bekleniyordu"
shoff, = struct.unpack_from("<Q", d, 0x28)
shentsize, shnum = struct.unpack_from("<HH", d, 0x3A)
sections = [struct.unpack_from("<IIQQQQIIQQ", d, shoff + i * shentsize) for i in range(shnum)]
by_type = {s[1]: s for s in sections}
dynsym, versym, verneed = by_type[11], by_type[0x6FFFFFFF], by_type[0x6FFFFFFE]
strtab = sections[dynsym[6]][4]


def text(offset: int) -> str:
    return d[strtab + offset:d.index(0, strtab + offset)].decode()


users = {}  # sürüm numarası -> (simge, zayıf mı, versym yeri)
for i in range(dynsym[5] // 24):
    name, info, _, shndx = struct.unpack_from("<IBBH", d, dynsym[4] + i * 24)
    where = versym[4] + i * 2
    version, = struct.unpack_from("<H", d, where)
    if shndx == 0:
        users.setdefault(version & 0x7FFF, []).append((text(name), info >> 4 == 2, where))

at = verneed[4]
while True:
    _, count, _, aux, following = struct.unpack_from("<HHIII", d, at)
    link, a = at + 8, at + aux  # link: bu kaydı gösteren uzaklığın yeri
    base = at
    while True:
        _, _, other, name, step = struct.unpack_from("<IHHII", d, a)
        version = text(name)
        number = version.removeprefix("GLIBC_")
        if number != version and number[0].isdigit() and tuple(map(int, number.split("."))) > limit:
            must = [n for n, weak, _ in users.get(other, []) if not weak]
            if must or count == 1:
                sys.exit(f"{version} zorunlu: {must}")
            for _, _, where in users.get(other, []):
                struct.pack_into("<H", d, where, 1)  # sürümsüz
            struct.pack_into("<I", d, link, a + step - base if step else 0)
            count -= 1
            struct.pack_into("<H", d, at + 2, count)
            print(f"{version} çıkarıldı")
        else:
            link, base = a + 12, a
        if not step:
            break
        a += step
    if not following:
        break
    at += following
open(path, "wb").write(d)
