package com.rivadesk.app;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.accessibilityservice.GestureDescription;
import android.accessibilityservice.GestureDescription.StrokeDescription;
import android.accessibilityservice.InputMethod;
import android.annotation.TargetApi;
import android.graphics.Path;
import android.hardware.display.DisplayManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.DisplayMetrics;
import android.view.Display;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.inputmethod.EditorInfo;
import java.util.ArrayDeque;

/**
 * Uzaktan gelen dokunma ve yazıyı uygular. Android bunu yalnızca kullanıcının açtığı erişilebilirlik
 * hizmetine izin verir. Paylaşım ve onaylanmış bir oturum yokken hiçbir şey yapmaz, ekranı okumaz.
 */
public final class Control extends AccessibilityService {
    static volatile Control live;

    private final Handler main = new Handler(Looper.getMainLooper());

    @Override
    protected void onServiceConnected() {
        if (Build.VERSION.SDK_INT >= 33) {
            // Yazının, odaktaki kutuya klavye gibi girilebilmesi için.
            AccessibilityServiceInfo i = getServiceInfo();
            i.flags |= AccessibilityServiceInfo.FLAG_INPUT_METHOD_EDITOR;
            setServiceInfo(i);
        }
        live = this;
        Core.hostTouch(true);
        Runnable r = Share.listener;
        if (r != null) r.run();
    }

    @Override
    public boolean onUnbind(android.content.Intent i) {
        gone();
        return super.onUnbind(i);
    }

    @Override
    public void onDestroy() {
        super.onDestroy();
        gone();
    }

    private void gone() {
        if (live != this) return;
        live = null;
        Core.hostTouch(false);
        Runnable r = Share.listener;
        if (r != null) r.run();
    }

    @Override
    public void onAccessibilityEvent(AccessibilityEvent e) {}

    @Override
    public void onInterrupt() {}

    /** Çekirdekten gelen iş; ana iş parçacığında. */
    void job(char kind, String arg) {
        if (kind == 't') {
            type(true, () -> write(arg));
            return;
        }
        int[] n = new int[2];
        if (!arg.isEmpty()) {
            String[] p = arg.split(" ");
            for (int i = 0; i < p.length && i < 2; i++) n[i] = Integer.parseInt(p[i]);
        }
        switch (kind) {
            case 'm': move(n[0], n[1]); break;
            case 'b': button(n[0], n[1] == 1); break;
            case 's': scroll(n[0], n[1]); break;
            case 'k': type(false, () -> key(n[0], n[1])); break;
            case 'l': if (Build.VERSION.SDK_INT >= 28) performGlobalAction(GLOBAL_ACTION_LOCK_SCREEN); break;
            case 'r': lift(); break;
            default: break;
        }
    }

    // ---- Dokunma ----

    private static final int DOWN = 0, MOVE = 1, UP = 2;
    /** Hareketin bir adımı (ms): bir önceki bitmeden yenisi verilemez. */
    private static final int STEP = 16;

    private static final class Point {
        final int kind, x, y;

        Point(int kind, int x, int y) {
            this.kind = kind;
            this.x = x;
            this.y = y;
        }
    }

    private final ArrayDeque<Point> points = new ArrayDeque<>();
    /** İmlecin yeri, ekran pikseli olarak. */
    private int x, y;
    private boolean pressed;
    /** Ekranda duran parmak ve yeri. */
    private StrokeDescription finger;
    private int fingerX, fingerY;
    private boolean moving;
    private long since;

    @SuppressWarnings("deprecation")
    private DisplayMetrics size() {
        DisplayMetrics m = new DisplayMetrics();
        getSystemService(DisplayManager.class).getDisplay(Display.DEFAULT_DISPLAY).getRealMetrics(m);
        return m;
    }

    private void move(int nx, int ny) {
        DisplayMetrics m = size();
        x = Math.round(nx / 65535f * (m.widthPixels - 1));
        y = Math.round(ny / 65535f * (m.heightPixels - 1));
        if (pressed) touch(MOVE, x, y);
    }

    private void button(int button, boolean down) {
        if (button == 0) {
            endScroll();
            // Basışı ekranı uyandırmaya giden tıklamanın yalnız bırakılması gelir.
            if (!down && !pressed) return;
            pressed = down;
            touch(down ? DOWN : UP, x, y);
        } else if (down) {
            performGlobalAction(button == 1 ? GLOBAL_ACTION_BACK : GLOBAL_ACTION_HOME);
        }
    }

