package com.rivadesk.app;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.Outline;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewOutlineProvider;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.RadioButton;
import android.widget.RadioGroup;
import android.widget.ScrollView;
import android.widget.Switch;
import android.widget.TextView;
import java.util.List;

/** Ana ekran: adres ve parola, daha önce bağlanılan bilgisayarlar, ayarlar. */
public final class MainActivity extends Activity {
    /** Oturum ekranından dönen hata; bir kez gösterilir. */
    static String error;
    static volatile boolean visible;
    private boolean showUpdate;

    private Store store;
    private Ui ui;
    private EditText address, password;
    private TextView problem;
    private ScrollView scroll;
    /** "Bu telefon" sekmesi açık mı? */
    private boolean phone;
    private SharePanel panel;
    private String keepAddress = "", keepPassword = "";

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        store = new Store(this);
        if (saved != null) {
            keepAddress = saved.getString("address", "");
            phone = saved.getBoolean("phone");
        } else {
            showUpdate = getIntent().getBooleanExtra("update", false);
            phone = getIntent().getBooleanExtra("share", false);
        }
        Updater.schedule(this);
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        showUpdate = i.getBooleanExtra("update", false);
        if (i.getBooleanExtra("share", false)) phone = true;
    }

    @Override
    protected void onPause() {
        super.onPause();
        visible = false;
        Share.listener = null;
    }

    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        out.putString("address", address == null ? keepAddress : address.getText().toString());
        out.putBoolean("phone", phone);
    }

    @Override
    protected void onResume() {
        super.onResume();
        visible = true;
        Share.listener = this::shared;
        if (asked()) phone = true;
        build();
        // İzin, uygulama en az bir kez işe yaradıktan sonra istenir.
        if (!store.computers().isEmpty()) Updater.askPermission(this);
        if (showUpdate) {
            showUpdate = false;
            if (Updater.found != null) updateDialog();
            else checkNow();
        } else {
            Updater.checkQuietly(this, () -> {
                if (visible) build();
            });
        }
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        build();
    }

    private static boolean asked() {
        org.json.JSONObject s = Share.state;
        return s != null && !s.isNull("request");
    }

    /** Paylaşımın durumu değişti; istek geldiyse öne çıkar. */
    private void shared() {
        if (asked() && !phone) {
            phone = true;
            build();
            scroll.scrollTo(0, 0);
        } else if (phone) {
            panel.refresh();
            if (asked()) scroll.smoothScrollTo(0, 0);
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request == SharePanel.SCREEN && result == RESULT_OK && data != null) Share.start(this, result, data);
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        if (request == SharePanel.PERMISSIONS && panel != null) panel.capture();
    }

    private void build() {
        if (address != null) {
            keepAddress = address.getText().toString();
            keepPassword = password.getText().toString();
        }
        ui = new Ui(this, Ui.dark(this, store.theme()));
        LinearLayout page = ui.column();
        page.setPadding(ui.dp(20), ui.dp(16), ui.dp(20), ui.dp(28));

        LinearLayout head = ui.row();
        ImageView logo = new ImageView(this);
        logo.setImageDrawable(getDrawable(R.drawable.ic_front));
        logo.setBackground(ui.box(ui.accent, 10, 0));
        logo.setScaleX(1);
        logo.setScaleType(ImageView.ScaleType.CENTER_CROP);
        int pad = -ui.dp(9);
        logo.setPadding(pad, pad, pad, pad);
        head.addView(logo, new LinearLayout.LayoutParams(ui.dp(38), ui.dp(38)));
        TextView name = ui.label("Riva Desk", 20, ui.text, true);
        name.setPadding(ui.dp(12), 0, 0, 0);
        head.addView(name, ui.rest());
        head.addView(ui.iconButton(Ui.SETTINGS, "Ayarlar", ui.muted, this::settings));
        page.addView(head);

        if (Updater.found != null) {
            page.addView(ui.action("Riva Desk " + Updater.version() + " hazır, güncelle", true, this::updateDialog), ui.wide(16));
        }
        page.addView(tabs(), ui.wide(18));
        panel = phone ? new SharePanel(this, ui, page) : null;
        if (!phone) connection(page);
        else address = password = null;

        // Geniş ekranda (tablet, yatay) içerik ortalanır.
        FrameLayout center = new FrameLayout(this);
        int max = ui.dp(720), width = getResources().getDisplayMetrics().widthPixels;
        center.addView(page, new FrameLayout.LayoutParams(width > max ? max : ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER_HORIZONTAL));
        scroll = new ScrollView(this);
        scroll.setBackgroundColor(ui.bg);
        scroll.setClipToPadding(false);
        scroll.addView(center);
        setContentView(scroll);
        bars(scroll);
    }

    private View tabs() {
        LinearLayout row = ui.row();
        row.setBackground(ui.box(ui.dark ? 0xff191d26 : 0xffe6eaf2, 14, 0));
        row.setPadding(ui.dp(4), ui.dp(4), ui.dp(4), ui.dp(4));
        for (int i = 0; i < 2; i++) {
            boolean second = i == 1, on = second == phone;
            LinearLayout t = ui.row();
            t.setGravity(Gravity.CENTER);
            t.setMinimumHeight(ui.dp(44));
            int color = on ? ui.accentText : ui.muted;
            t.addView(ui.icon(second ? Ui.PHONE : Ui.MONITOR, 19, color));
            TextView name = ui.label(second ? "Bu telefon" : "Bağlan", 15, color, true);
            name.setPadding(ui.dp(8), 0, 0, 0);
            t.addView(name);
            t.setBackground(ui.ripple(on ? ui.box(ui.dark ? 0xff2a303d : 0xffffffff, 11, 0) : null, 11));
            t.setContentDescription(name.getText());
            ui.button(t, () -> {
                if (phone == second) return;
                phone = second;
                build();
            });
            t.setSelected(on);
            row.addView(t, ui.rest());
        }
        return row;
    }

    private void connection(LinearLayout page) {
        page.addView(ui.label("Bağlan", 24, ui.text, true), ui.wide(20));
        page.addView(ui.label("Karşı bilgisayarda ya da telefonda görünen adresi ve parolayı yazın.", 15, ui.muted, false), ui.wide(8));
        page.addView(form(), ui.wide(16));

        List<Store.Computer> list = store.computers();
        if (list.isEmpty()) {
            page.addView(ui.label("Nasıl çalışır?", 18, ui.text, true), ui.wide(28));
            step(page, "1", "Karşı tarafta Riva Desk'i açın", "Telefonsa oradaki Bu telefon sekmesinden paylaşımı başlatın.");
            step(page, "2", "Adresi ve parolayı yazın", "Ana ekrandaki mavi kartta yazarlar.");
            step(page, "3", "Karşı tarafta isteği kabul edin", "Ekranı telefonunuzda açılır.");
        } else {
            page.addView(ui.label("Cihazlarım", 18, ui.text, true), ui.wide(28));
            computers(page, list);
        }
    }

    /** Sistem çubuklarının rengi ve içeriğin altlarında kalmaması. */
    private void bars(View root) {
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            int light = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                    | android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            root.post(() -> {
                if (root.getWindowInsetsController() != null)
                    root.getWindowInsetsController().setSystemBarsAppearance(ui.dark ? 0 : light, light);
            });
            root.setOnApplyWindowInsetsListener((v, in) -> {
                android.graphics.Insets i = in.getInsets(WindowInsets.Type.systemBars()
                        | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                return WindowInsets.CONSUMED;
            });
            root.requestApplyInsets();
        } else {
            int light = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            root.setSystemUiVisibility(ui.dark ? 0 : light);
        }
        if (Build.VERSION.SDK_INT < 35) {
            getWindow().setStatusBarColor(ui.bg);
            getWindow().setNavigationBarColor(ui.bg);
        }
    }

    private View form() {
        LinearLayout card = ui.card();
        address = ui.input("123 456 789 veya 192.168.1.20", keepAddress, false);
        address.setContentDescription("Adres");
        address.setImeOptions(EditorInfo.IME_ACTION_NEXT);
        card.addView(address, ui.wide(0));

        FrameLayout line = new FrameLayout(this);
        password = ui.input("Parola", keepPassword, true);
        password.setPadding(ui.dp(14), 0, ui.dp(52), 0);
        password.setImeOptions(EditorInfo.IME_ACTION_GO);
        password.setOnEditorActionListener((v, id, e) -> {
            connect();
            return true;
        });
        line.addView(password, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(50)));
        TextView[] eye = new TextView[1];
        eye[0] = ui.iconButton(Ui.EYE, "Parolayı göster veya gizle", ui.muted, () -> {
            boolean hidden = (password.getInputType() & InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD)
                    != InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD;
            int kind = hidden ? InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD : InputType.TYPE_TEXT_VARIATION_PASSWORD;
            android.graphics.Typeface font = password.getTypeface();
            password.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS | kind);
            password.setTypeface(font);
            password.setSelection(password.length());
            eye[0].setText(String.valueOf(hidden ? Ui.EYE_OFF : Ui.EYE));
        });
        line.addView(eye[0], new FrameLayout.LayoutParams(ui.dp(48), ui.dp(48), Gravity.END | Gravity.CENTER_VERTICAL));
        card.addView(line, ui.wide(12));
        card.addView(ui.action("Bağlan", true, this::connect), ui.wide(14));

        problem = ui.label("", 14, ui.red, false);
        problem.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        card.addView(problem, ui.wide(12));
        show(error);
        error = null;
        return card;
    }

    private void show(String text) {
        problem.setText(text);
        problem.setVisibility(text == null || text.isEmpty() ? View.GONE : View.VISIBLE);
    }

    private void step(LinearLayout page, String n, String name, String text) {
        LinearLayout row = ui.row();
        TextView dot = ui.label(n, 15, ui.accentText, true);
        dot.setGravity(Gravity.CENTER);
        dot.setBackground(ui.box(ui.accentSoft, 18, 0));
        row.addView(dot, new LinearLayout.LayoutParams(ui.dp(36), ui.dp(36)));
        LinearLayout col = ui.column();
        col.setPadding(ui.dp(14), 0, 0, 0);
        col.addView(ui.label(name, 15, ui.text, true));
        col.addView(ui.label(text, 14, ui.muted, false), ui.wide(4));
        row.addView(col, ui.rest());
        page.addView(row, ui.wide(16));
    }

    private void computers(LinearLayout page, List<Store.Computer> list) {
        int cols = getResources().getDisplayMetrics().widthPixels >= ui.dp(560) ? 2 : 1;
        LinearLayout line = null;
        for (int i = 0; i < list.size(); i++) {
            if (i % cols == 0) {
                line = new LinearLayout(this);
                page.addView(line, ui.wide(12));
            }
            LinearLayout.LayoutParams p = ui.rest();
            if (i % cols > 0) p.leftMargin = ui.dp(12);
            line.addView(computer(list.get(i)), p);
        }
        for (int i = list.size(); i % cols != 0; i++) {
            LinearLayout.LayoutParams p = ui.rest();
            p.leftMargin = ui.dp(12);
            line.addView(new View(this), p);
        }
    }

    private View computer(Store.Computer c) {
        LinearLayout card = ui.column();
        card.setBackground(ui.ripple(ui.box(ui.card, 16, ui.line), 16));
        card.setClipToOutline(true);
        Bitmap shot = store.preview(c.address);
        if (shot != null) {
            ImageView img = new ImageView(this);
            img.setImageBitmap(shot);
            img.setScaleType(ImageView.ScaleType.CENTER_CROP);
            // Yalnızca üst köşeler yuvarlak.
            img.setOutlineProvider(new ViewOutlineProvider() {
                @Override
                public void getOutline(View v, Outline o) {
                    o.setRoundRect(0, 0, v.getWidth(), v.getHeight() + ui.dp(16), ui.dp(16));
                }
            });
            img.setClipToOutline(true);
            LinearLayout.LayoutParams p =
                    new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(150));
            p.setMargins(ui.dp(1), ui.dp(1), ui.dp(1), 0);
            card.addView(img, p);
        }
        LinearLayout row = ui.row();
        row.setPadding(ui.dp(14), ui.dp(10), ui.dp(4), ui.dp(10));
        TextView os = ui.icon(Ui.os(c.os), 22, ui.accentText);
        os.setBackground(ui.box(ui.accentSoft, 12, 0));
        row.addView(os, new LinearLayout.LayoutParams(ui.dp(42), ui.dp(42)));
        LinearLayout col = ui.column();
        col.setPadding(ui.dp(12), 0, ui.dp(4), 0);
        col.addView(Ui.oneLine(ui.label(c.title(), 16, ui.text, true)));
        col.addView(Ui.oneLine(ui.label(Ui.pretty(c.address) + " · " + Ui.ago(c.last), 13, ui.muted, false)), ui.wide(4));
        row.addView(col, ui.rest());
        TextView[] more = new TextView[1];
        more[0] = ui.iconButton(Ui.DOTS, c.title() + " seçenekleri", ui.muted, () -> menu(more[0], c));
        row.addView(more[0]);
        card.addView(row);
        ui.button(card, () -> {
            address.setText(Ui.pretty(c.address));
            show(null);
            scroll.smoothScrollTo(0, 0);
            password.requestFocus();
            getSystemService(android.view.inputmethod.InputMethodManager.class).showSoftInput(password, 0);
        });
        card.setContentDescription(c.title());
        return card;
    }

    private void menu(View at, Store.Computer c) {
        PopupMenu m = new PopupMenu(this, at);
        m.getMenu().add("Yeniden adlandır").setOnMenuItemClickListener(i -> {
            EditText e = ui.input("Örneğin: Annemin bilgisayarı", c.title(), false);
            e.setSelection(e.length());
            dialog("Yeniden adlandır", e, "Kaydet", () -> {
                store.rename(c.address, e.getText().toString());
                build();
            });
            return true;
        });
        m.getMenu().add("Listeden kaldır").setOnMenuItemClickListener(i -> {
            store.forget(c.address);
            build();
            return true;
        });
        m.show();
    }

    private void dialog(String title, View body, String ok, Runnable done) {
        FrameLayout f = new FrameLayout(this);
        f.setPadding(ui.dp(22), ui.dp(14), ui.dp(22), ui.dp(4));
        f.addView(body);
        new AlertDialog.Builder(this, ui.dark ? R.style.DialogDark : R.style.DialogLight).setTitle(title).setView(f)
                .setNegativeButton("Vazgeç", null).setPositiveButton(ok, (d, w) -> done.run()).show();
    }

    private void settings() {
        LinearLayout col = ui.column();
        col.addView(ui.label("Aktarıcı sunucu", 15, ui.text, true));
        col.addView(ui.label("Gerekmez, boş bırakın. Kendi sunucunuzu kullanacaksanız bilgisayara da yazın.", 13, ui.muted, false), ui.wide(4));
        EditText relay = ui.input("ornek.com", store.relay(), false);
        relay.setInputType(relay.getInputType() | InputType.TYPE_TEXT_VARIATION_URI);
        col.addView(relay, ui.wide(10));

        col.addView(ui.label("Tema", 15, ui.text, true), ui.wide(20));
        RadioGroup theme = new RadioGroup(this);
        theme.setOrientation(LinearLayout.HORIZONTAL);
        String[] names = {"Sistem", "Koyu", "Açık"};
        for (int i = 0; i < names.length; i++) {
            RadioButton r = new RadioButton(this);
            r.setId(100 + i);
            r.setText(names[i]);
            r.setTextColor(ui.text);
            r.setMinHeight(ui.dp(48));
            r.setPadding(ui.dp(4), 0, ui.dp(14), 0);
            theme.addView(r);
        }
        theme.check(100 + store.theme());
        col.addView(theme, ui.wide(2));

        Switch shots = new Switch(this);
        shots.setText("Ekran önizlemelerini bu telefonda sakla");
        shots.setTextColor(ui.text);
        shots.setMinHeight(ui.dp(48));
        shots.setChecked(store.previews());
        col.addView(shots, ui.wide(10));
        Switch news = new Switch(this);
        news.setText("Yeni sürüm çıkınca haber ver");
        news.setTextColor(ui.text);
        news.setMinHeight(ui.dp(48));
        news.setChecked(store.updates());
        col.addView(news, ui.wide(4));
        col.addView(ui.action("Güncellemeleri denetle", false, this::checkNow), ui.wide(8));
        String version = "";
        try {
            version = getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (android.content.pm.PackageManager.NameNotFoundException e) {
            android.util.Log.w("rivadesk", e);
        }
        col.addView(ui.label("Riva Desk " + version + " · Bağlantılar uçtan uca şifrelidir", 12, ui.muted, false), ui.wide(12));
        ScrollView s = new ScrollView(this);
        s.addView(col);
        dialog("Ayarlar", s, "Kaydet", () -> {
            store.relay(relay.getText().toString());
            store.theme(theme.getCheckedRadioButtonId() - 100);
            if (shots.isChecked() != store.previews()) store.previews(shots.isChecked());
            store.updates(news.isChecked());
            Updater.schedule(this);
            build();
        });
    }

    private void toast(String text) {
        android.widget.Toast.makeText(this, text, android.widget.Toast.LENGTH_LONG).show();
    }

    private void checkNow() {
        toast("Denetleniyor…");
        new Thread(() -> {
            String e = Updater.check(this);
            runOnUiThread(() -> {
                if (isDestroyed()) return;
                if (!e.isEmpty()) toast(e);
                else if (Updater.found == null) toast("En yeni sürümü kullanıyorsunuz");
                else {
                    build();
                    updateDialog();
                }
            });
        }).start();
    }

    private void updateDialog() {
        org.json.JSONObject u = Updater.found;
        if (u == null) return;
        StringBuilder t = new StringBuilder();
        org.json.JSONArray list = u.optJSONArray("releases");
        for (int i = 0; list != null && i < list.length(); i++) {
            org.json.JSONObject one = list.optJSONObject(i);
            if (list.length() > 1) t.append(one.optString("surum")).append('\n');
            org.json.JSONArray notes = one.optJSONArray("notlar");
            for (int k = 0; notes != null && k < notes.length(); k++) t.append("• ").append(notes.optString(k)).append('\n');
            t.append('\n');
        }
        long mb = Math.round(u.optJSONObject("package").optLong("boyut") / 1e6);
        t.append("İndirme boyutu ").append(mb).append(" MB. Ayarlarınız ve listeniz aynen kalır.");
        new AlertDialog.Builder(this, ui.dark ? R.style.DialogDark : R.style.DialogLight)
                .setTitle("Riva Desk " + Updater.version()).setMessage(t.toString())
                .setNegativeButton("Sonra", null).setPositiveButton("Güncelle", (d, w) -> install()).show();
    }

    private void install() {
        Updater.install(this);
        LinearLayout col = ui.column();
        android.widget.ProgressBar bar =
                new android.widget.ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        TextView text = ui.label("İndiriliyor…", 14, ui.muted, false);
        col.addView(bar, ui.wide(4));
        col.addView(text, ui.wide(10));
        FrameLayout f = new FrameLayout(this);
        f.setPadding(ui.dp(22), ui.dp(14), ui.dp(22), ui.dp(10));
        f.addView(col);
        AlertDialog d = new AlertDialog.Builder(this, ui.dark ? R.style.DialogDark : R.style.DialogLight)
                .setTitle("Güncelleniyor").setView(f).setPositiveButton("Gizle", null).show();
        f.post(new Runnable() {
            @Override
            public void run() {
                if (isDestroyed() || !d.isShowing()) return;
                int p = Updater.progress;
                bar.setIndeterminate(p > 100);
                bar.setProgress(Math.max(0, p));
                text.setText(p > 100 ? "Kuruluyor…" : "İndiriliyor… %" + Math.max(0, p));
                if (p < 0) {
                    d.dismiss();
                    if (!Updater.error.isEmpty()) toast(Updater.error);
                    return;
                }
                f.postDelayed(this, 200);
            }
        });
    }

    private void connect() {
        String a = Core.check(address.getText().toString());
        String p = password.getText().toString().trim();
        if (a.startsWith("!")) {
            show(a.substring(1));
            address.requestFocus();
            return;
        }
        if (p.isEmpty()) {
            show("Parolayı yazın");
            password.requestFocus();
            return;
        }
        show(null);
        password.setText("");
        getSystemService(android.view.inputmethod.InputMethodManager.class)
                .hideSoftInputFromWindow(password.getWindowToken(), 0);
        startActivity(new Intent(this, SessionActivity.class).putExtra("address", a).putExtra("password", p));
    }
}
