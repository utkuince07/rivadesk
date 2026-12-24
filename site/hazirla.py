#!/usr/bin/env python3
"""Siteyi yayına hazırlar: yayin/ (sayfalar, varlıklar ve indirme dosyaları).

Sürüm, dosya boyutu ve SHA-256 özetleri dagitim/ içindeki gerçek dosyalardan yazılır.
Yeni sürümde notları `site/surumler.json` başına ekleyip bu betiği yeniden çalıştırmak yeter;
kurulu uygulamalar güncellemeyi yayımlanan `surum.json` dosyasından öğrenir.
"""
import hashlib
import json
import pathlib
import re
import shutil

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT, DIST = ROOT / "yayin", ROOT / "dagitim"
V = re.search(r'^version = "(.+?)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
FILES = {
    "WIN": "RivaDesk-Windows.zip", "MAC": "RivaDesk-macOS.zip", "APK": "RivaDesk.apk",
    "LIN": "RivaDesk-Linux.AppImage",
}
UPDATE = {"WIN": "windows", "MAC": "macos", "APK": "android", "LIN": "linux"}
NEWS = json.loads((ROOT / "site/surumler.json").read_text())
assert NEWS[0]["surum"] == V, "site/surumler.json içine bu sürümün notlarını ekleyin"

if OUT.exists():
    shutil.rmtree(OUT)
shutil.copytree(ROOT / "site/varlik", OUT / "varlik")
(OUT / "indir").mkdir()

values = {"SURUM": V, "I-WIN": "\ue692", "I-MAC": "\ue516", "I-LIN": "\ueb02", "I-AND": "\ue008"}
rows, packages = [], {}
for key, name in FILES.items():
    data = (DIST / name).read_bytes()
    (OUT / "indir" / name).write_bytes(data)
    values |= {key: f"indir/{name}", f"{key}-AD": name,
               f"{key}-MB": f"{len(data) / 1e6:.1f} MB".replace(".", ",")}
    digest = hashlib.sha256(data).hexdigest()
    rows.append(f"<tr><td>{name}</td><td><code>{digest}</code></td></tr>")
    packages[UPDATE[key]] = {"yol": f"indir/{name}", "boyut": len(data), "sha256": digest}
# Uygulamaların güncelleme denetimi bunu okur (src/update.rs).
(OUT / "surum.json").write_text(json.dumps({"dosyalar": packages, "surumler": NEWS}, ensure_ascii=False, indent=1))
values["OZET"] = "".join(rows)
values["WIN-SAYI"] = values["WIN-MB"].removesuffix(" MB")

for page in ("index.html", "yardim.html"):
    html = (ROOT / "site" / page).read_text()
    for part, name in (("@UST@", "ust"), ("@ALT@", "alt")):
        html = html.replace(part, (ROOT / f"site/parca/{name}.html").read_text())
    values["ANA"] = "" if page == "index.html" else "index.html"
    html = re.sub(r"@([A-Z][A-Z-]*)@", lambda m: values[m[1]], html)
    (OUT / page).write_text(html)
kur = (ROOT / "site/kur.sh").read_text()
for key, arch in (("@OZET-X86@", "x86_64"), ("@OZET-ARM@", "aarch64")):
    name = f"rivadesk-aktarici-{arch}"
    data = (DIST / name).read_bytes()
    (OUT / "indir" / name).write_bytes(data)
    kur = kur.replace(key, hashlib.sha256(data).hexdigest())
(OUT / "kur.sh").write_text(kur)
print(f"{OUT} hazır, sürüm {V}")