    /** Basılı kalan parmağı kaldırır. */
    void lift() {
        endScroll();
        if (pressed) touch(UP, x, y);
        pressed = false;
    }

    private void touch(int kind, int x, int y) {
        // Yetişemeyen hareketlerin yalnızca sonuncusu uygulanır.
        if (kind == MOVE && !points.isEmpty() && points.peekLast().kind == MOVE) points.pollLast();
        points.add(new Point(kind, x, y));
        pump();
    }

    private void pump() {
        // Yanıtı gelmeyen hareket dokunmayı sonsuza dek kilitlemesin.
        if (moving && SystemClock.uptimeMillis() - since > 1000) {
            moving = false;
            finger = null;
        }
        while (!moving && !points.isEmpty()) {
            Point p = points.poll();
            Path path = new Path();
            StrokeDescription next;
            if (p.kind == DOWN) {
                if (finger != null) {
                    points.addFirst(p);
                    p = new Point(UP, fingerX, fingerY);
                } else {
                    path.moveTo(p.x, p.y);
                }
            }
            if (p.kind != DOWN) {
                // Kullanıcı ekrana dokununca Android hareketimizi iptal eder; gerisi atlanır.
                if (finger == null) continue;
                boolean same = p.x == fingerX && p.y == fingerY;
                if (same && p.kind == MOVE) continue;
                path.moveTo(fingerX, fingerY);
                if (!same) path.lineTo(p.x, p.y);
                next = finger.continueStroke(path, 0, same ? 1 : STEP, p.kind == MOVE);
            } else {
                next = new StrokeDescription(path, 0, 1, true);
            }
            fingerX = p.x;
            fingerY = p.y;
            finger = p.kind == UP ? null : next;
            since = SystemClock.uptimeMillis();
            moving = dispatchGesture(new GestureDescription.Builder().addStroke(next).build(), new GestureResultCallback() {
                @Override
                public void onCompleted(GestureDescription g) {
                    moving = false;
                    pump();
                }

                @Override
                public void onCancelled(GestureDescription g) {
                    moving = false;
                    finger = null;
                    pump();
                }
            }, main);
            if (!moving) finger = null;
        }
    }

    // ---- Tekerlek ----

    private boolean scrolling;
    private int scrollX, scrollY;
    private final Runnable stopScroll = this::endScroll;

    /** Tekerlek, imlecin yerine konup sürüklenen bir parmak olur; durunca parmak kalkar. */
    private void scroll(int dx, int dy) {
        if (pressed) return;
        main.removeCallbacks(stopScroll);
        DisplayMetrics m = size();
        int step = Math.min(m.widthPixels, m.heightPixels) / 8;
        dx = Math.max(-4, Math.min(4, dx)) * step;
        dy = Math.max(-4, Math.min(4, dy)) * step;
        int nx = scrollX - dx, ny = scrollY - dy;
        boolean out = nx < m.widthPixels / 20 || nx > m.widthPixels * 19 / 20 || ny < m.heightPixels / 12 || ny > m.heightPixels * 11 / 12;
        if (scrolling && out) endScroll();
        if (!scrolling) {
            // Kenardan başlayan sürükleme sistem hareketi sayılır: içeride ve gidilecek yöne yer bırakarak başla.
            scrollX = room(x, -dx, m.widthPixels / 12, m.widthPixels * 11 / 12);
            scrollY = room(y, -dy, m.heightPixels / 8, m.heightPixels * 7 / 8);
            touch(DOWN, scrollX, scrollY);
            scrolling = true;
        }
        scrollX -= dx;
        scrollY -= dy;
        touch(MOVE, scrollX, scrollY);
        main.postDelayed(stopScroll, 150);
    }

    private static int room(int at, int go, int lo, int hi) {
        return Math.max(lo + Math.max(0, -go), Math.min(hi - Math.max(0, go), at));
    }

    private void endScroll() {
        main.removeCallbacks(stopScroll);
        if (scrolling) touch(UP, scrollX, scrollY);
        scrolling = false;
    }

    // ---- Klavye ----

    private static final class Stroke {
        final boolean text;
        final Runnable run;

        Stroke(boolean text, Runnable run) {
            this.text = text;
            this.run = run;
        }
    }

    private final ArrayDeque<Stroke> strokes = new ArrayDeque<>();
    /** Gönderilen son özel tuşun uygulamada işlenmiş olacağı an. */
    private long settled;
    private final Runnable next = this::next;

