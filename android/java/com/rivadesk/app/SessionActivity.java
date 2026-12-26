package com.rivadesk.app;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.BroadcastReceiver;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.PowerManager;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.view.Choreographer;
import android.view.Gravity;
import android.view.Menu;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.ProgressBar;
import android.widget.TextView;
import android.widget.Toast;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.UUID;
import java.util.concurrent.Semaphore;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Açık bağlantı: uzak ekran, araç çubuğu ve özel tuşlar. */
public final class SessionActivity extends Activity implements Choreographer.FrameCallback, RemoteView.Keys {
    private static final int PICK_FILE = 1;
    private long session;
    private String address, name = "";
    private Store store;
    private Ui ui;
    private RemoteView view;
    private LinearLayout overlay;
    private TextView status, detail, info, modeButton;
    private View bar, keyRow, handle;
    private int mods, monitors = 1;
    /** Karşı taraf 0.7 ve sonrası: çözünürlük, ses, sohbet, dosyalar. */
    private boolean modern, sound;
    private Speaker speaker;
    private JSONArray chat = new JSONArray();
    private int chatSeen;
    private LinearLayout chatLines, fileRows;
    private TextView fileTitle;
    private String folder = "", parent;
    private boolean activeBefore;
    /** Yalnızca karşısı bilgisayarken ya da telefonken görünen düğmeler. */
    private View[] computerKeys, phoneKeys;
    private final TextView[] modKeys = new TextView[3];
    private boolean running, remembered;
    /** Kare isteği verildi; ekran arkadayken gelen istek dönünce karşılanır. */
    private boolean asked, owed;
    /** Bir önceki karenin çizildiğini bekçiye bildirir. */
    private final Semaphore drawn = new Semaphore(1);
    private Thread watcher;
    private int sentRate;
    private ClipboardManager clipboard;
    private long clipSeen;
    private String clipReceived = "";

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        address = getIntent().getStringExtra("address");
        String password = getIntent().getStringExtra("password");
        getIntent().removeExtra("password");
        // Uygulama bellekten atılıp geri açıldıysa oturum artık yoktur.
        if (saved != null || address == null || password == null) {
            finish();
            return;
        }
        store = new Store(this);
        ui = new Ui(this, true);
        clipboard = getSystemService(ClipboardManager.class);
        clipSeen = clipStamp();
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        clean(outbox());
        clean(inbox());

