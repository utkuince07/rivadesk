package com.rivadesk.app;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.net.ConnectivityManager;
import android.net.LinkAddress;
import android.net.LinkProperties;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONObject;

/** Ana ekranın "Bu telefon" sekmesi: paylaşımı açma, adres ve parola, gelen istek, sohbet. */
final class SharePanel {
    static final int SCREEN = 21, PERMISSIONS = 22, STORAGE = 23;

    private final Activity a;
    private final Ui ui;
    private final LinearLayout top, talk, lines;
    private int shown = -1;

    SharePanel(Activity a, Ui ui, LinearLayout page) {
        this.a = a;
        this.ui = ui;
        top = ui.column();
        page.addView(top, ui.wide(0));
        talk = ui.column();
        talk.addView(ui.label("Sohbet", 18, ui.text, true), ui.wide(28));
        lines = ui.column();
        talk.addView(lines, ui.wide(4));
        LinearLayout row = ui.row();
        EditText text = ui.input("Mesaj yazın", "", false);
        row.addView(text, ui.rest());
        Runnable send = () -> {
            if (text.length() > 0) Core.hostSay(text.getText().toString());
            text.setText("");
        };
        text.setImeOptions(android.view.inputmethod.EditorInfo.IME_ACTION_SEND);
        text.setOnEditorActionListener((v, id, e) -> {
            send.run();
            return true;
        });
        row.addView(ui.iconButton(Ui.SEND, "Gönder", ui.accentText, send));
        talk.addView(row, ui.wide(10));
        page.addView(talk);
        refresh();
    }

    void refresh() {
        top.removeAllViews();
        JSONObject s = Share.state;
        boolean on = Share.live != null;
        JSONObject ask = s == null ? null : s.optJSONObject("request"), peer = s == null ? null : s.optJSONObject("active");
        if (ask != null) request(ask);
        top.addView(ui.label(peer != null ? peer.optString("name") + " bağlı" : "Bu telefonu paylaş", 24, ui.text, true), ui.wide(20));
        top.addView(ui.label(peer != null ? "Bu telefonun ekranını görüyor."
                : on ? "Karşı tarafta Riva Desk'i açıp bu adresi ve parolayı yazın."
                : "Bu telefonun ekranını bilgisayardan ya da başka bir telefondan görün ve kontrol edin.",
                15, ui.muted, false), ui.wide(8));
        if (peer != null) {
            TextView kick = ui.action("Bağlantıyı kes", true, Core::hostKick);
            kick.setBackground(ui.ripple(ui.box(0xffc93238, 12, 0), 12));
            top.addView(kick, ui.wide(16));
        } else if (on) {
            address(s);
        }
        permissions();
        if (on) top.addView(ui.action("Paylaşımı durdur", false, () -> Share.stop(a)), ui.wide(16));
        else top.addView(ui.action("Paylaşımı başlat", true, this::begin), ui.wide(16));
        if (!on) top.addView(ui.label("Android, başlatırken ekranı paylaşma izni sorar. Bağlanmak isteyen herkes için "
                + "ayrıca sizin onayınız gerekir.", 13, ui.muted, false), ui.wide(12));
        boolean chat = peer != null && s.optBoolean("talk");
        talk.setVisibility(chat ? View.VISIBLE : View.GONE);
        if (chat) chat(s.optJSONArray("chat"));
    }