    /** Uygulama özel tuşu yazıdan geç işler: tuştan sonraki yazı kısa süre bekler ki sıra bozulmasın. */
    private void type(boolean text, Runnable run) {
        strokes.add(new Stroke(text, run));
        if (strokes.size() == 1) next();
    }

    private void next() {
        while (!strokes.isEmpty()) {
            long wait = strokes.peek().text ? settled - SystemClock.uptimeMillis() : 0;
            if (wait > 0) {
                main.postDelayed(next, wait);
                return;
            }
            strokes.peek().run.run();
            strokes.poll();
        }
    }

    private void key(int code, int mods) {
        boolean ctrl = (mods & Core.CTRL) != 0, alt = (mods & Core.ALT) != 0, shift = (mods & Core.SHIFT) != 0;
        if (code == Core.ESC && !ctrl) {
            performGlobalAction(GLOBAL_ACTION_BACK);
        } else if (code == Core.META) {
            performGlobalAction(shift ? GLOBAL_ACTION_NOTIFICATIONS : GLOBAL_ACTION_HOME);
        } else if (code == Core.TAB && alt) {
            performGlobalAction(GLOBAL_ACTION_RECENTS);
        } else if (code > 0 && ctrl) {
            shortcut(Character.toLowerCase(code), shift);
        } else if (code > 0) {
            write(new String(Character.toChars(code)));
        } else if (Build.VERSION.SDK_INT < 33 || !typed(code, mods)) {
            edit(code, shift);
        }
    }

    @TargetApi(33)
    private InputMethod.AccessibilityInputConnection line() {
        if (Build.VERSION.SDK_INT < 33) return null;
        InputMethod m = getInputMethod();
        return m == null || !m.getCurrentInputStarted() ? null : m.getCurrentInputConnection();
    }

    private void write(String text) {
        if (Build.VERSION.SDK_INT >= 33) {
            InputMethod.AccessibilityInputConnection c = line();
            if (c != null) {
                c.commitText(text, 1, null);
                return;
            }
        }
        AccessibilityNodeInfo n = field();
        if (n != null) replace(n, value(n), cursor(n, true), cursor(n, false), text);
    }

