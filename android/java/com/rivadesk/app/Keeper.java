package com.rivadesk.app;

import android.content.ContentValues;
import android.content.Context;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.MediaStore;
import java.io.File;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.function.Consumer;

/** İnen dosyaları kullanıcının göreceği yere taşır. */
final class Keeper {
    /** `f`yi İndirilenler > Riva Desk klasörüne taşır, `inbox` altındaki klasörler korunur. `done` sonucu söyler. */
    static void keep(Context c, File inbox, File f, Consumer<String> done) {
        new Thread(() -> {
            String sub = inbox.toPath().relativize(f.toPath().getParent()).toString();
            String text;
            try {
                if (Build.VERSION.SDK_INT >= 29) {
                    ContentValues v = new ContentValues();
                    v.put(MediaStore.Downloads.DISPLAY_NAME, f.getName());
                    v.put(MediaStore.Downloads.RELATIVE_PATH, "Download/Riva Desk/" + sub);
                    Uri u = c.getContentResolver().insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v);
                    try (OutputStream out = u == null ? null : c.getContentResolver().openOutputStream(u)) {
                        if (out == null) throw new IOException("yazılamadı");
                        Files.copy(f.toPath(), out);
                    }
                    text = f.getName() + " İndirilenler > Riva Desk klasörüne kaydedildi";
                } else {
                    File dir = new File(c.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), sub);
                    dir.mkdirs();
                    File to = new File(dir, f.getName());
                    Files.copy(f.toPath(), to.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
                    text = "Kaydedildi: " + to;
                }
            } catch (IOException | RuntimeException e) {
                android.util.Log.w("rivadesk", "dosya taşınamadı", e);
                text = f.getName() + " kaydedilemedi: " + e.getMessage();
            }
            f.delete();
            done.accept(text);
        }).start();
    }

    private Keeper() {}
}