    private void request(JSONObject r) {
        LinearLayout card = ui.column();
        card.setBackground(ui.box(ui.card, 16, ui.accentText));
        card.setPadding(ui.dp(18), ui.dp(18), ui.dp(18), ui.dp(18));
        TextView who = ui.label(r.optString("name") + " bağlanmak istiyor", 18, ui.text, true);
        who.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE);
        card.addView(who);
        card.addView(ui.label("Kabul ederseniz bu telefonun ekranını görür"
                + (Control.live != null ? " ve telefonu kontrol eder." : ".")
                + " Tanımadığınız kişileri reddedin.", 14, ui.muted, false), ui.wide(6));
        LinearLayout row = ui.row();
        row.addView(ui.action("Reddet", false, () -> Core.hostAnswer(false)), ui.rest());
        LinearLayout.LayoutParams p = ui.rest();
        p.leftMargin = ui.dp(10);
        row.addView(ui.action("Kabul et", true, () -> Core.hostAnswer(true)), p);
        card.addView(row, ui.wide(16));
        top.addView(card, ui.wide(20));
    }

    private void address(JSONObject s) {
        LinearLayout card = ui.column();
        card.setBackground(ui.box(ui.accent, 16, 0));
        card.setPadding(ui.dp(18), ui.dp(18), ui.dp(8), ui.dp(14));
        String id = s == null || s.isNull("id") ? "" : s.optString("id"), net = s == null ? "" : s.optString("net");
        card.addView(ui.label("Adres", 13, 0xccffffff, false));
        card.addView(line(id.isEmpty() ? "Bağlanılıyor…" : id, id.isEmpty() ? 20 : 30, id.isEmpty() ? null : "Adresi kopyala",
                Ui.COPY, () -> copy(id)));
        String password = s == null ? "" : s.optString("password");
        card.addView(ui.label("Parola", 13, 0xccffffff, false), ui.wide(6));
        LinearLayout row = line(password, 22, "Parolayı kopyala", Ui.COPY, () -> copy(password));
        row.addView(ui.iconButton(Ui.REFRESH, "Yeni parola", Color.WHITE, Core::hostPassword));
        card.addView(row);
        String local = local();
        if (!local.isEmpty()) card.addView(ui.label("Aynı Wi-Fi ağında: " + local, 13, 0xccffffff, false), ui.wide(4));
        if (net.equals("failed")) card.addView(ui.label(s.optString("why"), 13, Color.WHITE, true), ui.wide(6));
        top.addView(card, ui.wide(16));
    }

    /** İnternet kimliği olmadan da bağlanılabilen yerel adres. */
    private String local() {
        ConnectivityManager m = a.getSystemService(ConnectivityManager.class);
        LinkProperties p = m.getLinkProperties(m.getActiveNetwork());
        NetworkCapabilities c = m.getNetworkCapabilities(m.getActiveNetwork());
        if (p == null || c == null || c.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) return "";
        for (LinkAddress l : p.getLinkAddresses())
            if (l.getAddress() instanceof java.net.Inet4Address) return l.getAddress().getHostAddress();
        return "";
    }

    private LinearLayout line(String text, float size, String tip, char icon, Runnable tap) {
        LinearLayout row = ui.row();
        row.setMinimumHeight(ui.dp(48));
        row.addView(Ui.oneLine(ui.label(text, size, Color.WHITE, true)), ui.rest());
        if (tip != null) row.addView(ui.iconButton(icon, tip, Color.WHITE, tap));
        return row;
    }

    private void copy(String text) {
        a.getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("Riva Desk", text));
        if (Build.VERSION.SDK_INT < 33) toast("Kopyalandı");
    }

    // ---- İzinler ----

    private void permissions() {
        LinearLayout card = ui.column();
        card.setBackground(ui.box(ui.card, 16, ui.line));
        card.setPadding(ui.dp(6), ui.dp(6), ui.dp(6), ui.dp(6));
        boolean touch = Control.live != null, files = Share.storage(a);
        permission(card, Ui.TAP, "Uzaktan dokunma", touch ? "Karşı taraf telefonu kontrol edebilir"
                : "Kapalı: ekranınız yalnızca izlenir", touch, this::askTouch);
        permission(card, Ui.FOLDER, "Dosyalar (isteğe bağlı)", files ? "Karşı taraf klasörleri görüp dosya alabilir"
                : "Kapalı: yalnızca size dosya gönderilebilir", files, this::askFiles);
        top.addView(card, ui.wide(16));
    }

    private void permission(LinearLayout card, char icon, String name, String text, boolean on, Runnable tap) {
        LinearLayout row = ui.row();
        row.setPadding(ui.dp(8), ui.dp(8), ui.dp(8), ui.dp(8));
        row.setBackground(ui.ripple(null, 12));
        TextView i = ui.icon(icon, 21, ui.accentText);
        i.setBackground(ui.box(ui.accentSoft, 12, 0));
        row.addView(i, new LinearLayout.LayoutParams(ui.dp(42), ui.dp(42)));
        LinearLayout col = ui.column();
        col.setPadding(ui.dp(12), 0, ui.dp(8), 0);
        col.addView(ui.label(name, 15, ui.text, true));
        col.addView(ui.label(text, 13, ui.muted, false), ui.wide(4));
        row.addView(col, ui.rest());
        row.addView(on ? ui.icon(Ui.CHECK, 24, ui.dark ? 0xff4cc38a : 0xff1c8a53) : ui.label("Aç", 15, ui.accentText, true));
        ui.button(row, tap);
        row.setContentDescription(name + ", " + (on ? "açık" : "kapalı") + ". " + text);
        card.addView(row);
    }

    private AlertDialog.Builder dialog() {
        return new AlertDialog.Builder(a, ui.dark ? R.style.DialogDark : R.style.DialogLight);
    }

    private void askTouch() {
        boolean on = Control.live != null;
        String text = on ? "Kapatmak için açılan listede \"Riva Desk uzaktan dokunma\"yı seçip kapatın."
                : "1. Açılan sayfada \"Riva Desk uzaktan dokunma\"yı bulup açın. Samsung'da önce \"Yüklü uygulamalar\"a girin.\n\n"
                + "2. Sonra bu ekrana geri dönün."
                + (Build.VERSION.SDK_INT < 33 ? "" : "\n\n\"Kısıtlanmış ayar\" uyarısı çıkarsa: buraya dönüp \"Uygulama bilgisi\"ne "
                + "basın, sağ üstteki ⋮ menüsünden \"Kısıtlanmış ayarlara izin ver\"i seçin ve 1. adımı yineleyin.");
        AlertDialog.Builder d = dialog().setTitle("Uzaktan dokunma").setMessage(text).setNegativeButton("Vazgeç", null)
                .setPositiveButton("Ayarları aç", (x, w) -> open(new Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)));
        if (!on && Build.VERSION.SDK_INT >= 33) d.setNeutralButton("Uygulama bilgisi", (x, w) ->
                open(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + a.getPackageName()))));
        d.show();
    }

    private void askFiles() {
        if (Build.VERSION.SDK_INT < 30) {
            if (Share.storage(a)) toast("Bu izin açık");
            else a.requestPermissions(new String[] {Manifest.permission.WRITE_EXTERNAL_STORAGE}, STORAGE);
            return;
        }
        Uri me = Uri.parse("package:" + a.getPackageName());
        if (!open(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, me)))
            open(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
        if (Share.live != null) toast("Değişiklik, paylaşımı yeniden başlatınca geçerli olur");
    }

    private boolean open(Intent i) {
        try {
            a.startActivity(i);
            return true;
        } catch (ActivityNotFoundException e) {
            android.util.Log.w("rivadesk", "ayar sayfası yok", e);
            return false;
        }
    }

    // ---- Başlatma ----

    private void begin() {
        Store store = new Store(a);
        List<String> need = new ArrayList<>();
        if (Build.VERSION.SDK_INT >= 33) need.add(Manifest.permission.POST_NOTIFICATIONS);
        if (Build.VERSION.SDK_INT >= 29 && !store.askedSound()) need.add(Manifest.permission.RECORD_AUDIO);
        need.removeIf(p -> a.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED);
        store.askedSound(true);
        if (need.isEmpty()) capture();
        else if (need.contains(Manifest.permission.RECORD_AUDIO)) dialog().setTitle("Ses izni")
                .setMessage("Android şimdi ses kaydı izni soracak. Bu, telefonda çalan sesi karşı tarafa göndermek içindir; "
                        + "mikrofon dinlenmez. İstemezseniz izin vermeyin, ekran yine paylaşılır.")
                .setPositiveButton("Devam", (d, w) -> a.requestPermissions(need.toArray(new String[0]), PERMISSIONS)).show();
        else a.requestPermissions(need.toArray(new String[0]), PERMISSIONS);
    }

    /** Diğer izinler verilmese de paylaşım başlar. */
    void capture() {
        try {
            a.startActivityForResult(Share.ask(a), SCREEN);
        } catch (ActivityNotFoundException e) {
            toast("Bu cihaz ekran paylaşımını desteklemiyor");
        }
    }

    private void toast(String text) {
        Toast.makeText(a, text, Toast.LENGTH_LONG).show();
    }

    // ---- Sohbet ----

    private void chat(JSONArray chat) {
        if (chat == null || chat.length() == shown) return;
        shown = chat.length();
        lines.removeAllViews();
        for (int i = Math.max(0, chat.length() - 50); i < chat.length(); i++) {
            JSONArray l = chat.optJSONArray(i);
            boolean mine = l.optBoolean(0);
            TextView t = ui.label(l.optString(1), 15, mine ? Color.WHITE : ui.text, false);
            t.setPadding(ui.dp(12), ui.dp(9), ui.dp(12), ui.dp(9));
            t.setBackground(ui.box(mine ? ui.accent : ui.card, 12, mine ? 0 : ui.line));
            t.setTextIsSelectable(true);
            LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT);
            p.gravity = mine ? Gravity.END : Gravity.START;
            p.topMargin = ui.dp(6);
            lines.addView(t, p);
        }
    }
}