        Core.init(getApplicationContext());
        session = Core.start(address, password, store.relay(), Store.device(this), inbox().getPath());
        watcher = new Thread(this::watch, "bekci");
        build();
        view.session = session;
        view.direct = store.direct();
        showMode();
        watcher.start();
        registerReceiver(saver, new IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED));
    }

    // ---- Görünüm ----

    private void build() {
        view = new RemoteView(this);
        view.keys = this;
        FrameLayout stage = new FrameLayout(this);
        stage.addView(view);
        overlay = ui.column();
        overlay.setGravity(Gravity.CENTER);
        overlay.setPadding(ui.dp(32), 0, ui.dp(32), 0);
        overlay.setBackgroundColor(0xe610131a);
        // Oturum hazır değilken dokunmalar uzak ekrana geçmesin.
        overlay.setClickable(true);
        ProgressBar spin = new ProgressBar(this);
        overlay.addView(spin, new LinearLayout.LayoutParams(ui.dp(48), ui.dp(48)));
        status = ui.label("", 19, ui.text, true);
        status.setGravity(Gravity.CENTER);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        overlay.addView(status, ui.wide(22));
        detail = ui.label("", 14, ui.muted, false);
        detail.setGravity(Gravity.CENTER);
        overlay.addView(detail, ui.wide(8));
        LinearLayout.LayoutParams p =
                new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        p.topMargin = ui.dp(24);
        overlay.addView(ui.action("Vazgeç", false, this::finish), p);
        stage.addView(overlay);

        TextView up = ui.icon(Ui.CARET, 20, Color.WHITE);
        up.setRotation(180);
        FrameLayout h = new FrameLayout(this);
        h.setBackground(ui.ripple(ui.box(0xb0191d26, 14, 0x40ffffff), 14));
        h.addView(up, new FrameLayout.LayoutParams(ui.dp(56), ui.dp(48)));
        h.setContentDescription("Araç çubuğunu göster");
        ui.button(h, () -> toolbar(true));
        h.setVisibility(View.GONE);
        handle = h;
        FrameLayout.LayoutParams at = new FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL);
        at.bottomMargin = ui.dp(8);
        stage.addView(handle, at);

        LinearLayout root = ui.column();
        root.setBackgroundColor(Color.BLACK);
        root.addView(stage, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        keyRow = specialKeys();
        keyRow.setVisibility(View.GONE);
        root.addView(keyRow);
        bar = toolbar();
        root.addView(bar);
        setContentView(root);
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            root.setOnApplyWindowInsetsListener((v, in) -> {
                android.graphics.Insets i = in.getInsets(WindowInsets.Type.systemBars()
                        | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                return WindowInsets.CONSUMED;
            });
            root.post(() -> {
                // Durum çubuğu gizlenir, kenardan kaydırınca geçici olarak gelir.
                android.view.WindowInsetsController c = root.getWindowInsetsController();
                if (c == null) return;
                c.setSystemBarsBehavior(android.view.WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                c.hide(WindowInsets.Type.statusBars());
            });
        }
    }

    private View toolbar() {
        LinearLayout row = ui.row();
        row.setBackgroundColor(0xff191d26);
        row.setPadding(ui.dp(4), ui.dp(2), ui.dp(4), ui.dp(2));
        row.addView(ui.iconButton(Ui.KEYBOARD, "Klavye", ui.text, this::keyboard));
        TextView special = ui.iconButton(Ui.COMMAND, "Özel tuşlar", ui.text, () ->
                keyRow.setVisibility(keyRow.getVisibility() == View.VISIBLE ? View.GONE : View.VISIBLE));
        row.addView(special);
        modeButton = ui.iconButton(Ui.TAP, "", ui.text, () -> {
            view.direct = !view.direct;
            store.direct(view.direct);
            showMode();
            toast(view.direct ? "Doğrudan dokunma: dokunduğunuz yere tıklanır"
                    : "Dokunmatik yüzey: parmağınız imleci kaydırır");
        });
        row.addView(modeButton);
        computerKeys = new View[] {special, modeButton};
        phoneKeys = new View[] {
            ui.iconButton(Ui.BACK, "Geri", ui.text, () -> Core.key(session, Core.ESC, 0)),
            ui.iconButton(Ui.HOUSE, "Ana ekran", ui.text, () -> Core.key(session, Core.META, 0)),
            ui.iconButton(Ui.RECENT, "Son uygulamalar", ui.text, () -> Core.key(session, Core.TAB, Core.ALT)),
        };
        for (View v : phoneKeys) {
            v.setVisibility(View.GONE);
            row.addView(v);
        }
        info = Ui.oneLine(ui.label("", 13, ui.muted, false));
        info.setGravity(Gravity.CENTER);
        row.addView(info, ui.rest());
        TextView[] more = new TextView[1];
        more[0] = ui.iconButton(Ui.DOTS, "Diğer seçenekler", ui.text, () -> menu(more[0]));
        row.addView(more[0]);
        row.addView(ui.iconButton(Ui.CARET, "Araç çubuğunu gizle", ui.text, () -> toolbar(false)));
        row.addView(ui.iconButton(Ui.CLOSE, "Bağlantıyı kapat", ui.red, this::askClose));
        return row;
    }

    private void toolbar(boolean on) {
        bar.setVisibility(on ? View.VISIBLE : View.GONE);
        handle.setVisibility(on ? View.GONE : View.VISIBLE);
        if (!on) keyRow.setVisibility(View.GONE);
    }

    private void showMode() {
        modeButton.setText(String.valueOf(view.direct ? Ui.TAP : Ui.CURSOR));
        modeButton.setContentDescription(view.direct ? "Kip: doğrudan dokunma" : "Kip: dokunmatik yüzey");
    }

    private View specialKeys() {
        LinearLayout row = ui.row();
        row.setPadding(ui.dp(6), ui.dp(6), ui.dp(6), ui.dp(4));
        String[] names = {"Ctrl", "Alt", "Shift"};
        for (int i = 0; i < 3; i++) {
            int bit = 1 << i;
            modKeys[i] = key(row, names[i], () -> {
                mods ^= bit;
                showMods();
            });
        }
        Object[][] list = {{"Esc", Core.ESC}, {"Tab", Core.TAB}, {"Win", Core.META}, {"Del", Core.DELETE},
                {"←", Core.ARROW_LEFT}, {"↑", Core.ARROW_UP}, {"↓", Core.ARROW_DOWN}, {"→", Core.ARROW_RIGHT},
                {"Home", Core.HOME}, {"End", Core.END}, {"PgUp", Core.PAGE_UP}, {"PgDn", Core.PAGE_DOWN},
                {"Ins", Core.INSERT}};
        for (Object[] k : list) key(row, (String) k[0], () -> Core.key(session, (int) k[1], takeMods()));
        for (int i = 1; i <= 12; i++) {
            int code = Core.F0 - i;
            key(row, "F" + i, () -> Core.key(session, code, takeMods()));
        }
        HorizontalScrollView s = new HorizontalScrollView(this);
        s.setBackgroundColor(0xff191d26);
        s.setHorizontalScrollBarEnabled(false);
        s.addView(row);
        return s;
    }

    private TextView key(LinearLayout row, String name, Runnable tap) {
        TextView t = ui.label(name, 14, ui.text, true);
        t.setGravity(Gravity.CENTER);
        t.setMinWidth(ui.dp(50));
        t.setMinHeight(ui.dp(44));
        t.setPadding(ui.dp(12), 0, ui.dp(12), 0);
        t.setBackground(ui.ripple(ui.box(0xff252b37, 10, 0), 10));
        ui.button(t, tap);
        LinearLayout.LayoutParams p =
                new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        p.rightMargin = ui.dp(6);
        row.addView(t, p);
        return t;
    }

    private void showMods() {
        for (int i = 0; i < 3; i++) {
            boolean on = (mods & 1 << i) != 0;
            modKeys[i].setBackground(ui.ripple(ui.box(on ? ui.accent : 0xff252b37, 10, 0), 10));
            modKeys[i].setSelected(on);
        }
    }

    @Override
    public int takeMods() {
        int m = mods;
        if (m != 0) {
            mods = 0;
            showMods();
        }
        return m;
    }

    private void keyboard() {
        view.requestFocus();
        InputMethodManager im = getSystemService(InputMethodManager.class);
        boolean open = Build.VERSION.SDK_INT >= 30 && view.getRootWindowInsets() != null
                && view.getRootWindowInsets().isVisible(WindowInsets.Type.ime());
        if (Build.VERSION.SDK_INT < 30) im.toggleSoftInput(InputMethodManager.SHOW_FORCED, 0);
        else if (open) im.hideSoftInputFromWindow(view.getWindowToken(), 0);
        else im.showSoftInput(view, 0);
    }

    private void menu(View at) {
        PopupMenu m = new PopupMenu(this, at);
        if (modern) {
            SubMenu r = m.getMenu().addSubMenu("Çözünürlük");
            int[] sizes = {0, 1440, 1080, 720, 480};
            for (int n : sizes) {
                choice(r, n == 0 ? "Özgün" : n + "p", store.limit() == n, () -> {
                    store.limit(n);
                    Core.limit(session, n);
                });
            }
        }
        if (modern) {
            SubMenu r = m.getMenu().addSubMenu("Kare hızı");
            int[] rates = {0, 30};
            for (int n : rates) {
                choice(r, n == 0 ? "60 (en akıcı)" : "30 (az pil harcar)", store.rate() == n, () -> {
                    store.rate(n);
                    sendRate();
                });
            }
        }
        SubMenu q = m.getMenu().addSubMenu("Sıkıştırma");
        String[] names = {"Hızlı (yavaş bağlantı)", "Dengeli", "En iyi görüntü"};
        for (int i = 0; i < 3; i++) {
            int n = i;
            choice(q, names[i], store.quality() == n, () -> {
                store.quality(n);
                Core.quality(session, n);
            });
        }
        if (monitors > 1) {
            SubMenu s = m.getMenu().addSubMenu("Ekran değiştir");
            for (int i = 0; i < monitors; i++) {
                int n = i;
                on(s, "Ekran " + (i + 1), () -> Core.monitor(session, n));
            }
        }
        if (modern) {
            on(m.getMenu(), sound ? "Sesi kapat" : "Sesi aç", this::toggleSound);
            on(m.getMenu(), "Sohbet", this::openChat);
            on(m.getMenu(), files(), this::openFiles);
            if (view.phone) {
                on(m.getMenu(), "Bildirimleri aç", () -> Core.key(session, Core.META, Core.SHIFT));
                on(m.getMenu(), "Karşı telefonu kilitle", () -> Core.power(session, Core.LOCK));
            } else {
                SubMenu s = m.getMenu().addSubMenu("Bilgisayarı kilitle veya kapat");
                on(s, "Kilitle", () -> Core.power(session, Core.LOCK));
                on(s, "Yeniden başlat", () -> askPower("yeniden başlatılsın", Core.RESTART));
                on(s, "Kapat", () -> askPower("kapatılsın", Core.SHUT_DOWN));
            }
        }
        on(m.getMenu(), "Dosya gönder", () -> {
            Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
            try {
                startActivityForResult(i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true), PICK_FILE);
            } catch (android.content.ActivityNotFoundException e) {
                toast("Bu cihazda dosya seçici yok");
            }
        });
        if (Build.VERSION.SDK_INT >= 29) on(m.getMenu(), "Ekran görüntüsü al", this::screenshot);
        on(m.getMenu(), "Kopyala (Ctrl+C)", () -> Core.key(session, 'c', Core.CTRL));
        on(m.getMenu(), "Yapıştır (Ctrl+V)", () -> Core.key(session, 'v', Core.CTRL));
        on(m.getMenu(), "Dokunma hareketleri", this::help);
        m.show();
    }

    private static void on(Menu m, String name, Runnable tap) {
        m.add(name).setOnMenuItemClickListener(i -> {
            tap.run();
            return true;
        });
    }

    private static void choice(SubMenu m, String name, boolean on, Runnable tap) {
        m.add(0, 0, 0, name).setCheckable(true).setChecked(on).setOnMenuItemClickListener(i -> {
            tap.run();
            return true;
        });
    }

    private void askPower(String what, int code) {
        dialog().setMessage(name + " " + what + " mı? Kaydedilmemiş işler kaybolur.").setNegativeButton("Vazgeç", null)
                .setPositiveButton("Evet", (d, w) -> Core.power(session, code)).show();
    }

    // ---- Ses ----

    private void toggleSound() {
        sound = !sound;
        Core.sound(session, sound);
        if (sound) speaker = new Speaker(session);
        else stopSound();
    }

    private void stopSound() {
        if (speaker != null) speaker.on = false;
        speaker = null;
    }

    /** Gelen sesi çalar. */
    private static final class Speaker extends Thread {
        volatile boolean on = true;
        private final long session;

        Speaker(long session) {
            this.session = session;
            start();
        }

        @Override
        public void run() {
            int rate = 48000;
            android.media.AudioFormat f = new android.media.AudioFormat.Builder().setSampleRate(rate)
                    .setEncoding(android.media.AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(android.media.AudioFormat.CHANNEL_OUT_STEREO).build();
            int min = android.media.AudioTrack.getMinBufferSize(rate, f.getChannelMask(), f.getEncoding());
            android.media.AudioTrack t = new android.media.AudioTrack.Builder().setAudioFormat(f)
                    .setAudioAttributes(new android.media.AudioAttributes.Builder()
                            .setUsage(android.media.AudioAttributes.USAGE_MEDIA).build())
                    .setBufferSizeInBytes(Math.max(min, rate / 5 * 4)).build();
            try {
                short[] pcm = new short[rate / 25 * 2];
                boolean playing = false;
                while (on) {
                    int n = Core.pcm(session, pcm);
                    if (n > 0) {
                        if (!playing) t.play();
                        t.write(pcm, 0, n);
                    } else if (playing) {
                        // Sessizlikte ses donanımı da uyusun.
                        t.pause();
                    }
                    playing = n > 0;
                }
            } finally {
                t.release();
            }
        }
    }

    // ---- Sohbet ----

    private void openChat() {
        LinearLayout col = ui.column();
        chatLines = ui.column();
        android.widget.ScrollView scroll = new android.widget.ScrollView(this);
        scroll.addView(chatLines);
        col.addView(scroll, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        LinearLayout row = ui.row();
        android.widget.EditText text = ui.input("Mesaj yazın", "", false);
        row.addView(text, ui.rest());
        Runnable send = () -> {
            if (text.length() > 0) Core.chat(session, text.getText().toString());
            text.setText("");
        };
        text.setImeOptions(android.view.inputmethod.EditorInfo.IME_ACTION_SEND);
        text.setOnEditorActionListener((v, id, e) -> {
            send.run();
            return true;
        });
        row.addView(ui.iconButton(Ui.SEND, "Gönder", ui.accentText, send));
        col.addView(row, ui.wide(10));
        sheet("Sohbet: " + name, col, () -> chatLines = null);
        showChat();
    }

    private void showChat() {
        if (chatLines == null) return;
        chatSeen = chat.length();
        chatLines.removeAllViews();
        for (int i = 0; i < chat.length(); i++) {
            JSONArray l = chat.optJSONArray(i);
            boolean mine = l.optBoolean(0);
            TextView t = ui.label(l.optString(1), 15, mine ? Color.WHITE : ui.text, false);
            t.setPadding(ui.dp(12), ui.dp(9), ui.dp(12), ui.dp(9));
            t.setBackground(ui.box(mine ? ui.accent : 0xff252b37, 12, 0));
            t.setTextIsSelectable(true);
            LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT);
            p.gravity = mine ? Gravity.END : Gravity.START;
            p.topMargin = ui.dp(6);
            p.setMarginStart(ui.dp(mine ? 40 : 0));
            p.setMarginEnd(ui.dp(mine ? 0 : 40));
            chatLines.addView(t, p);
        }
        View s = (View) chatLines.getParent();
        s.post(() -> s.scrollTo(0, chatLines == null ? 0 : chatLines.getHeight()));
    }

    /** Ekranın çoğunu kaplayan pencere. */
    private void sheet(String title, View body, Runnable closed) {
        FrameLayout f = new FrameLayout(this);
        f.setPadding(ui.dp(18), ui.dp(12), ui.dp(18), ui.dp(4));
        f.addView(body, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
                getResources().getDisplayMetrics().heightPixels * 55 / 100));
        AlertDialog d = dialog().setTitle(title).setView(f).setPositiveButton("Kapat", null)
                .setOnDismissListener(x -> closed.run()).create();
        d.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        d.show();
    }

    // ---- Karşı bilgisayarın dosyaları ----

    private String files() {
        return view.phone ? "Karşı telefonun dosyaları" : "Karşı bilgisayarın dosyaları";
    }

    private void openFiles() {
        LinearLayout col = ui.column();
        LinearLayout head = ui.row();
        head.addView(ui.iconButton(Ui.UP, "Üst klasör", ui.text, () -> {
            if (parent != null) Core.list(session, parent);
        }));
        fileTitle = Ui.oneLine(ui.label("", 13, ui.muted, false));
        fileTitle.setEllipsize(android.text.TextUtils.TruncateAt.START);
        head.addView(fileTitle, ui.rest());
        col.addView(head);
        fileRows = ui.column();
        android.widget.ScrollView scroll = new android.widget.ScrollView(this);
        scroll.addView(fileRows);
        col.addView(scroll, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        sheet(files(), col, () -> fileRows = null);
        Core.list(session, folder);
    }

    private void showFiles(JSONObject l) throws JSONException {
        if (fileRows == null) return;
        ((View) fileRows.getParent()).scrollTo(0, 0);
        fileRows.removeAllViews();
        String path = l.getString("path");
        parent = l.isNull("parent") ? null : l.getString("parent");
        if (!l.isNull("error")) {
            folder = "";
            fileRows.addView(ui.label(l.getString("error"), 14, ui.red, false), ui.wide(12));
            return;
        }
        folder = path;
        fileTitle.setText(path.isEmpty() ? "Başlangıç yerleri" : path);
        JSONArray list = l.getJSONArray("entries");
        if (list.length() == 0) fileRows.addView(ui.label("Klasör boş", 14, ui.muted, false), ui.wide(12));
        // Telefonda binlerce satır işe yaramaz; en baştakiler gösterilir.
        int max = 500;
        for (int i = 0; i < Math.min(max, list.length()); i++) {
            JSONObject e = list.getJSONObject(i);
            boolean dir = e.getBoolean("dir");
            String file = e.getString("path"), title = e.getString("name");
            LinearLayout row = ui.row();
            row.setMinimumHeight(ui.dp(48));
            row.setBackground(ui.ripple(null, 10));
            row.addView(ui.icon(dir ? Ui.FOLDER : Ui.PAGE, 21, dir ? ui.accentText : ui.muted),
                    new LinearLayout.LayoutParams(ui.dp(40), ui.dp(48)));
            row.addView(Ui.oneLine(ui.label(title, 15, ui.text, false)), ui.rest());
            if (!dir) {
                row.addView(ui.label(android.text.format.Formatter.formatShortFileSize(this, e.getLong("size")), 12, ui.muted, false));
            }
            Runnable get = () -> Core.get(session, file);
            if (!path.isEmpty()) row.addView(ui.iconButton(Ui.DOWNLOAD, title + " indir", ui.muted, get));
            ui.button(row, dir ? () -> Core.list(session, file) : () ->
                    dialog().setMessage(title + " telefona indirilsin mi?").setNegativeButton("Vazgeç", null)
                            .setPositiveButton("İndir", (d, w) -> get.run()).show());
            fileRows.addView(row);
        }
        if (list.length() > max) {
            fileRows.addView(ui.label("Yalnızca ilk " + max + " öğe gösteriliyor", 13, ui.muted, false), ui.wide(12));
        }
    }

    private File inbox() {
        return new File(getCacheDir(), "gelen");
    }

    private AlertDialog.Builder dialog() {
        return new AlertDialog.Builder(this, R.style.DialogDark);
    }

    private void help() {
        if (view.phone) {
            dialog().setTitle("Dokunma hareketleri").setMessage(
                    "Parmağınız karşı telefona olduğu gibi geçer: dokunun, basılı tutun, kaydırın.\n\n"
                    + "Yakınlaştırma: iki parmakla kıstırın\n"
                    + "Geri, ana ekran ve son uygulamalar alttaki düğmelerdedir.\n\n"
                    + "Dokunmalar geçmiyorsa karşı telefonda Riva Desk > Bu telefon > Uzaktan dokunma kapalıdır.")
                    .setPositiveButton("Tamam", null).show();
            return;
        }
        dialog().setTitle("Dokunma hareketleri").setMessage(
                "Tıklama: bir kez dokunun\n"
                + "Sağ tık: uzun basın veya iki parmakla dokunun\n"
                + "Sürükleme: iki kez dokunup ikincisinde basılı tutun\n"
                + "Sayfa kaydırma: iki parmakla kaydırın\n"
                + "Yakınlaştırma: iki parmakla kıstırın\n\n"
                + "Araç çubuğundaki imleç düğmesi iki kip arasında geçiş yapar: parmağınız imleci kaydırır "
                + "ya da dokunduğunuz yere tıklanır.").setPositiveButton("Tamam", null).show();
    }

    private void askClose() {
        dialog().setMessage("Bağlantı kapatılsın mı?").setNegativeButton("Vazgeç", null)
                .setPositiveButton("Kapat", (d, w) -> finish()).show();
    }

    @Override
    public void onBackPressed() {
        if (overlay.getVisibility() == View.VISIBLE) finish();
        else askClose();
    }

    private void toast(String text) {
        Toast.makeText(this, text, Toast.LENGTH_LONG).show();
    }

    // ---- Oturum ----

    /** Yeni kare ya da durum gelince ekran yenilemesi ister: gelmezken telefon hiç uyanmaz. */
    private void watch() {
        try {
            while (true) {
                drawn.acquire();
                if (!Core.await(session)) return;
                runOnUiThread(this::ask);
            }
        } catch (InterruptedException e) {
            // Oturum bitti.
        }
    }

    private void ask() {
        if (running) Choreographer.getInstance().postFrameCallback(this);
        owed = !running;
        asked = running;
    }

    @Override
    public void doFrame(long t) {
        asked = false;
        String json = Core.poll(session);
        if (json != null) {
            try {
                update(new JSONObject(json));
            } catch (JSONException e) {
                throw new IllegalStateException(e);
            }
        }
        view.frame();
        drawn.release();
    }

    private final BroadcastReceiver saver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            if (modern) sendRate();
        }
    };

    /** Telefonun pil tasarrufu açıkken seçim ne olursa olsun yarı hızda. */
    private void sendRate() {
        int n = getSystemService(PowerManager.class).isPowerSaveMode() ? 30 : store.rate();
        if (n != sentRate) Core.rate(session, n);
        sentRate = n;
    }

    private void update(JSONObject s) throws JSONException {
        String state = s.getString("status");
        boolean active = state.equals("active");
        overlay.setVisibility(active ? View.GONE : View.VISIBLE);
        if (state.equals("ended")) {
            MainActivity.error = s.getString("why");
            finish();
            return;
        }
        status.setText(state.equals("waiting") ? "Karşı tarafın onayı bekleniyor…"
                : state.equals("reconnecting") ? "Bağlantı koptu, yeniden bağlanılıyor…" : "Bağlanılıyor…");
        detail.setText(state.equals("reconnecting") ? s.getString("why") : Ui.pretty(address));
        if (active) {
            name = s.optString("name");
            JSONArray m = s.optJSONArray("monitors");
            monitors = m == null ? 1 : m.length();
            if (!remembered) {
                remembered = true;
                view.phone = s.optString("os").equals("android");
                for (View v : computerKeys) v.setVisibility(view.phone ? View.GONE : View.VISIBLE);
                for (View v : phoneKeys) v.setVisibility(view.phone ? View.VISIBLE : View.GONE);
                boolean first = store.computers().isEmpty();
                store.remember(address, name, s.optString("os"));
                if (first) help();
            }
            String line = s.isNull("latency") ? name : name + " · " + s.getLong("latency") + " ms";
            if (!s.isNull("upload")) line = s.getString("upload") + " %" + Math.round(s.getDouble("progress") * 100);
            if (!s.isNull("download")) line = s.getString("download") + " %" + Math.round(s.getDouble("got") * 100);
            if (!line.contentEquals(info.getText())) info.setText(line);
        }
        // Her bağlantıda karşı taraf varsayılanlarla başlar; seçimleri yükle.
        if (active && !activeBefore && store.quality() != 1) Core.quality(session, store.quality());
        activeBefore = active;
        boolean was = modern;
        modern = s.getBoolean("modern");
        if (modern && !was) {
            if (store.limit() != 0) Core.limit(session, store.limit());
            sentRate = 0;
            sendRate();
            if (sound) Core.sound(session, true);
        }
        chat = s.getJSONArray("chat");
        if (chatLines != null) {
            if (chat.length() != chatSeen) showChat();
        } else if (chat.length() > chatSeen && !chat.getJSONArray(chat.length() - 1).getBoolean(0)) {
            openChat();
        }
        if (!s.isNull("listing")) showFiles(s.getJSONObject("listing"));
        JSONArray saved = s.getJSONArray("saved");
        for (int i = 0; i < saved.length(); i++) Keeper.keep(this, inbox(), new File(saved.getString(i)), t -> runOnUiThread(() -> toast(t)));
        JSONArray notes = s.getJSONArray("notices");
        for (int i = 0; i < notes.length(); i++) toast(notes.getString(i));
        if (!s.isNull("clipboard")) {
            clipReceived = s.getString("clipboard");
            clipboard.setPrimaryClip(ClipData.newPlainText("Riva Desk", clipReceived));
            clipSeen = clipStamp();
        }
    }

    // ---- Pano ----

    private long clipStamp() {
        ClipDescription d = clipboard.getPrimaryClipDescription();
        return d == null ? 0 : d.getTimestamp();
    }

    /** Oturum başladıktan sonra telefonda kopyalanan metni gönderir. */
    private void sendClip() {
        long now = clipStamp();
        if (now == clipSeen) return;
        clipSeen = now;
        ClipData c = clipboard.getPrimaryClip();
        if (c == null || c.getItemCount() == 0) return;
        CharSequence t = c.getItemAt(0).getText();
        if (t != null && !t.toString().equals(clipReceived)) Core.clipboard(t.toString());
    }

    @Override
    public void onWindowFocusChanged(boolean on) {
        super.onWindowFocusChanged(on);
        // Android panoyu yalnızca öndeki pencereye gösterir.
        if (on && session != 0) sendClip();
    }

    // ---- Dosya ----

    private File outbox() {
        return new File(getCacheDir(), "gonder");
    }

    private static void clean(File f) {
        File[] list = f.listFiles();
        if (list != null) for (File c : list) clean(c);
        f.delete();
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request != PICK_FILE || result != RESULT_OK || data == null) return;
        ClipData many = data.getClipData();
        if (many == null) {
            sendFile(data.getData());
            return;
        }
        for (int i = 0; i < many.getItemCount(); i++) sendFile(many.getItemAt(i).getUri());
    }

    private void sendFile(Uri uri) {
        toast("Dosya hazırlanıyor…");
        new Thread(() -> {
            String file = "dosya";
            try (Cursor c = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
                if (c != null && c.moveToFirst() && c.getString(0) != null) file = c.getString(0);
            }
            // Her dosya kendi klasöründe: aynı adlı iki seçim karışmasın.
            File dir = new File(outbox(), UUID.randomUUID().toString());
            File out = new File(dir, file.replaceAll("[/\\x00]", "_"));
            dir.mkdirs();
            try (InputStream in = getContentResolver().openInputStream(uri)) {
                if (in == null) throw new IOException("açılamadı");
                Files.copy(in, out.toPath());
                Core.file(session, out.getPath());
            } catch (IOException | SecurityException e) {
                runOnUiThread(() -> toast("Dosya okunamadı: " + e.getMessage()));
            }
        }).start();
    }

    private void screenshot() {
        Bitmap b = view.screen();
        if (b == null) return;
        Bitmap copy = b.copy(Bitmap.Config.ARGB_8888, false);
        ContentValues v = new ContentValues();
        v.put(MediaStore.Images.Media.DISPLAY_NAME, "Riva Desk " + System.currentTimeMillis() / 1000 + ".png");
        v.put(MediaStore.Images.Media.MIME_TYPE, "image/png");
        v.put(MediaStore.Images.Media.RELATIVE_PATH, "Pictures/Riva Desk");
        new Thread(() -> {
            String text = "Ekran görüntüsü galeriye kaydedildi";
            Uri u = getContentResolver().insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, v);
            try (OutputStream out = u == null ? null : getContentResolver().openOutputStream(u)) {
                if (out == null || !copy.compress(Bitmap.CompressFormat.PNG, 100, out)) throw new IOException();
            } catch (IOException e) {
                text = "Ekran görüntüsü kaydedilemedi";
            }
            String t = text;
            runOnUiThread(() -> toast(t));
        }).start();
    }

    // ---- Yaşam döngüsü ----

    @Override
    protected void onStart() {
        super.onStart();
        running = session != 0;
        if (running && owed) ask();
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (session == 0) return;
        running = false;
        Choreographer.getInstance().removeFrameCallback(this);
        owed |= asked;
        asked = false;
        view.release();
        if (!isFinishing()) keepPreview();
    }

    private void keepPreview() {
        if (session != 0 && remembered) store.keepPreview(address, view.screen());
    }

    /** Ana ekran bu etkinlik durmadan önce görünür; önizleme o ana hazır olmalı. */
    @Override
    public void finish() {
        keepPreview();
        super.finish();
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        if (session == 0) return;
        stopSound();
        unregisterReceiver(saver);
        Core.stop(session);
        watcher.interrupt();
        clean(outbox());
    }
}
