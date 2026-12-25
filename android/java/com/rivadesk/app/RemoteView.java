package com.rivadesk.app;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.HapticFeedbackConstants;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/**
 * Uzak ekranı çizer; dokunma ve klavyeyi karşı tarafa iletir.
 *
 * Yüzey kipi: tek parmak imleci kaydırır, dokunma imlecin yerine tıklar.
 * Doğrudan kip: dokunulan yere tıklanır, tek parmak görüntüyü kaydırır.
 * İkisinde de: uzun basma ve iki parmakla dokunma sağ tık, iki parmak kaydırma, kıstırma yakınlaştırma,
 * dokunup hemen basılı sürükleme sol tuşla sürükleme.
 * Karşısı telefonsa: parmak olduğu gibi oraya geçer, iki parmak yine buradaki görüntüyü yakınlaştırır.
 */
final class RemoteView extends View {
    interface Keys {
        /** Araç çubuğunda basılı bırakılmış Ctrl/Alt/Shift; okununca sıfırlanır. */
        int takeMods();
    }

    private static final float MAX_ZOOM = 8;
    long session;
    boolean direct;
    /** Karşı taraf telefon mu? */
    boolean phone;
    Keys keys;
    private Bitmap screen;
    private final Matrix matrix = new Matrix();
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG), edge = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path arrow = new Path();
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final int slop = ViewConfiguration.get(getContext()).getScaledTouchSlop();
    private final float density = getResources().getDisplayMetrics().density;

    /** 1 = ekranın tamamı sığar. */
    private float zoom = 1;
    /** Görünümün ortasına denk gelen uzak piksel. */
    private float cx, cy;
    /** İmleç, uzak piksel olarak. */
    private float px, py;

    RemoteView(Context c) {
        super(c);
        setFocusable(true);
        setFocusableInTouchMode(true);
        setDefaultFocusHighlightEnabled(false);
        setBackgroundColor(Color.BLACK);
        setContentDescription("Uzak ekran");
        float d = density;
        arrow.moveTo(0, 0);
        arrow.lineTo(0, 17 * d);
        arrow.lineTo(4 * d, 13.200f * d);
        arrow.lineTo(6.800f * d, 19 * d);
        arrow.lineTo(9.400f * d, 17.800f * d);
        arrow.lineTo(6.700f * d, 12.200f * d);
        arrow.lineTo(12 * d, 12 * d);
        arrow.close();
        fill.setColor(Color.WHITE);
        edge.setColor(Color.BLACK);
        edge.setStyle(Paint.Style.STROKE);
        edge.setStrokeWidth(1.200f * d);
        edge.setStrokeJoin(Paint.Join.ROUND);
    }

    Bitmap screen() {
        return screen;
    }

    /** Yeni kareleri işler; ekran boyu değiştiyse bitmap'i yeniler. */
    void frame() {
        long r = Core.draw(session, screen);
        while (r > 1) {
            int w = (int) (r >>> 32), h = (int) r;
            screen = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
            screen.eraseColor(Color.BLACK);
            zoom = 1;
            px = cx = w / 2f;
            py = cy = h / 2f;
            r = Core.draw(session, screen);
            invalidate();
        }
        if (r == 1) invalidate();
    }

    // ---- Çizim ----

    private float scale() {
        return Math.min(getWidth() / (float) screen.getWidth(), getHeight() / (float) screen.getHeight()) * zoom;
    }

    /** Görüntü görünümden büyükse kenarda boşluk bırakmaz, küçükse ortalar. */
    private static float clampCenter(float c, float view, float image) {
        return view >= image ? image / 2 : Math.max(view / 2, Math.min(image - view / 2, c));
    }

    private void place() {
        float s = scale();
        cx = clampCenter(cx, getWidth() / s, screen.getWidth());
        cy = clampCenter(cy, getHeight() / s, screen.getHeight());
        matrix.setScale(s, s);
        matrix.postTranslate(getWidth() / 2f - cx * s, getHeight() / 2f - cy * s);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (screen == null || getWidth() == 0 || getHeight() == 0) return;
        place();
        // Büyütülmüş pikseller net, küçültülmüşler yumuşak görünsün.
        paint.setFilterBitmap(scale() < 3);
        canvas.drawBitmap(screen, matrix, paint);
        if (phone) return;
        float[] p = {px, py};
        matrix.mapPoints(p);
        canvas.save();
        canvas.translate(p[0], p[1]);
        canvas.drawPath(arrow, fill);
        canvas.drawPath(arrow, edge);
        canvas.restore();
    }

    // ---- İmleç ----

    private void pointer(float x, float y) {
        px = Math.max(0, Math.min(screen.getWidth() - 1, x));
        py = Math.max(0, Math.min(screen.getHeight() - 1, y));
        Core.move(session, Math.round(px / Math.max(1, screen.getWidth() - 1) * 65535),
                Math.round(py / Math.max(1, screen.getHeight() - 1) * 65535));
        invalidate();
    }

    private void pointerAt(float viewX, float viewY) {
        float s = scale();
        pointer(cx + (viewX - getWidth() / 2f) / s, cy + (viewY - getHeight() / 2f) / s);
    }

    /** Tıklamadan önce iki uçtaki imleci aynı yere getirir. */
    private void aim() {
        if (direct || phone) pointerAt(downX, downY);
        else pointer(px, py);
    }

    private void pan(float dx, float dy) {
        float s = scale();
        cx -= dx / s;
        cy -= dy / s;
        place();
        invalidate();
    }

    /** Yakınlaştırılmışken imleç kenara yaklaşınca görüntü onu izler. */
    private void follow() {
        float s = scale(), mx = getWidth() / s * 0.35f, my = getHeight() / s * 0.35f;
        cx = Math.max(px - mx, Math.min(px + mx, cx));
        cy = Math.max(py - my, Math.min(py + my, cy));
    }

    private void click(int button) {
        int m = keys.takeMods();
        Core.button(session, button, true, m);
        Core.button(session, button, false, m);
    }

    // ---- Dokunma ----

    private enum Mode { IDLE, TAP, MOVE, DRAG, TWO, SCROLL, ZOOM, DONE }

    private Mode mode = Mode.IDLE;
    private float downX, downY, lastX, lastY, lastTapX, lastTapY, span, scrollRest;
    private long lastTap;
    private final Runnable longPress = () -> {
        if (mode != Mode.TAP) return;
        if (phone) {
            startDrag();
            return;
        }
        mode = Mode.DONE;
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
        aim();
        click(Core.RIGHT);
    };

    private static float midX(MotionEvent e) { return (e.getX(0) + e.getX(1)) / 2; }
    private static float midY(MotionEvent e) { return (e.getY(0) + e.getY(1)) / 2; }
    private static float span(MotionEvent e) {
        return (float) Math.hypot(e.getX(0) - e.getX(1), e.getY(0) - e.getY(1));
    }

    private void startDrag() {
        mode = Mode.DRAG;
        aim();
        Core.button(session, Core.LEFT, true, keys.takeMods());
    }

    /** Sürükleme yarıda kesilirse (ikinci parmak, arka plan) tuş basılı kalmasın. */
    void release() {
        handler.removeCallbacks(longPress);
        if (mode == Mode.DRAG) Core.button(session, Core.LEFT, false, 0);
        mode = Mode.DONE;
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        if (screen == null) return true;
        if (e.isFromSource(InputDevice.SOURCE_MOUSE)) return mouse(e);
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                requestFocus();
                downX = lastX = e.getX();
                downY = lastY = e.getY();
                scrollRest = 0;
                boolean again = e.getEventTime() - lastTap < 280
                        && Math.hypot(downX - lastTapX, downY - lastTapY) < 40 * density;
                lastTap = 0;
                if (again && !phone) {
                    // İkinci dokunuş basılı tutulursa sürükleme, bırakılırsa çift tıklama olur.
                    startDrag();
                } else {
                    mode = Mode.TAP;
                    // Telefonda basılı tutma da karşıya geçer; kısa bekleme ikinci parmağa süre tanır.
                    handler.postDelayed(longPress, phone ? 90 : ViewConfiguration.getLongPressTimeout());
                }
                return true;
            case MotionEvent.ACTION_POINTER_DOWN:
                if (e.getPointerCount() == 2 && mode != Mode.DONE) {
                    release();
                    mode = Mode.TWO;
                    span = span(e);
                    downX = lastX = midX(e);
                    downY = lastY = midY(e);
                } else {
                    release();
                }
                return true;
            case MotionEvent.ACTION_MOVE:
                if (e.getPointerCount() >= 2) twoFingers(e);
                else oneFinger(e.getX(), e.getY());
                return true;
            case MotionEvent.ACTION_POINTER_UP:
                if (mode == Mode.TWO) {
                    aim();
                    click(Core.RIGHT);
                }
                mode = Mode.DONE;
                return true;
            case MotionEvent.ACTION_UP:
                handler.removeCallbacks(longPress);
                if (mode == Mode.TAP) {
                    aim();
                    click(Core.LEFT);
                    lastTap = e.getEventTime();
                    lastTapX = downX;
                    lastTapY = downY;
                    performClick();
                }
                release();
                mode = Mode.IDLE;
                return true;
            case MotionEvent.ACTION_CANCEL:
                release();
                mode = Mode.IDLE;
                return true;
            default:
                return super.onTouchEvent(e);
        }
    }

    private void oneFinger(float x, float y) {
        if (mode == Mode.TAP && Math.hypot(x - downX, y - downY) > slop) {
            handler.removeCallbacks(longPress);
            if (phone) startDrag();
            else mode = Mode.MOVE;
        }
        float dx = x - lastX, dy = y - lastY;
        lastX = x;
        lastY = y;
        if (mode != Mode.MOVE && mode != Mode.DRAG) return;
        if (direct && mode == Mode.MOVE) {
            pan(dx, dy);
        } else if (direct || phone) {
            pointerAt(x, y);
        } else {
            // Yavaş harekette hassas, hızlıda ekranı bir uçtan öbürüne geçecek kadar hızlı.
            float speed = (float) Math.hypot(dx, dy) / density;
            float gain = Math.min(2.500f, 0.900f + speed * 0.100f) / scale();
            pointer(px + dx * gain, py + dy * gain);
            follow();
        }
    }

    private void twoFingers(MotionEvent e) {
        float x = midX(e), y = midY(e), s = span(e);
        if (mode == Mode.TWO) {
            if (Math.abs(s - span) > slop * 2) mode = Mode.ZOOM;
            else if (Math.hypot(x - downX, y - downY) > slop) mode = Mode.SCROLL;
            else return;
            lastX = x;
            lastY = y;
            span = s;
            return;
        }
        if (mode == Mode.ZOOM && span > 0) {
            // Parmakların arasındaki nokta yerinde kalır.
            float before = scale(), fx = cx + (lastX - getWidth() / 2f) / before, fy = cy + (lastY - getHeight() / 2f) / before;
            zoom = Math.max(1, Math.min(MAX_ZOOM, zoom * s / span));
            float after = scale();
            cx = fx - (x - getWidth() / 2f) / after;
            cy = fy - (y - getHeight() / 2f) / after;
            place();
            invalidate();
            span = s;
        } else if (mode == Mode.SCROLL && phone && zoom > 1) {
            pan(x - lastX, y - lastY);
        } else if (mode == Mode.SCROLL) {
            scrollRest += y - lastY;
            float notch = 28 * density;
            int n = (int) (scrollRest / notch);
            if (n != 0) {
                scrollRest -= n * notch;
                Core.scroll(session, 0, -n);
            }
        }
        lastX = x;
        lastY = y;
    }

    @Override
    public boolean performClick() {
        return super.performClick();
    }

    // ---- Takılı fare ----

    private int pressed;

    private boolean mouse(MotionEvent e) {
        if (screen == null) return true;
        if (e.getActionMasked() == MotionEvent.ACTION_SCROLL) {
            Core.scroll(session, Math.round(e.getAxisValue(MotionEvent.AXIS_HSCROLL)),
                    -Math.round(e.getAxisValue(MotionEvent.AXIS_VSCROLL)));
            return true;
        }
        pointerAt(e.getX(), e.getY());
        int now = e.getActionMasked() == MotionEvent.ACTION_CANCEL ? 0 : e.getButtonState();
        int[][] map = {{MotionEvent.BUTTON_PRIMARY, Core.LEFT}, {MotionEvent.BUTTON_SECONDARY, Core.RIGHT},
                {MotionEvent.BUTTON_TERTIARY, Core.MIDDLE}};
        for (int[] b : map) {
            boolean on = (now & b[0]) != 0;
            if (on != ((pressed & b[0]) != 0)) Core.button(session, b[1], on, on ? keys.takeMods() : 0);
        }
        pressed = now;
        return true;
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent e) {
        return e.isFromSource(InputDevice.SOURCE_MOUSE) ? mouse(e) : super.onGenericMotionEvent(e);
    }

    // ---- Klavye ----

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo out) {
        // Öneri ve düzeltme istemeyen tür: harfler yazıldığı anda gelir.
        out.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS | InputType.TYPE_TEXT_FLAG_MULTI_LINE;
        out.imeOptions = EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN;
        return new BaseInputConnection(this, false) {
            /** Klavyenin hâlâ değiştirebileceği, karşıya yazılmış metin. */
            private String composing = "";

            @Override
            public boolean setComposingText(CharSequence t, int cursor) {
                replace(t.toString());
                composing = t.toString();
                return true;
            }

            @Override
            public boolean commitText(CharSequence t, int cursor) {
                replace(t.toString());
                composing = "";
                return true;
            }

            @Override
            public boolean finishComposingText() {
                composing = "";
                return true;
            }

            @Override
            public boolean deleteSurroundingText(int before, int after) {
                for (int i = 0; i < Math.min(before, 200); i++) Core.key(session, Core.BACKSPACE, 0);
                for (int i = 0; i < Math.min(after, 200); i++) Core.key(session, Core.DELETE, 0);
                return true;
            }

            @Override
            public boolean deleteSurroundingTextInCodePoints(int before, int after) {
                return deleteSurroundingText(before, after);
            }

            /** Yalnızca değişen sonu siler ve yeniden yazar. */
            private void replace(String now) {
                int same = 0;
                while (same < now.length() && same < composing.length() && now.charAt(same) == composing.charAt(same)) same++;
                // Çift kod birimli bir karakterin ortasından bölme.
                if (same > 0 && Character.isHighSurrogate(now.charAt(same - 1))) same--;
                int gone = composing.codePointCount(same, composing.length());
                for (int i = 0; i < gone; i++) Core.key(session, Core.BACKSPACE, 0);
                type(now.substring(same));
            }
        };
    }

    void type(String t) {
        if (t.isEmpty()) return;
        int mods = keys.takeMods();
        if (mods != 0 && t.codePointCount(0, t.length()) == 1) {
            // Türkçe klavyede I, kısayolda i tuşudur.
            int c = Character.toLowerCase(t.codePointAt(0));
            Core.key(session, c, mods);
            return;
        }
        StringBuilder run = new StringBuilder();
        for (int i = 0; i < t.length(); i++) {
            char c = t.charAt(i);
            if (c != '\n') {
                run.append(c);
                continue;
            }
            Core.text(session, run.toString());
            run.setLength(0);
            Core.key(session, Core.ENTER, 0);
        }
        Core.text(session, run.toString());
    }

    private static int special(int code) {
        switch (code) {
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER: return Core.ENTER;
            case KeyEvent.KEYCODE_TAB: return Core.TAB;
            case KeyEvent.KEYCODE_DEL: return Core.BACKSPACE;
            case KeyEvent.KEYCODE_ESCAPE: return Core.ESC;
            case KeyEvent.KEYCODE_INSERT: return Core.INSERT;
            case KeyEvent.KEYCODE_FORWARD_DEL: return Core.DELETE;
            case KeyEvent.KEYCODE_MOVE_HOME: return Core.HOME;
            case KeyEvent.KEYCODE_MOVE_END: return Core.END;
            case KeyEvent.KEYCODE_PAGE_UP: return Core.PAGE_UP;
            case KeyEvent.KEYCODE_PAGE_DOWN: return Core.PAGE_DOWN;
            case KeyEvent.KEYCODE_DPAD_LEFT: return Core.ARROW_LEFT;
            case KeyEvent.KEYCODE_DPAD_RIGHT: return Core.ARROW_RIGHT;
            case KeyEvent.KEYCODE_DPAD_UP: return Core.ARROW_UP;
            case KeyEvent.KEYCODE_DPAD_DOWN: return Core.ARROW_DOWN;
            default:
                return code >= KeyEvent.KEYCODE_F1 && code <= KeyEvent.KEYCODE_F12
                        ? Core.F0 - 1 - (code - KeyEvent.KEYCODE_F1) : 0;
        }
    }

    /** Takılı klavye ve bazı ekran klavyelerinin gönderdiği tuşlar. */
    @Override
    public boolean onKeyDown(int code, KeyEvent e) {
        if (e.isSystem()) return super.onKeyDown(code, e);
        int mods = keys.takeMods() | (e.isCtrlPressed() ? Core.CTRL : 0) | (e.isShiftPressed() ? Core.SHIFT : 0)
                | ((e.getMetaState() & KeyEvent.META_ALT_LEFT_ON) != 0 ? Core.ALT : 0);
        int key = special(code);
        if (key != 0) {
            Core.key(session, key, mods);
            return true;
        }
        if ((mods & (Core.CTRL | Core.ALT)) != 0) {
            int c = e.getUnicodeChar(0);
            if (c != 0) Core.key(session, c, mods);
            return true;
        }
        int c = e.getUnicodeChar();
        if (c > 0) Core.text(session, new String(Character.toChars(c)));
        return true;
    }

    @Override
    public boolean onKeyUp(int code, KeyEvent e) {
        return e.isSystem() ? super.onKeyUp(code, e) : true;
    }
}
