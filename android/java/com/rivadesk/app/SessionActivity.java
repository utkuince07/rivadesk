package com.rivadesk.app;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.ContentValues;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.provider.Settings;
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
    private final TextView[] modKeys = new TextView[3];
    private boolean running, remembered;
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

        String device = Settings.Global.getString(getContentResolver(), Settings.Global.DEVICE_NAME);
        Core.init(getApplicationContext());
        session = Core.start(address, password, store.relay(), device == null || device.isEmpty() ? Build.MODEL : device);
        build();
        view.session = session;
        view.direct = store.direct();
        showMode();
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
        row.addView(ui.iconButton(Ui.COMMAND, "Özel tuşlar", ui.text, () ->
                keyRow.setVisibility(keyRow.getVisibility() == View.VISIBLE ? View.GONE : View.VISIBLE)));
        modeButton = ui.iconButton(Ui.TAP, "", ui.text, () -> {
            view.direct = !view.direct;
            store.direct(view.direct);
            showMode();
            toast(view.direct ? "Doğrudan dokunma: dokunduğunuz yere tıklanır"
                    : "Dokunmatik yüzey: parmağınız imleci kaydırır");
        });
        row.addView(modeButton);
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
        SubMenu q = m.getMenu().addSubMenu("Görüntü kalitesi");
        String[] names = {"Hızlı (yavaş bağlantı)", "Dengeli", "En iyi"};
        for (int i = 0; i < 3; i++) {
            int n = i;
            on(q, names[i], () -> Core.quality(session, n));
        }
        if (monitors > 1) {
            SubMenu s = m.getMenu().addSubMenu("Ekran değiştir");
            for (int i = 0; i < monitors; i++) {
                int n = i;
                on(s, "Ekran " + (i + 1), () -> Core.monitor(session, n));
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

    private AlertDialog.Builder dialog() {
        return new AlertDialog.Builder(this, R.style.DialogDark);
    }

    private void help() {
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

    @Override
    public void doFrame(long t) {
        if (!running) return;
        String json = Core.poll(session);
        if (json != null) {
            try {
                update(new JSONObject(json));
            } catch (JSONException e) {
                throw new IllegalStateException(e);
            }
            view.frame();
        }
        if (!isFinishing()) Choreographer.getInstance().postFrameCallback(this);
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
                boolean first = store.computers().isEmpty();
                store.remember(address, name, s.optString("os"));
                if (first) help();
            }
            String line = s.isNull("latency") ? name : name + " · " + s.getLong("latency") + " ms";
            if (!s.isNull("upload")) line = s.getString("upload") + " %" + Math.round(s.getDouble("progress") * 100);
            if (!line.contentEquals(info.getText())) info.setText(line);
        }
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
        if (running) Choreographer.getInstance().postFrameCallback(this);
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (session == 0) return;
        running = false;
        Choreographer.getInstance().removeFrameCallback(this);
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
        Core.stop(session);
        clean(outbox());
    }
}
