# Riva Desk

Rust ile yazılmış uzak masaüstü. Bilgisayarlarda (Windows, macOS, Linux) aynı program hem
yardım alan hem yardım eden tarafta çalışır. Android uygulaması bu bilgisayarlara bağlanıp
onları yönetir; telefonun kendi ekranını paylaşmaz.

| Sistem | Dosya | En düşük sürüm |
|---|---|---|
| Windows | `RivaDesk.exe` (kurulumsuz) | Windows 10, 64 bit |
| macOS | `RivaDesk-macOS.zip` (Intel + Apple Silicon) | 12.3 |
| Linux | `.deb`, `.rpm`, `.AppImage` | glibc 2.35 (Ubuntu 22.04, Debian 12, Fedora 36), PipeWire |
| Android | `RivaDesk.apk` | 8.0 |

- 9 haneli kimlikle (aktarıcı sunucu üzerinden) veya IP ile doğrudan bağlantı
- Uçtan uca şifreleme: SPAKE2 + ChaCha20-Poly1305; aktarıcı içeriği göremez
- Bağlantı onayı, fare/pano/dosya izinleri, izlenirken sürekli görünen uyarı şeridi
- Yalnızca değişen bölgeler gönderilir; ekran durunca görüntü keskinleşir
- İki yönlü metin panosu, sürükle bırak ile dosya gönderme, çoklu monitör, tam ekran
- İsteğe bağlı sabit parola ve gözetimsiz erişim
- **Süre sınırı yok.** Bağlantı koparsa kendiliğinden, yeniden onay istemeden geri gelir
  (15 dakika içinde); oturum sırasında bilgisayar uyumaz
- Koyu/açık tema, 6 vurgu rengi, yazı boyutu; önizlemeli, aranabilir bilgisayar listesi
- Tek tuşla davet metni, uzak ekranın görüntüsünü kaydetme, gecikme göstergesi

## Kurulum

- **Windows:** `.exe` imzalı olmadığı için SmartScreen ilk açılışta uyarabilir: "Ek bilgi" >
  "Yine de çalıştır".
- **macOS:** Zip'i açıp uygulamayı Uygulamalar klasörüne taşıyın. Apple imzası olmadığından ilk
  açılış engellenir: Sistem Ayarları > Gizlilik ve Güvenlik > "Yine de Aç". Ekranı paylaşmak için
  aynı yerden Ekran Kaydı ve Erişilebilirlik iznini verin, sonra programı yeniden açın.
  Yeni sürüme geçince bu izinler yeniden istenir.
- **Linux:** `sudo apt install ./rivadesk_*.deb` veya `sudo dnf install ./rivadesk-*.rpm`;
  AppImage'a çalıştırma izni verip açmak da yeter.
- **Android:** APK'yı açın, tarayıcıya ya da dosya yöneticisine "bilinmeyen uygulama yükleme"
  izni verin.

UzakMasa adlı eski sürümün ayarları ve bilgisayar listesi ilk açılışta kendiliğinden taşınır.

## Kullanım

**Aynı ağda:** İki bilgisayarda da programı açın. Karşı tarafın "Yerel ağ adresi" ve
parolasını yazıp Bağlan'a basın, karşı taraf isteği kabul etsin. Güvenlik duvarında
TCP 7420 açık olmalı.

**İnternet üzerinden:** İki tarafın da ulaşabildiği bir sunucuda (ör. küçük bir VPS)
aktarıcıyı kurun, TCP 7419'u açın:

```bash
curl -fsSL https://rivadesk.vercel.app/kur.sh | sudo bash
```

Elle çalıştırmak için `rivadesk relay` de aynı işi görür.

Sonra iki bilgisayarda Ayarlar > Bağlantı > Aktarıcı sunucu alanına sunucunun adresini yazın.
Program 9 haneli kimliğini alır. Telefonda aynı adres Ayarlar > Aktarıcı sunucu alanına yazılır.

**Telefonda:** Bir kez dokunmak tıklar, uzun basmak ya da iki parmakla dokunmak sağ tıklar. İki kez
dokunup ikincisinde basılı tutmak sürükler, iki parmak kaydırır veya yakınlaştırır. Araç
çubuğundaki imleç düğmesi "dokunduğum yere tıkla" kipine geçirir.

**Penceresiz paylaşım** (parolayı bilen, sorulmadan bağlanır):

```bash
RIVADESK_PASSWORD='uzun-bir-parola' rivadesk host
```

