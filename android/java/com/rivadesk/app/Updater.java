package com.rivadesk.app;

import android.Manifest;
import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.os.Build;
import java.io.File;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import org.json.JSONException;
import org.json.JSONObject;

/** Uygulama içi güncelleme: arka planda yalnızca haber verir, kullanıcı isteyince indirir ve kurar. */
final class Updater {
    /** Bulunan yeni sürüm; yoksa null. */
    static volatile JSONObject found;
    /** -1: boşta, 0–100: iniyor, 101: kuruluyor. */
    static volatile int progress = -1;
    static volatile String error = "";
    private static volatile long last;

    private static final int JOB = 1;
    private static final String CHANNEL = "guncelleme";
    private static final long PERIOD = 12L * 3600 * 1000;

    static String version() {
        JSONObject f = found;
        return f == null ? "" : f.optString("version");
    }

    /** Ağ üzerinde bekler; arka plan iş parçacığında çağrılmalıdır. Hata metni ya da boş döner. */
    static String check(Context c) {
        Core.init(c.getApplicationContext());
        String r = Core.update();
        if (r.startsWith("!")) return r.substring(1);
        last = System.currentTimeMillis();
        try {
            found = r.isEmpty() ? null : new JSONObject(r);
        } catch (JSONException e) {
            return "Sürüm bilgisi okunamadı";
        }
        return "";
    }

    /** Uygulama açıkken: son denetimden bu yana yarım saat geçtiyse bakar. */
    static void checkQuietly(Activity a, Runnable done) {
        if (!new Store(a).updates() || System.currentTimeMillis() - last < 30 * 60 * 1000) return;
        last = System.currentTimeMillis();
        new Thread(() -> {
            check(a);
            if (found != null) a.runOnUiThread(done);
        }).start();
    }

    static void schedule(Context c) {
        JobScheduler js = c.getSystemService(JobScheduler.class);
        if (!new Store(c).updates()) {
            js.cancel(JOB);
        } else if (js.getPendingJob(JOB) == null) {
            js.schedule(new JobInfo.Builder(JOB, new ComponentName(c, Check.class))
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY).setPeriodic(PERIOD).build());
        }
    }

    /** Android 13 ve sonrasında bildirim izni bir kez istenir. */
    static void askPermission(Activity a) {
        Store s = new Store(a);
        if (Build.VERSION.SDK_INT < 33 || s.asked() || !s.updates()) return;
        s.asked(true);
        if (a.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
            a.requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 9);
    }

    /** Arka plan denetimi. */
    public static final class Check extends JobService {
        @Override
        public boolean onStartJob(JobParameters p) {
            new Thread(() -> {
                check(this);
                announce(this);
                jobFinished(p, false);
            }).start();
            return true;
        }

        @Override
        public boolean onStopJob(JobParameters p) {
            return false;
        }
    }

    /** Aynı sürüm için bir kez bildirir; uygulama açıksa haber zaten ekrandadır. */
    static void announce(Context c) {
        Store s = new Store(c);
        String v = version();
        if (v.isEmpty() || v.equals(s.seenUpdate())) return;
        s.seenUpdate(v);
        if (MainActivity.visible) return;
        NotificationManager nm = c.getSystemService(NotificationManager.class);
        nm.createNotificationChannel(
                new NotificationChannel(CHANNEL, "Güncellemeler", NotificationManager.IMPORTANCE_DEFAULT));
        Intent open = new Intent(c, MainActivity.class).putExtra("update", true).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        PendingIntent tap = PendingIntent.getActivity(c, 0, open,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        nm.notify(1, new Notification.Builder(c, CHANNEL).setSmallIcon(R.drawable.ic_notify).setColor(0xff2f5be7)
                .setContentTitle("Riva Desk " + v + " çıktı")
                .setContentText("Yenilikleri görmek ve güncellemek için dokunun.")
                .setAutoCancel(true).setContentIntent(tap).build());
    }

    /** İndirir, doğrular ve sistemin kurulum ekranını açar. */
    static void install(Context context) {
        JSONObject u = found;
        if (u == null || progress >= 0) return;
        Context c = context.getApplicationContext();
        JSONObject pack = u.optJSONObject("package");
        long size = pack.optLong("boyut", 1);
        progress = 0;
        error = "";
        File apk = new File(c.getCacheDir(), "guncelleme.apk");
        apk.delete();
        Thread watch = new Thread(() -> {
            while (progress >= 0 && progress <= 100) {
                progress = (int) Math.min(100, apk.length() * 100 / size);
                try {
                    Thread.sleep(200);
                } catch (InterruptedException e) {
                    return;
                }
            }
        });
        watch.start();
        new Thread(() -> {
            try {
                String e = Core.fetch(pack.toString(), apk.getPath());
                watch.interrupt();
                watch.join();
                if (!e.isEmpty()) throw new IOException(e);
                progress = 101;
                hand(c, apk);
            } catch (IOException | RuntimeException | InterruptedException e) {
                fail(e.getMessage() == null ? e.toString() : e.getMessage());
            } finally {
                apk.delete();
            }
        }).start();
    }

    private static void fail(String why) {
        error = why;
        progress = -1;
    }

    private static void hand(Context c, File apk) throws IOException {
        PackageInstaller pi = c.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams p =
                new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        p.setAppPackageName(c.getPackageName());
        p.setSize(apk.length());
        if (Build.VERSION.SDK_INT >= 31)
            p.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
        int id = pi.createSession(p);
        try (PackageInstaller.Session s = pi.openSession(id)) {
            try (OutputStream out = s.openWrite("RivaDesk.apk", 0, apk.length())) {
                Files.copy(apk.toPath(), out);
                s.fsync(out);
            }
            int flags = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
            s.commit(PendingIntent.getBroadcast(c, id, new Intent(c, Result.class), flags).getIntentSender());
        }
    }

    /** Kurulumun sonucu; onay gerekiyorsa sistemin ekranı açılır. */
    public static final class Result extends BroadcastReceiver {
        @Override
        public void onReceive(Context c, Intent i) {
            int st = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
            if (st == PackageInstaller.STATUS_PENDING_USER_ACTION) {
                Intent confirm = i.getParcelableExtra(Intent.EXTRA_INTENT);
                // Onay ekranından vazgeçilirse yeniden denenebilsin.
                progress = -1;
                if (confirm != null) c.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            } else if (st == PackageInstaller.STATUS_FAILURE_ABORTED) {
                fail("Kurulum iptal edildi");
            } else if (st != PackageInstaller.STATUS_SUCCESS) {
                String m = i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
                fail("Kurulamadı" + (m == null ? "" : ": " + m));
            }
        }
    }

    private Updater() {}
}
