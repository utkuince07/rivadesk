# Geliştirme

[← Riva Desk](../README.md)

Bütün komutlar ve yollar deponun kök klasörüne göredir.

## Derleme

Bilgisayarda kendi sisteminiz için:

```bash
cargo build --release
```

Ubuntu/Debian için önce:

```bash
sudo apt install git make nasm clang libclang-dev pkg-config libxcb1-dev libxrandr-dev libdbus-1-dev libpipewire-0.3-dev libwayland-dev libegl-dev libgbm-dev libxkbcommon-dev
```

İlk derlemede video kitaplığı libvpx GitHub'dan indirilip derlenir (`paket/vpx/build.sh`).

Dağıtım paketleri Linux'ta üretilir. Her betiğin başında gerekenler yazar:

| Betik | Çıktı |
|---|---|
| `cargo build --release --target x86_64-pc-windows-gnu` | Windows `.exe` (`gcc-mingw-w64-x86-64` gerekir) |
| `paket/linux/build.sh` | `target/linux/` içinde `RivaDesk-Linux.AppImage`; `APPIMAGE_RUNTIME` ister |
| `paket/macos/build.sh` | `target/RivaDesk-macOS.zip`; Mac'te de çalışır |
| `android/build.sh` | `target/apk/RivaDesk.apk`; Android SDK + NDK gerekir |

## Kod haritası

| Dosya | Görev |
|---|---|
| `src/proto.rs` | Mesajlar, çerçeveleme, adres çözümleme |
| `src/crypto.rs` | Parolayla el sıkışma ve şifreli kanal |
| `src/p2p.rs` | Riva Desk ağı: kimlikle doğrudan bağlantı (iroh) |
| `api/kimlik.mjs` | Vercel'de çalışan kimlik hizmeti; `KIMLIK_ANAHTARI` (en az 32 karakter) ister |
| `src/relay.rs` | Buluşma/aktarma sunucusu |
| `aktarici/` | Aynı sunucunun ekran kitaplığı istemeyen tek dosyalık hali (`aktarici/build.sh`) |
| `src/viewer.rs`, `src/clip.rs` | Bağlanan tarafın ağ kısmı, pano |
| `src/host.rs` | Kontrol edilen taraf; sisteme özgü parçalar `platform::host` ve `android::share` içinde |
| `src/frames.rs` | Fark bulma, JPEG/VP9 kararı ve kodlama |
| `src/desktop/capture.rs`, `input.rs` | Ekran yakalama; fare ve klavye |
| `src/desktop/dxgi.rs`, `x11.rs` | Windows ve X11'de hızlı ekran yakalama |
| `src/desktop/service.rs`, `bridge.rs` | Windows hizmeti ve SYSTEM yetkili yardımcı: UAC, yönetici pencereleri, kilit ekranı. Pencere programıyla adlı boru ve paylaşılan bellek üzerinden konuşur. Günlük: `Program Files\Riva Desk\hizmet.log` |
| `src/desktop/setup.rs` | Windows'a kurma, onarma ve kaldırma (`install`, `uninstall` alt komutları) |
| `src/pace.rs` | Bit hızını ve kare akışını hatta uydurma |
| `src/update.rs` | Güncelleme denetimi, indirme, doğrulama ve yerine koyma |
| `src/files.rs`, `src/sound.rs` | Dosya aktarımı ve klasör listesi; ses yakalama, kodlama, çalma |
| `src/desktop/record.rs` | Oturumu WebM olarak kaydetme |
| `src/video/` | VP9 kodlama ve çözme (libvpx) |
| `src/desktop/wayland.rs` | Wayland'da portal ile ekran, fare ve klavye |
| `src/desktop/platform.rs` | Uyku engelleme, sistemle başlatma, eksik izinler |
| `src/desktop/gui/` | Arayüz: `theme` bileşenler, `home`, `settings`, `session` |
| `src/android/`, `android/` | Telefon uygulamasının Rust köprüsü ve arayüzü. Paylaşım: `share.rs`, `Share` (ekran, ses, bildirim), `Control` (erişilebilirlik hizmetiyle dokunma ve yazı) |
| `paket/` | macOS ve Linux paketleri |

## Web sitesi

Kaynak `site/` klasöründedir. Yeni sürümün notları önce `site/surumler.json` başına eklenir;
kurulu uygulamalar güncellemeyi yayımlanan `surum.json` dosyasından öğrenir. `python3 site/hazirla.py`, `dagitim/` içindeki dosyalardan sürümü,
boyutları ve SHA-256 özetlerini yazıp yayına hazır siteyi `yayin/` içine koyar. Vercel `vercel.json`
sayesinde bu klasörü olduğu gibi yayımlar; `main` dalına her gönderimde site yenilenir.
