<p align="center">
  <a href="https://rivadesk.vercel.app/"><img src="docs/resim/kapak.webp" alt="Riva Desk: dizüstü bilgisayarda ve telefonda uzak masaüstü"></a>
</p>

<p align="center">
  <a href="https://rivadesk.vercel.app/indir/RivaDesk-Windows.zip"><img src="docs/resim/indir-windows.png" width="180" alt="Windows için indir"></a>
  <a href="https://rivadesk.vercel.app/indir/RivaDesk.apk"><img src="docs/resim/indir-android.png" width="180" alt="Android için indir"></a>
  <a href="https://rivadesk.vercel.app/indir/RivaDesk-macOS.zip"><img src="docs/resim/indir-macos.png" width="180" alt="macOS için indir"></a>
  <a href="https://rivadesk.vercel.app/indir/RivaDesk-Linux.AppImage"><img src="docs/resim/indir-linux.png" width="180" alt="Linux için indir"></a>
</p>

<p align="center">
  <a href="https://rivadesk.vercel.app/">Web sitesi</a> ·
  <a href="https://rivadesk.vercel.app/yardim.html">Yardım</a> ·
  <a href="#kurulum">Kurulum</a> ·
  <a href="docs/gelistirme.md">Geliştirme</a>
</p>

# Riva Desk

Rust ile yazılmış uzak masaüstü programı. Bilgisayarlarda aynı program hem yardım alan hem yardım
eden tarafta çalışır. Android uygulaması da iki yönlüdür: telefondan bilgisayara, bilgisayardan ya da
başka bir telefondan bu telefona bağlanılır. Üyelik ve süre sınırı yok.

## Nasıl çalışır?

<img align="right" width="300" src="docs/resim/onay.webp" alt="Bağlantı isteği: her izin ayrı ayrı kapatılabilir">

1. İki cihazda da Riva Desk'i açın.
2. Karşı tarafın 9 haneli kimliğini ve parolasını yazıp **Bağlan**'a basın.
3. Karşı taraf isteği kabul edince ekranı açılır.

Kabul eden kişi fare, pano, dosya, ses ve kapatma izinlerini ayrı ayrı kapatabilir. Biri bağlıyken
ekranda sürekli bir uyarı şeridi durur.

Kendi bilgisayarınıza sabit parola koyarsanız, başında kimse yokken de bağlanabilirsiniz.

<br clear="both">

## Özellikler

![Oturum penceresi ve çözünürlük menüsü](docs/resim/cozunurluk.webp)

| | |
|---|---|
| **Çözünürlük** | 480p, 720p, 1080p, 1440p ya da özgün |
| **Akıcı görüntü** | Saniyede 60 kareye kadar VP9 video; hız hattınıza göre ayarlanır, ekran durunca görüntü keskinleşir |
| **Az pil** | Duran ekran yeniden kopyalanmaz ve gönderilmez; istenirse kare hızı 30 ile sınırlanır, Android'de pil tasarrufu açıkken bu kendiliğinden olur |
| **Dosyalar** | Karşı bilgisayarın klasörlerinde gezinme, iki yönlü dosya ve klasör aktarımı |
| **Ses** | Windows ve Linux bilgisayarda çalan sesi duyma |
| **Sohbet ve kayıt** | Oturum içinde yazışma; bilgisayarda oturumu WebM videoya kaydetme |
| **Uzaktan güç** | Kilitleme, yeniden başlatma, kapatma ve aynı ağdaki bilgisayarı uyandırma |
| **Güncelleme** | Yeni sürümü bildirir; siz isteyince indirir, SHA-256 ile doğrular ve kurar |
| **Kesintide geri dönme** | İnternet koparsa 15 dakika içinde yeniden onay istemeden bağlanır |
| **Diğer** | Ortak metin panosu, çoklu monitör, tam ekran, yalnızca izleme, koyu ve açık tema |

### Bilgisayarlarınız bir arada

![Ana ekran: kimlik, izinler ve kayıtlı bilgisayarlar](docs/resim/ana-ekran.webp)

### Telefondan yönetin

![Android uygulaması: uzak ekran, klavye ve bağlantı ekranı](docs/resim/telefon.webp)

## Kurulum