Tam ekrandan çıkış: Shift + F11. Gelen dosyalar İndirilenler klasörüne kaydedilir.

## Güvenlik

- Parola ağdan hiç geçmez; her tahmin canlı bir bağlantı gerektirir. Art arda 5
  hatalı denemeden sonra bekleme süresi 30 saniyeden başlayıp katlanır.
- Aktarıcı kimin kime bağlandığını ve trafik miktarını görür, içeriği göremez.
  Aktarıcıya giden kayıt anahtarı şifresizdir: ağı dinleyen biri kimliğinizi
  üstlenebilir ama parolayı bilmeden bağlantıyı okuyamaz.
- Bilgisayar kartlarındaki son görüntüler ayar klasöründe, yalnızca bağlanan bilgisayarda
  saklanır; Ayarlar'dan kapatınca silinir.
- Sabit parola, ayar dosyasında düz metin durur (Unix'te yalnızca sahibi okuyabilir).

## Sınırlar

- Ses, uzaktan dosya indirme, P2P delik açma (NAT traversal) ve H.264 yok.
- Windows'ta yönetici pencereleri, UAC ve kilit ekranı kontrol edilemez.
- macOS sürümü Linux'ta çapraz derlendi, gerçek bir Mac'te henüz denenmedi.
- Wayland'da paylaşım için masaüstü ortamının uzak masaüstü desteği (GNOME 46 ile denendi)
  gerekir; ilk bağlantıda sistem izin sorar. Desteği olmayan ortamlarda X11 oturumu açın.
- Wayland'da yalnızca o bilgisayarın klavye düzenindeki harfler yazılabilir ve pano
  paylaşımı XWayland ister.
- Android'de uygulama arka plana geçince sistem bağlantıyı kesebilir; dönünce yeniden bağlanır.

## Derleme

Bilgisayarda kendi sisteminiz için:

```bash
cargo build --release
```

Ubuntu/Debian için önce:

```bash
sudo apt install clang libclang-dev pkg-config libxcb1-dev libxrandr-dev libdbus-1-dev libpipewire-0.3-dev libwayland-dev libegl-dev libgbm-dev libxkbcommon-dev
```

Dağıtım paketleri Linux'ta üretilir. Her betiğin başında gerekenler yazar:

| Betik | Çıktı |
|---|---|
| `cargo build --release --target x86_64-pc-windows-gnu` | Windows `.exe` (`gcc-mingw-w64-x86-64` gerekir) |
| `paket/linux/build.sh` | `target/linux/` içinde deb, rpm, AppImage |
| `paket/macos/build.sh` | `target/RivaDesk-macOS.zip`; Mac'te de çalışır |
| `android/build.sh` | `target/apk/RivaDesk.apk`; Android SDK + NDK gerekir |

## Kod haritası

| Dosya | Görev |
|---|---|
| `src/proto.rs` | Mesajlar, çerçeveleme, adres çözümleme |
| `src/crypto.rs` | Parolayla el sıkışma ve şifreli kanal |
| `src/relay.rs` | Buluşma/aktarma sunucusu |
| `aktarici/` | Aynı sunucunun ekran kitaplığı istemeyen tek dosyalık hali (`aktarici/build.sh`) |
| `src/viewer.rs`, `src/clip.rs` | Bağlanan tarafın ağ kısmı, pano |
| `src/desktop/host.rs` | Kontrol edilen taraf |
| `src/desktop/capture.rs`, `input.rs` | Ekran yakalama, fark bulma, JPEG; fare ve klavye |
| `src/desktop/wayland.rs` | Wayland'da portal ile ekran, fare ve klavye |
| `src/desktop/platform.rs` | Uyku engelleme, sistemle başlatma, eksik izinler |
| `src/desktop/gui/` | Arayüz: `theme` bileşenler, `home`, `settings`, `session` |
| `src/android.rs`, `android/` | Telefon uygulamasının Rust köprüsü ve arayüzü |
| `paket/` | macOS ve Linux paketleri |

## Web sitesi

Kaynak `site/` klasöründedir. `python3 site/hazirla.py`, `dagitim/` içindeki dosyalardan sürümü,
boyutları ve SHA-256 özetlerini yazıp yayına hazır siteyi `yayin/` içine koyar. Vercel `vercel.json`
sayesinde bu klasörü olduğu gibi yayımlar; `main` dalına her gönderimde site yenilenir.
