package com.rivadesk.app;

import android.content.Context;
import android.content.SharedPreferences;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.os.Build;
import android.provider.Settings;
import java.io.File;
import java.io.FileOutputStream;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Telefonda saklanan ayarlar, bilgisayar listesi ve önizlemeler. Parolalar saklanmaz. */
final class Store {
    static final class Computer {
        String address = "", name = "", alias = "", os = "";
        long last;

        String title() {
            if (!alias.isEmpty()) return alias;
            return name.isEmpty() ? Ui.pretty(address) : name;
        }
    }

    private static final int LIMIT = 24;
    private final SharedPreferences prefs;
    private final File shots;

    Store(Context c) {
        prefs = c.getSharedPreferences("ayarlar", Context.MODE_PRIVATE);
        shots = new File(c.getFilesDir(), "onizleme");
    }

    /** Karşı tarafta görünen ad. */
    static String device(Context c) {
        String n = Settings.Global.getString(c.getContentResolver(), Settings.Global.DEVICE_NAME);
        return n == null || n.isEmpty() ? Build.MODEL : n;
    }

    String relay() { return prefs.getString("relay", ""); }
    void relay(String v) { prefs.edit().putString("relay", v.trim()).apply(); }
    boolean previews() { return prefs.getBoolean("previews", true); }
    /** 0: sistem, 1: koyu, 2: açık */
    int theme() { return prefs.getInt("theme", 0); }
    void theme(int v) { prefs.edit().putInt("theme", v).apply(); }
    /** Doğrudan dokunma mı, dokunmatik yüzey mi? */
    boolean direct() { return prefs.getBoolean("direct", false); }
    void direct(boolean v) { prefs.edit().putBoolean("direct", v).apply(); }

    /**
     * Son seçilen çözünürlük sınırı ve kalite; yeni oturumlar bununla açılır. Telefon ekranı
     * 1080 pikselden fazlasını gösteremez: hiç seçilmediyse fazlası boşuna inip çözülmez.
     */
    int limit() { return prefs.getInt("limit", 1080); }
    void limit(int v) { prefs.edit().putInt("limit", v).apply(); }
    /** İstenen en yüksek kare hızı; 0: sınırsız. */
    int rate() { return prefs.getInt("rate", 0); }
    void rate(int v) { prefs.edit().putInt("rate", v).apply(); }
    int quality() { return prefs.getInt("quality", 1); }
    void quality(int v) { prefs.edit().putInt("quality", v).apply(); }
    boolean updates() { return prefs.getBoolean("updates", true); }
    void updates(boolean v) { prefs.edit().putBoolean("updates", v).apply(); }
    /** Bildirimi gösterilmiş son sürüm. */
    String seenUpdate() { return prefs.getString("seenUpdate", ""); }
    void seenUpdate(String v) { prefs.edit().putString("seenUpdate", v).apply(); }
    /** Ses izni bir kez sorulur; istemeyen her paylaşımda yeniden görmez. */
    boolean askedSound() { return prefs.getBoolean("askedSound", false); }
    void askedSound(boolean v) { prefs.edit().putBoolean("askedSound", v).apply(); }
    boolean asked() { return prefs.getBoolean("asked", false); }
    void asked(boolean v) { prefs.edit().putBoolean("asked", v).apply(); }

    void previews(boolean on) {
        prefs.edit().putBoolean("previews", on).apply();
        File[] files = on ? null : shots.listFiles();
        if (files != null) for (File f : files) f.delete();
    }

    List<Computer> computers() {
        List<Computer> out = new ArrayList<>();
        try {
            JSONArray a = new JSONArray(prefs.getString("computers", "[]"));
            for (int i = 0; i < a.length(); i++) {
                JSONObject o = a.getJSONObject(i);
                Computer c = new Computer();
                c.address = o.getString("address");
                c.name = o.optString("name");
                c.alias = o.optString("alias");
                c.os = o.optString("os");
                c.last = o.optLong("last");
                out.add(c);
            }
        } catch (JSONException e) {
            android.util.Log.w("rivadesk", "liste okunamadı", e);
        }
        return out;
    }

    private void save(List<Computer> list) {
        JSONArray a = new JSONArray();
        try {
            for (Computer c : list) {
                a.put(new JSONObject().put("address", c.address).put("name", c.name).put("alias", c.alias)
                        .put("os", c.os).put("last", c.last));
            }
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
        prefs.edit().putString("computers", a.toString()).apply();
    }

    void remember(String address, String name, String os) {
        List<Computer> list = computers();
        Computer c = new Computer();
        for (Computer o : list) if (o.address.equals(address)) c = o;
        list.remove(c);
        c.address = address;
        c.name = name;
        c.os = os;
        c.last = System.currentTimeMillis();
        list.add(0, c);
        while (list.size() > LIMIT) shot(list.remove(LIMIT).address).delete();
        save(list);
    }

    void rename(String address, String alias) {
        List<Computer> list = computers();
        for (Computer c : list) if (c.address.equals(address)) c.alias = alias.trim();
        save(list);
    }

    void forget(String address) {
        List<Computer> list = computers();
        list.removeIf(c -> c.address.equals(address));
        shot(address).delete();
        save(list);
    }

    private File shot(String address) {
        try {
            byte[] h = MessageDigest.getInstance("SHA-256").digest(address.getBytes(StandardCharsets.UTF_8));
            return new File(shots, String.format("%064x", new BigInteger(1, h)).substring(0, 24) + ".png");
        } catch (java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }

    Bitmap preview(String address) {
        return previews() ? BitmapFactory.decodeFile(shot(address).getPath()) : null;
    }

    void keepPreview(String address, Bitmap screen) {
        if (!previews() || screen == null) return;
        int w = Math.min(560, screen.getWidth());
        Bitmap small = Bitmap.createScaledBitmap(screen, w, Math.max(1, screen.getHeight() * w / screen.getWidth()), true);
        shots.mkdirs();
        try (FileOutputStream out = new FileOutputStream(shot(address))) {
            small.compress(Bitmap.CompressFormat.PNG, 100, out);
        } catch (java.io.IOException e) {
            android.util.Log.w("rivadesk", "önizleme kaydedilemedi", e);
        }
    }
}
