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
    static native long start(String address, String password, String relay, String name);
    static native void stop(long id);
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

    private Core() {}
}
