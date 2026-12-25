package com.rivadesk.app;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.text.InputType;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Masaüstü sürümüyle aynı renkler, yazı tipi ve simgelerle görünüm parçaları. */
final class Ui {
    static final char COPY = '\ue1ca', CLOSE = '\ue4f6', ARROW = '\ue06c', KEYBOARD = '\ue2d8', FILE = '\ue61e',
            SETTINGS = '\ue272', TRASH = '\ue4a6', PENCIL = '\ue3b4', DOTS = '\ue208', TAP = '\uec90',
            CURSOR = '\ue7c8', MONITOR = '\ue32e', WINDOWS = '\ue692', LINUX = '\ueb02', APPLE = '\ue516',
            CARET = '\ue136', EYE = '\ue220', EYE_OFF = '\ue224', COMMAND = '\ue1c4',
            SEND = '\ue398', UP = '\ue08e', FOLDER = '\ue24a', PAGE = '\ue230', DOWNLOAD = '\ue20c',
            PHONE = '\ue1e0', BACK = '\ue138', HOUSE = '\ue18a', RECENT = '\ue45e', CHECK = '\ue184', REFRESH = '\ue094';

    private static Typeface regular, semi, icons;
    final Context c;
    final boolean dark;
    final int bg, card, line, text, muted, accent, accentText, accentSoft, red, field;

    Ui(Context c, boolean dark) {
        this.c = c;
        this.dark = dark;
        bg = dark ? 0xff10131a : 0xfff3f5f9;
        card = dark ? 0xff191d26 : 0xffffffff;
        field = dark ? 0xff0f1218 : 0xfff7f8fb;
        line = dark ? 0xff2a303d : 0xffdde2eb;
        text = dark ? 0xffe9ecf2 : 0xff171c28;
        muted = dark ? 0xff98a1b3 : 0xff5d687c;
        accent = 0xff2f5be7;
        accentText = dark ? 0xff7d9cff : 0xff2f5be7;
        accentSoft = dark ? 0xff202e5c : 0xffe8edfc;
        red = dark ? 0xffff7073 : 0xffcf3238;
        if (icons == null) {
            regular = Typeface.createFromAsset(c.getAssets(), "Inter-Regular.ttf");
            semi = Typeface.createFromAsset(c.getAssets(), "Inter-SemiBold.ttf");
            icons = Typeface.createFromAsset(c.getAssets(), "Phosphor.ttf");
        }
    }

    static boolean dark(Context c, int theme) {
        if (theme != 0) return theme == 1;
        int m = c.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        return m == Configuration.UI_MODE_NIGHT_YES;
    }

    int dp(float v) {
        return Math.round(v * c.getResources().getDisplayMetrics().density);
    }

    TextView label(CharSequence s, float size, int color, boolean bold) {
        TextView t = new TextView(c);
        t.setText(s);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, size);
        t.setTextColor(color);
        t.setTypeface(bold ? semi : regular);
        t.setIncludeFontPadding(false);
        t.setLineSpacing(dp(3), 1);
        return t;
    }

    TextView icon(char glyph, float size, int color) {
        TextView t = label(String.valueOf(glyph), size, color, false);
        t.setTypeface(icons);
        t.setGravity(Gravity.CENTER);
        t.setLineSpacing(0, 1);
        return t;
    }

    GradientDrawable box(int fill, float radius, int stroke) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(fill);
        d.setCornerRadius(dp(radius));
        if (stroke != 0) d.setStroke(dp(1), stroke);
        return d;
    }

    Drawable ripple(Drawable content, float radius) {
        int c = dark ? 0x33ffffff : 0x22000000;
        return new RippleDrawable(ColorStateList.valueOf(c), content, box(Color.WHITE, radius, 0));
    }

    /** Dokunma alanı en az 48 dp olan simge düğmesi; `name` ekran okuyucu içindir. */
    TextView iconButton(char glyph, String name, int color, Runnable tap) {
        TextView t = icon(glyph, 22, color);
        t.setMinWidth(dp(48));
        t.setMinHeight(dp(48));
        t.setBackground(ripple(null, 12));
        t.setContentDescription(name);
        t.setTooltipText(name);
        button(t, tap);
        return t;
    }

    void button(View v, Runnable tap) {
        v.setOnClickListener(x -> tap.run());
        v.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View host, android.view.accessibility.AccessibilityNodeInfo i) {
                super.onInitializeAccessibilityNodeInfo(host, i);
                i.setClassName("android.widget.Button");
            }
        });
    }

    TextView action(String name, boolean primary, Runnable tap) {
        TextView t = label(name, 16, primary ? Color.WHITE : text, true);
        t.setGravity(Gravity.CENTER);
        t.setMinHeight(dp(50));
        t.setPadding(dp(18), 0, dp(18), 0);
        t.setBackground(ripple(primary ? box(accent, 12, 0) : box(card, 12, line), 12));
        button(t, tap);
        return t;
    }

    EditText input(String hint, String value, boolean secret) {
        EditText e = new EditText(c);
        e.setHint(hint);
        e.setText(value);
        e.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        e.setTextColor(text);
        e.setHintTextColor(muted);
        e.setSingleLine(true);
        int plain = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        e.setInputType(secret ? plain | InputType.TYPE_TEXT_VARIATION_PASSWORD : plain);
        e.setTypeface(regular);
        e.setMinHeight(dp(50));
        e.setPadding(dp(14), 0, dp(14), 0);
        e.setBackground(box(field, 12, line));
        e.setOnFocusChangeListener((v, on) -> e.setBackground(box(field, 12, on ? accentText : line)));
        return e;
    }

    LinearLayout column() {
        LinearLayout l = new LinearLayout(c);
        l.setOrientation(LinearLayout.VERTICAL);
        return l;
    }

    LinearLayout row() {
        LinearLayout l = new LinearLayout(c);
        l.setGravity(Gravity.CENTER_VERTICAL);
        return l;
    }

    LinearLayout card() {
        LinearLayout l = column();
        l.setBackground(box(card, 16, line));
        l.setPadding(dp(18), dp(18), dp(18), dp(18));
        return l;
    }

    /** Genişliği dolduran, üstünde `top` dp boşluk olan yerleşim. */
    LinearLayout.LayoutParams wide(float top) {
        LinearLayout.LayoutParams p =
                new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        p.topMargin = dp(top);
        return p;
    }

    LinearLayout.LayoutParams rest() {
        return new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1);
    }

    static TextView oneLine(TextView t) {
        t.setSingleLine(true);
        t.setEllipsize(TextUtils.TruncateAt.END);
        return t;
    }

    static char os(String os) {
        switch (os) {
            case "windows": return WINDOWS;
            case "linux": return LINUX;
            case "macos": return APPLE;
            case "android": return PHONE;
            default: return MONITOR;
        }
    }

    /** 123456789 → 123 456 789; IP adresleri olduğu gibi kalır. */
    static String pretty(String a) {
        return a.matches("\\d{9}") ? a.substring(0, 3) + " " + a.substring(3, 6) + " " + a.substring(6) : a;
    }

    static String ago(long at) {
        long m = Math.max(0, System.currentTimeMillis() - at) / 60000;
        if (m < 1) return "az önce";
        if (m < 60) return m + " dk önce";
        if (m < 60 * 24) return m / 60 + " saat önce";
        return m / 60 / 24 + " gün önce";
    }
}