    /** Android 13+: özel tuşu gerçek klavye gibi gönderir. */
    @TargetApi(33)
    private boolean typed(int code, int mods) {
        InputMethod.AccessibilityInputConnection c = line();
        if (c == null) return false;
        EditorInfo e = getInputMethod().getCurrentInputEditorInfo();
        int action = e == null ? 0 : e.imeOptions & EditorInfo.IME_MASK_ACTION;
        if (code == Core.ENTER && action != EditorInfo.IME_ACTION_NONE && action != EditorInfo.IME_ACTION_UNSPECIFIED
                && (e.imeOptions & EditorInfo.IME_FLAG_NO_ENTER_ACTION) == 0) {
            c.performEditorAction(action);
            return true;
        }
        int k = android(code);
        if (k == 0) return true;
        int meta = ((mods & Core.CTRL) != 0 ? KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON : 0)
                | ((mods & Core.SHIFT) != 0 ? KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON : 0);
        long now = SystemClock.uptimeMillis();
        for (int a : new int[] {KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            c.sendKeyEvent(new KeyEvent(now, now, a, k, 0, meta, KeyCharacterMap.VIRTUAL_KEYBOARD, 0,
                    KeyEvent.FLAG_SOFT_KEYBOARD | KeyEvent.FLAG_KEEP_TOUCH_MODE));
        }
        settled = now + 50;
        return true;
    }

    private static int android(int code) {
        switch (code) {
            case Core.ENTER: return KeyEvent.KEYCODE_ENTER;
            case Core.TAB: return KeyEvent.KEYCODE_TAB;
            case Core.BACKSPACE: return KeyEvent.KEYCODE_DEL;
            case Core.DELETE: return KeyEvent.KEYCODE_FORWARD_DEL;
            case Core.HOME: return KeyEvent.KEYCODE_MOVE_HOME;
            case Core.END: return KeyEvent.KEYCODE_MOVE_END;
            case Core.PAGE_UP: return KeyEvent.KEYCODE_PAGE_UP;
            case Core.PAGE_DOWN: return KeyEvent.KEYCODE_PAGE_DOWN;
            case Core.ARROW_LEFT: return KeyEvent.KEYCODE_DPAD_LEFT;
            case Core.ARROW_RIGHT: return KeyEvent.KEYCODE_DPAD_RIGHT;
            case Core.ARROW_UP: return KeyEvent.KEYCODE_DPAD_UP;
            case Core.ARROW_DOWN: return KeyEvent.KEYCODE_DPAD_DOWN;
            default: return 0;
        }
    }

    private void shortcut(int c, boolean shift) {
        AccessibilityNodeInfo n = field();
        // Android, arkadaki uygulamaya panoyu okutmaz: seçili metin buradan alınıp gönderilir.
        if ((c == 'c' || c == 'x') && n != null && !n.isPassword()) {
            int a = cursor(n, true), b = cursor(n, false);
            if (b > a) Core.hostCopied(value(n).substring(a, b));
        }
        int menu = c == 'a' ? android.R.id.selectAll : c == 'c' ? android.R.id.copy : c == 'x' ? android.R.id.cut
                : c == 'v' ? android.R.id.paste : c == 'z' ? (shift ? android.R.id.redo : android.R.id.undo)
                : c == 'y' ? android.R.id.redo : 0;
        if (menu == 0) return;
        if (Build.VERSION.SDK_INT >= 33) {
            InputMethod.AccessibilityInputConnection line = line();
            if (line != null) {
                line.performContextMenuAction(menu);
                return;
            }
        }
        if (n == null) return;
        if (c == 'a') select(n, 0, value(n).length());
        else if (c == 'c') n.performAction(AccessibilityNodeInfo.ACTION_COPY);
        else if (c == 'x') n.performAction(AccessibilityNodeInfo.ACTION_CUT);
        else if (c == 'v') n.performAction(AccessibilityNodeInfo.ACTION_PASTE);
    }

    // ---- Android 12 ve öncesi: odaktaki kutunun metni değiştirilir ----

    /** Parola kutusunun içeriği okunamaz; buradan yazılanlar akılda tutulur. */
    private AccessibilityNodeInfo secretField;
    private String secret = "";

    private AccessibilityNodeInfo field() {
        AccessibilityNodeInfo n = findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
        if (n == null) return null;
        n.refresh();
        return n.isEditable() ? n : null;
    }

    private String value(AccessibilityNodeInfo n) {
        if (n.isPassword()) return n.equals(secretField) ? secret : "";
        return n.getText() == null || n.isShowingHintText() ? "" : n.getText().toString();
    }

    private int cursor(AccessibilityNodeInfo n, boolean start) {
        int a = n.getTextSelectionStart(), b = n.getTextSelectionEnd(), len = value(n).length();
        if (a < 0 || b < 0 || a > len || b > len) return len;
        return start ? Math.min(a, b) : Math.max(a, b);
    }

    private void replace(AccessibilityNodeInfo n, String old, int a, int b, String text) {
        String now = old.substring(0, a) + text + old.substring(b);
        Bundle v = new Bundle();
        v.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, now);
        if (!n.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, v)) return;
        if (n.isPassword()) {
            secretField = n;
            secret = now;
        }
        select(n, a + text.length(), a + text.length());
    }

    private static void select(AccessibilityNodeInfo n, int a, int b) {
        Bundle v = new Bundle();
        v.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, a);
        v.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, b);
        n.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, v);
    }

    private void edit(int code, boolean shift) {
        AccessibilityNodeInfo n = field();
        if (n == null) return;
        String t = value(n);
        int a = cursor(n, true), b = cursor(n, false);
        int left = a > 0 ? t.offsetByCodePoints(a, -1) : 0, right = b < t.length() ? t.offsetByCodePoints(b, 1) : b;
        switch (code) {
            case Core.ENTER:
                if (n.isMultiLine()) replace(n, t, a, b, "\n");
                else if (Build.VERSION.SDK_INT >= 30)
                    n.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.getId());
                break;
            case Core.BACKSPACE: replace(n, t, a == b ? left : a, b, ""); break;
            case Core.DELETE: replace(n, t, a, a == b ? right : b, ""); break;
            case Core.ARROW_LEFT: select(n, a == b || shift ? left : a, shift ? b : a == b ? left : a); break;
            case Core.ARROW_RIGHT: select(n, shift ? a : a == b ? right : b, a == b || shift ? right : b); break;
            case Core.HOME: select(n, 0, shift ? b : 0); break;
            case Core.END: select(n, shift ? a : t.length(), t.length()); break;
            default: break;
        }
    }
}
