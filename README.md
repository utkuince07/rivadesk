# Riva Desk

Rust ile yazılmış uzak masaüstü. Bilgisayarlarda (Windows, macOS, Linux) aynı program hem
yardım alan hem yardım eden tarafta çalışır. Android uygulaması bu bilgisayarlara bağlanıp
onları yönetir; telefonun kendi ekranını paylaşmaz.

| Sistem | Dosya | En düşük sürüm |
|---|---|---|
| Windows | `RivaDesk.exe` (kurulumsuz) | Windows 10, 64 bit |
| macOS | `RivaDesk-macOS.zip` (Intel + Apple Silicon) | 12.3 |
| Linux | `RivaDesk-Linux.AppImage` (bütün dağıtımlar için tek dosya) | glibc 2.35 (Ubuntu 22.04, Debian 12, Fedora 36), PipeWire |
| Android | `RivaDesk.apk` | 8.0 |

- 9 haneli kimlikle internet üzerinden veya aynı ağda IP ile bağlantı
- Uçtan uca şifreleme: SPAKE2 + ChaCha20-Poly1305; aktarıcı içeriği göremez
- Bağlantı onayı, her özellik için ayrı izin, izlenirken sürekli görünen uyarı şeridi
- Saniyede 60 kareye kadar VP9 video; bit hızı hatta kendiliğinden uyar. Yalnızca değişen
  bölgeler çizilir, ekran durunca görüntü keskinleşir
- Çözünürlük seçimi: 480p, 720p, 1080p, 1440p ya da özgün
- Dosya yöneticisi: iki yönlü dosya ve klasör aktarımı, sürükle bırak
- Karşı bilgisayarın sesi (Windows, Linux), yazılı sohbet, oturumu videoya kaydetme (WebM)
- Kilitleme, yeniden başlatma, kapatma, ağdan uyandırma, yalnızca izleme
- İki yönlü metin panosu, çoklu monitör, tam ekran, saatin yanındaki simge
- Uygulama içi güncelleme: yeni sürümü bildirir, istenince SHA-256 ile doğrulayıp kurar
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
- **Linux:** `chmod +x RivaDesk-Linux.AppImage && ./RivaDesk-Linux.AppImage`. İlk açılışta uygulama
  menüsüne eklenir. Eski deb/rpm paketini önce kaldırın.
- **Android:** APK'yı açın, tarayıcıya ya da dosya yöneticisine "bilinmeyen uygulama yükleme"
  izni verin.

UzakMasa adlı eski sürümün ayarları ve bilgisayar listesi ilk açılışta kendiliğinden taşınır.

## Kullanım

**Aynı ağda:** İki bilgisayarda da programı açın. Karşı tarafın "Yerel ağ adresi" ve
parolasını yazıp Bağlan'a basın, karşı taraf isteği kabul etsin. Güvenlik duvarında
TCP 7420 açık olmalı.

**İnternet üzerinden:** Karşı tarafın ana ekranındaki 9 haneli kimliği ve parolasını yazın.
Ayar gerekmez. Cihazlar olabiliyorsa doğrudan bağlanır, olmuyorsa trafik iroh'un ortak
aktarıcılarından şifreli geçer.

**Kendi aktarıcınız (isteğe bağlı):** Ortak aktarıcıların hızı sınırlıdır ve kesintisizlik
sözü yoktur. Kendi Linux sunucunuza kurmak için TCP 7419'u açıp şunu çalıştırın, sonra adresini
bütün cihazlarda Ayarlar > Aktarıcı sunucu alanına yazın:

```bash
curl -fsSL https://rivadesk.vercel.app/kur.sh | sudo bash
```

Elle çalıştırmak için `rivadesk relay` de aynı işi görür.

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
- Aktarıcı (ortak ya da kendinizin) hangi cihazların bağlandığını ve trafik miktarını görür,
  içeriği göremez. Kimliğinizi bilen biri, bağlantı denerken IP adresinizi öğrenebilir.
- Riva Desk ağındaki kimlikler `api/kimlik.mjs` içinde `KIMLIK_ANAHTARI` ortam değişkeninden
  hesaplanır, hiçbir kayıt tutulmaz. Bu değer sızarsa kimlikler taklit edilebilir, ama parola
  bilinmeden oturum açılamaz ve okunamaz.
- Kendi aktarıcınıza giden kayıt anahtarı şifresizdir: ağı dinleyen biri kimliğinizi
  üstlenebilir ama parolayı bilmeden bağlantıyı okuyamaz.
- Bilgisayar kartlarındaki son görüntüler ayar klasöründe, yalnızca bağlanan bilgisayarda
  saklanır; Ayarlar'dan kapatınca silinir.
- Sabit parola, ayar dosyasında düz metin durur (Unix'te yalnızca sahibi okuyabilir).

## Sınırlar

- Uzaktan yazdırma, ekran karartma ve ekran üzerine çizim yok. macOS kendi sesini paylaşamaz.
- Yeni özellikler iki tarafta da 0.7 ister; 0.6 ile bağlantı onlarsız çalışmaya devam eder.
- Video işlemcide kodlanır. 60 kare 1080p için ölçüldü (4 çekirdek 2,1 GHz'de kare başına
  yaklaşık 12 ms); 4K ekranda ve eski işlemcilerde kare hızı daha düşük olur.
- macOS'ta ekran eski ve yavaş yoldan yakalanır, 60 kareye ulaşması beklenmez.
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
| `src/desktop/host.rs` | Kontrol edilen taraf |
| `src/desktop/capture.rs`, `input.rs` | Ekran yakalama, fark bulma, kodlama kararı; fare ve klavye |
| `src/desktop/dxgi.rs`, `x11.rs` | Windows ve X11'de hızlı ekran yakalama |
| `src/desktop/pace.rs` | Bit hızını ve kare akışını hatta uydurma |
| `src/update.rs` | Güncelleme denetimi, indirme, doğrulama ve yerine koyma |
| `src/files.rs`, `src/sound.rs` | Dosya aktarımı ve klasör listesi; ses yakalama, kodlama, çalma |
| `src/desktop/record.rs` | Oturumu WebM olarak kaydetme |
| `src/video/` | VP9 kodlama ve çözme (libvpx) |
| `src/desktop/wayland.rs` | Wayland'da portal ile ekran, fare ve klavye |
| `src/desktop/platform.rs` | Uyku engelleme, sistemle başlatma, eksik izinler |
| `src/desktop/gui/` | Arayüz: `theme` bileşenler, `home`, `settings`, `session` |
| `src/android.rs`, `android/` | Telefon uygulamasının Rust köprüsü ve arayüzü |
| `paket/` | macOS ve Linux paketleri |

## Web sitesi

Kaynak `site/` klasöründedir. Yeni sürümün notları önce `site/surumler.json` başına eklenir;
kurulu uygulamalar güncellemeyi yayımlanan `surum.json` dosyasından öğrenir. `python3 site/hazirla.py`, `dagitim/` içindeki dosyalardan sürümü,
boyutları ve SHA-256 özetlerini yazıp yayına hazır siteyi `yayin/` içine koyar. Vercel `vercel.json`
sayesinde bu klasörü olduğu gibi yayımlar; `main` dalına her gönderimde site yenilenir.