| Sistem | Dosya | En düşük sürüm |
|---|---|---|
| Windows | [`RivaDesk-Windows.zip`](https://rivadesk.vercel.app/indir/RivaDesk-Windows.zip) (kurulumsuz) | Windows 10, 64 bit |
| macOS (deneme) | [`RivaDesk-macOS.zip`](https://rivadesk.vercel.app/indir/RivaDesk-macOS.zip) (Intel ve Apple Silicon) | 12.3 |
| Linux | [`RivaDesk-Linux.AppImage`](https://rivadesk.vercel.app/indir/RivaDesk-Linux.AppImage) (bütün dağıtımlar için tek dosya) | glibc 2.35 (Ubuntu 22.04, Debian 12, Fedora 36), PipeWire, 64 bit |
| Android | [`RivaDesk.apk`](https://rivadesk.vercel.app/indir/RivaDesk.apk) | 8.0 |

- **Windows:** Zip'i açıp `RivaDesk.exe` dosyasını çalıştırın. İmzalı olmadığı için SmartScreen ilk açılışta uyarabilir: "Ek bilgi" >
  "Yine de çalıştır".
- **macOS:** Zip'i açıp uygulamayı Uygulamalar klasörüne taşıyın. Apple imzası olmadığından ilk
  açılış engellenir: Sistem Ayarları > Gizlilik ve Güvenlik > "Yine de Aç". Ekranı paylaşmak için
  aynı yerden Ekran Kaydı ve Erişilebilirlik iznini verin, sonra programı yeniden açın.
  Yeni sürüme geçince bu izinler yeniden istenir.
- **Windows, isteğe bağlı kurulum:** Ayarlar > "Yönetici pencereleri ve kilit ekranı" > Kur. Program
  Program Files'a yerleşir ve bir Windows hizmeti eklenir; böylece bağlanan kişi yönetici onayı
  pencerelerini, yönetici olarak açılan programları ve kilit ekranını da görüp kullanır. Bir kez
  yönetici onayı ister. Aynı yerden ya da Windows'un uygulama listesinden kaldırılır.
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

**Telefona bağlanmak için** telefonda **Bu telefon** sekmesinden "Uzaktan dokunma"yı açın, **Paylaşımı
başlat**'a basın, sonra oradaki adresi ve parolayı bilgisayarda yazın. Fare parmak yerine geçer, sağ tık
geri gider, tekerlek kaydırır. [Adım adım](https://rivadesk.vercel.app/yardim.html#telefon)

**Penceresiz paylaşım** (parolayı bilen, sorulmadan bağlanır):

```bash
RIVADESK_PASSWORD='uzun-bir-parola' rivadesk host
```

Tam ekrandan çıkış: Shift + F11. Gelen dosyalar İndirilenler klasörüne kaydedilir.

## Güvenlik

Bağlantılar uçtan uca şifrelidir: SPAKE2 ile el sıkışma, ChaCha20-Poly1305 ile şifreleme.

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
- Windows'a kurulunca eklenen hizmet ağa açılmaz; yalnızca kurulu programın aynı oturumdaki
  kopyasına ekran ve girdi sağlar. O program sizin hesabınızla çalıştığı için, hesabınızda çalışan
  zararlı bir yazılım onu ele geçirirse yönetici onayı pencerelerine de tıklayabilir. Bu bilgisayara
  uzaktan yönetici işi yaptırmayacaksanız kurmayın.
- Telefonda dokunma, kullanıcının açtığı bir erişilebilirlik hizmetiyle uygulanır. Hizmet, kabul
  edilmiş bir oturum yokken hiçbir şey yapmaz. Telefonda onaysız bağlanma seçeneği yoktur.
- Sabit parola, ayar dosyasında düz metin durur (Unix'te yalnızca sahibi okuyabilir).

## Sınırlar

- Uzaktan yazdırma, ekran karartma ve ekran üzerine çizim yok. macOS kendi sesini paylaşamaz.
- Yeni özellikler iki tarafta da 0.7 ister; 0.6 ile bağlantı onlarsız çalışmaya devam eder.
- Video işlemcide kodlanır. 4 çekirdek 2,1 GHz'de 1080p 60 kareye ulaşır, 1440p
  40-50 karede kalır; 4K ekranda ve eski işlemcilerde kare hızı daha düşük olur.
- macOS'ta ekran eski ve yavaş yoldan yakalanır, 60 kareye ulaşması beklenmez.
- Windows'ta yönetici onayı (UAC), yönetici pencereleri ve kilit ekranı yalnızca Riva Desk
  kuruluysa kontrol edilir (bkz. [Kurulum](#kurulum)). Bilgisayar açıldıktan sonra ilk kez oturum
  açma ekranı kapsam dışıdır, Ctrl+Alt+Del gönderilemez. Kilit ekranı gerçek Windows'ta
  denendi, yönetici onayı penceresi yalnızca Wine ile.
- macOS sürümü Linux'ta çapraz derlendi, gerçek bir Mac'te henüz denenmedi.
- Wayland'da paylaşım için masaüstü ortamının uzak masaüstü desteği (GNOME 46 ile denendi)
  gerekir; ilk bağlantıda sistem izin sorar. Desteği olmayan ortamlarda X11 oturumu açın.
- Wayland'da yalnızca o bilgisayarın klavye düzenindeki harfler yazılabilir ve pano
  paylaşımı XWayland ister.
- Telefona bağlanmak için paylaşımı telefonda birinin başlatması gerekir; Android ekran iznini her
  seferinde yeniden sorar. Yeni sürümlerde ekran kilitlenince paylaşım biter. Banka uygulamaları ve
  parola alanları gibi korumalı ekranlar karşıda siyah görünür.
- Telefonda kopyalanan metin karşıya yalnızca Ctrl+C ile gider. Telefonun sesi Android 10 ister ve
  bazı uygulamalar seslerini paylaştırmaz.
- Android'de uygulama arka plana geçince sistem bağlantıyı kesebilir; dönünce yeniden bağlanır.

## Geliştirme

Derleme adımları, kod haritası ve sitenin yayımlanması: [docs/gelistirme.md](docs/gelistirme.md)
