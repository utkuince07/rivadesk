package com.rivadesk.app;

import android.graphics.Bitmap;

/** Rust çekirdeği (src/android.rs). Oturum çağrıları kapanmış bir kimlikle zararsızdır. */
final class Core {
    static {
        System.loadLibrary("rivadesk");
    }

    static final int LEFT = 0, RIGHT = 1, MIDDLE = 2;
    /** Karşı bilgisayar Mac ise CTRL, Cmd olarak uygulanır. */
    static final int CTRL = 1, ALT = 2, SHIFT = 4;
    static final int ENTER = -1, TAB = -2, BACKSPACE = -3, ESC = -4, INSERT = -5, DELETE = -6, HOME = -7,
            END = -8, PAGE_UP = -9, PAGE_DOWN = -10, ARROW_LEFT = -11, ARROW_RIGHT = -12, ARROW_UP = -13,
            ARROW_DOWN = -14, META = -15, F0 = -100;

    /** Düzenlenmiş adres ya da '!' ile başlayan hata. */
    static native String check(String address);
    /** Oturum başlatmadan önce, uygulama bağlamıyla çağrılır; yinelenmesi zararsızdır. */
    static native void init(android.content.Context app);
    static native long start(String address, String password, String relay, String name, String downloads);
    static native void stop(long id);
    /** Çizilecek ya da gösterilecek bir şey olana kadar bekler; oturum kapandıysa false. */
    static native boolean await(long id);
    /** Gelen kareleri `draw` için hazırlar; durum değiştiyse JSON, değişmediyse null. */
    static native String poll(long id);
    static native long draw(long id, Bitmap bitmap);
    static native void move(long id, int x, int y);
    static native void button(long id, int button, boolean down, int mods);
    static native void scroll(long id, int dx, int dy);
    static native void key(long id, int code, int mods);
    static native void text(long id, String text);
    static native void quality(long id, int quality);
    static native void monitor(long id, int index);
    static native void file(long id, String path);
    static native void clipboard(String text);
    // Bundan sonrakiler karşı taraf 0.7 ve sonrasıysa etkilidir.
    static native void limit(long id, int pixels);
    static native void sound(long id, boolean on);
    /** Saniyede en çok kaç kare gelsin; 0: sınırsız. */
    static native void rate(long id, int fps);
    /** Bekleyen sesi `out`a yazar (48 kHz, çift kanal), örnek sayısını döner. Ses yoksa yarım saniye bekler. */
    static native int pcm(long id, short[] out);
    static native void chat(long id, String text);
    static final int LOCK = 0, RESTART = 1, SHUT_DOWN = 2;
    static native void power(long id, int what);
    static native void list(long id, String path);
    static native void get(long id, String path);
    static native void cancel(long id);

    // ---- Bu telefonun paylaşılması (src/android/share.rs); kullanan: Share ve Control ----

    /** `storage`: gelen dosyalar `downloads`a kalıcı yazılabiliyor ve klasörler gösterilebiliyor. */
    static native void hostStart(String dir, String downloads, String name, String relay, boolean storage);
    static native void hostStop();
    /** En çok `ms` bekler; sıradaki iş (ilk harfi türü) ya da null. */
    static native String hostNext(int ms);
    /** Paylaşımın durumu (JSON); kapalıysa null. */
    static native String hostState();
    /** Son verilen kare alındıysa true; alınmadan yenisini vermek boşunadır. */
    static native boolean hostReady();
    static native void hostFrame(java.nio.ByteBuffer rgba, int w, int h, int stride);
    /** 48 kHz çift kanal; `n` eksiyse ses alınamadı. */
    static native void hostSound(short[] pcm, int n);
    static native void hostCopied(String text);
    static native void hostTouch(boolean on);
    static native void hostAnswer(boolean yes);
    static native void hostKick();
    /** Parolayı yeniler. */
    static native void hostPassword();
    static native void hostSay(String text);

    /** Bekler. Yeni sürüm bilgisi (JSON), yoksa boş, hata olursa '!' ile başlayan metin. */
    static native String update();
    /** Bekler. Başarılıysa boş, değilse hata. */
    static native String fetch(String pack, String to);

    private Core() {}
}
