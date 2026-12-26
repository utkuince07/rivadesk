package com.rivadesk.app;

import android.Manifest;
import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.content.res.Configuration;
import android.graphics.PixelFormat;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.AudioFormat;
import android.media.AudioPlaybackCaptureConfiguration;
import android.media.AudioRecord;
import android.media.Image;
import android.media.ImageReader;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
import android.util.DisplayMetrics;
import android.view.Display;
import java.io.File;
import org.json.JSONException;
import org.json.JSONObject;

/** Bu telefonun ekranını paylaşır: ekran karelerini çekirdeğe verir, çekirdekten gelen işleri yapar. */
public final class Share extends Service {
    /** Paylaşım açıkken hizmetin kendisi. */
    static volatile Share live;
    /** Çekirdeğin son bildirdiği durum; paylaşım kapalıysa null. */
    static volatile JSONObject state;
    /** Durum değişince ana iş parçacığında çalışır. */
    static Runnable listener;

    private static final String CODE = "code", DATA = "data", DO = "do";
    private static final String ACCEPT = "accept", REJECT = "reject", KICK = "kick", STOP = "stop";
    private static final String CHANNEL = "paylasim", CALLS = "istek";
    private static final int SHARING = 2, CALL = 3, CHAT = 4;
    /** Bundan büyük ekranlar küçültülerek yakalanır: telefon da hat da yorulmasın. */
    private static final int MAX_SHORT = 1080, SAVING_SHORT = 720;

    private final Handler main = new Handler(Looper.getMainLooper());
    private HandlerThread frames;
    private Handler frameHandler;
    private MediaProjection projection;
    private VirtualDisplay display;
    private ImageReader reader;
    private int width, height;
    private volatile boolean watched;
    /** Karşı tarafın istediği en büyük kısa kenar; 0: sınırsız. */
    private int wanted;
    /** Telefonun pil tasarrufu açık: görüntü daha küçük ve yarı hızda gider. */
    private volatile boolean saving;
    private volatile boolean on;
    private Tap tap;
    private PowerManager.WakeLock awake, bright;
    private boolean calling, busy;
    private int chatSeen;

    static void start(Context c, int code, Intent data) {
        c.startForegroundService(new Intent(c, Share.class).putExtra(CODE, code).putExtra(DATA, data));
    }

    static void stop(Context c) {
        c.stopService(new Intent(c, Share.class));
    }

    /** Kaydedilen dosyaların doğrudan yazılabildiği, klasörlerin gösterilebildiği izin. */
    static boolean storage(Context c) {
        if (Build.VERSION.SDK_INT >= 30) return Environment.isExternalStorageManager();
        return c.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED;
    }

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }

    @Override
    public int onStartCommand(Intent i, int flags, int id) {
        String what = i == null ? STOP : i.getStringExtra(DO);
        if (what == null) {
            begin(i);
        } else if (what.equals(ACCEPT) || what.equals(REJECT)) {
            Core.hostAnswer(what.equals(ACCEPT));
        } else if (what.equals(KICK)) {
            Core.hostKick();
        } else {
            stopSelf();
        }
        return START_NOT_STICKY;
    }

    // ---- Başlatma ve bitirme ----

    @SuppressWarnings("deprecation")
    private void begin(Intent i) {
        channels();
        // Android 14: önce bu türde öne çıkılır, sonra ekran izni kullanılır.
        Notification n = sharing();
        try {
            if (Build.VERSION.SDK_INT >= 29) startForeground(SHARING, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION);
            else startForeground(SHARING, n);
        } catch (RuntimeException e) {
            fail(e);
            return;
        }
        if (on) return;
        try {
            Intent data = Build.VERSION.SDK_INT >= 33 ? i.getParcelableExtra(DATA, Intent.class) : i.getParcelableExtra(DATA);
            projection = getSystemService(MediaProjectionManager.class).getMediaProjection(i.getIntExtra(CODE, 0), data);
            if (projection == null) throw new IllegalStateException("izin verilmedi");
            projection.registerCallback(new MediaProjection.Callback() {
                @Override
                public void onStop() {
                    // Kullanıcı sistem menüsünden durdurdu ya da ekran kilitlendi (Android 15).
                    if (on) toast("Ekran paylaşımı durdu");
                    stopSelf();
                }
            }, main);
            frames = new HandlerThread("ekran");
            frames.start();
            frameHandler = new Handler(frames.getLooper());
            saving = getSystemService(PowerManager.class).isPowerSaveMode();
            measure();
            display = projection.createVirtualDisplay("Riva Desk", width, height, getResources().getDisplayMetrics().densityDpi,
                    DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, null, null, null);
        } catch (RuntimeException e) {
            fail(e);
            return;
        }
        getSystemService(DisplayManager.class).registerDisplayListener(turns, main);
        PowerManager pm = getSystemService(PowerManager.class);
        awake = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "rivadesk:paylasim");
        awake.setReferenceCounted(false);
        rest();
        registerReceiver(saver, new IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED));
        bright = pm.newWakeLock(PowerManager.SCREEN_DIM_WAKE_LOCK | PowerManager.ACQUIRE_CAUSES_WAKEUP, "rivadesk:oturum");

        on = true;
        live = this;
        Core.init(getApplicationContext());
        boolean open = storage(this);
        File to = open ? new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Riva Desk")
                : inbox();
        Core.hostStart(getFilesDir().getPath(), to.getPath(), Store.device(this), new Store(this).relay(), open);
        Thread before = runner;
        runner = new Thread(() -> run(before), "paylasim");
        runner.start();
    }

    /** Pil tasarrufunda, bağlı kimse yokken telefonun uyumasına izin verilir. */
    private void rest() {
        if (saving && !busy) awake.release();
        else awake.acquire();
    }

    private final BroadcastReceiver saver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            saving = getSystemService(PowerManager.class).isPowerSaveMode();
            rest();
            look.run();
        }
    };

    private void fail(RuntimeException e) {
        android.util.Log.w("rivadesk", "paylaşım başlatılamadı", e);
        toast("Ekran paylaşımı başlatılamadı: " + e.getMessage());
        stopSelf();
    }

    private File inbox() {
        return new File(getCacheDir(), "paylasilan");
    }

    @Override
    public void onDestroy() {
        super.onDestroy();
        on = false;
        Core.hostStop();
        if (tap != null) tap.on = false;
        if (Control.live != null) Control.live.lift();
        if (awake != null) {
            getSystemService(DisplayManager.class).unregisterDisplayListener(turns);
            unregisterReceiver(saver);
            awake.release();
            if (bright.isHeld()) bright.release();
        }
        if (display != null) display.release();
        if (projection != null) projection.stop();
        if (frames != null) {
            frameHandler.post(() -> {
                if (reader != null) reader.close();
                reader = null;
            });
            frames.quitSafely();
        }
        NotificationManager nm = getSystemService(NotificationManager.class);
        nm.cancel(CALL);
        nm.cancel(CHAT);
        if (live == this) live = null;
        state = null;
        tell();
    }

    // ---- Ekran ----

    private final DisplayManager.DisplayListener turns = new DisplayManager.DisplayListener() {
        @Override
        public void onDisplayAdded(int id) {}

        @Override
        public void onDisplayRemoved(int id) {}

        @Override
        public void onDisplayChanged(int id) {
            if (id == Display.DEFAULT_DISPLAY) turned();
        }
    };

    private final Runnable look = () -> {
        if (on && measure()) attach();
    };

    /** Android haberi yeni ölçü hazır olmadan verebilir: kısa aralıklarla birkaç kez bakılır. */
    private void turned() {
        main.removeCallbacks(look);
        for (int ms : new int[] {0, 60, 200, 600}) main.postDelayed(look, ms);
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        turned();
    }

    /** Yakalanacak boyutu bulur; değiştiyse (telefon döndü) true. */
    @SuppressWarnings("deprecation")
    private boolean measure() {
        DisplayMetrics m = new DisplayMetrics();
        getSystemService(DisplayManager.class).getDisplay(Display.DEFAULT_DISPLAY).getRealMetrics(m);
        int most = saving ? SAVING_SHORT : MAX_SHORT;
        if (wanted > 0) most = Math.min(most, wanted);
        float scale = Math.min(1, most / (float) Math.min(m.widthPixels, m.heightPixels));
        int w = Math.round(m.widthPixels * scale / 2) * 2, h = Math.round(m.heightPixels * scale / 2) * 2;
        boolean changed = w != width || h != height;
        width = w;
        height = h;
        return changed;
    }

    /** İzleyen varken ekranı okuyucuya bağlar, yokken ayırır: boşta pil harcanmaz. */
    private void attach() {
        if (display == null) return;
        display.setSurface(null);
        boolean show = watched;
        int w = width, h = height;
        frameHandler.post(() -> {
            if (reader != null) reader.close();
            reader = null;
            late = false;
            tries = 0;
            if (!show || !on) return;
            ImageReader r = ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, 3);
            r.setOnImageAvailableListener(this::frame, frameHandler);
            reader = r;
            main.post(() -> {
                if (!on || !watched || w != width || h != height) return;
                display.resize(w, h, getResources().getDisplayMetrics().densityDpi);
                display.setSurface(r.getSurface());
            });
        });
    }

    private long last;
    /** Bekletilen bir kare var. */
    private boolean late;
    /** Kodlayıcının önceki kareyi almasının kaç kez beklendiği. */
    private int tries;

    private void frame(ImageReader r) {
        if (r != reader || late) return;
        // 120 Hz ekranda da en çok 60 kare; son kare hiçbir zaman atlanmaz.
        long wait = last + (saving ? 33 : 14) - SystemClock.uptimeMillis();
        // Kodlayıcı önceki kareyi almadıysa bu kare de az sonra eskiyecek: kopyalama, bekle.
        if (wait <= 0 && !Core.hostReady()) wait = 8L << Math.min(tries++, 4);
        if (wait > 0) {
            late = true;
            frameHandler.postDelayed(() -> {
                late = false;
                frame(r);
            }, wait);
            return;
        }
        copy(r);
    }

    private void copy(ImageReader r) {
        try (Image i = r.acquireLatestImage()) {
            if (i == null) return;
            last = SystemClock.uptimeMillis();
            tries = 0;
            Image.Plane p = i.getPlanes()[0];
            Core.hostFrame(p.getBuffer(), i.getWidth(), i.getHeight(), p.getRowStride());
        } catch (IllegalStateException e) {
            android.util.Log.w("rivadesk", "kare alınamadı", e);
        }
    }

    // ---- Çekirdekten gelen işler ----

    /** İşleri alan son iş parçacığı. */
    private static Thread runner;

    private void run(Thread before) {
        // Önceki paylaşımınki hâlâ bekliyorsa yeni işleri o almasın.
        try {
            if (before != null) before.join();
        } catch (InterruptedException e) {
            return;
        }
        main.post(this::changed);
        while (on) {
            // Dönme haberi kaçmışsa diye yalnızca izleyen varken bakılır; boşta telefon uyandırılmaz.
            String job = Core.hostNext(watched ? 1000 : 600_000);
            if (!on) break;
            if (job == null) {
                main.post(look);
                continue;
            }
            String arg = job.substring(1);
            switch (job.charAt(0)) {
                case '!': main.post(this::changed); break;
                case 'v':
                    watched = arg.equals("1");
                    main.post(() -> {
                        wanted = 0;
                        measure();
                        attach();
                    });
                    break;
                case 'n': main.post(() -> {
                    wanted = Integer.parseInt(arg);
                    look.run();
                }); break;
                case 'a': main.post(() -> sound(arg.equals("1"))); break;
                case 'c': main.post(() -> {
                    ClipboardManager c = getSystemService(ClipboardManager.class);
                    c.setPrimaryClip(ClipData.newPlainText("Riva Desk", arg));
                }); break;
                case 'f': Keeper.keep(this, inbox(), new File(arg), text -> {}); break;
                default: main.post(() -> {
                    char kind = job.charAt(0);
                    // Ekran kapalıyken ilk tıklama ya da tuş yalnızca ekranı açar.
                    if ((kind == 'k' || kind == 't' || kind == 's' || kind == 'b' && arg.endsWith("1"))
                            && !getSystemService(PowerManager.class).isInteractive()) {
                        wake();
                        return;
                    }
                    Control c = Control.live;
                    if (c != null) c.job(job.charAt(0), arg);
                });
            }
        }
    }

    private void changed() {
        if (!on) return;
        String json = Core.hostState();
        JSONObject s;
        try {
            s = json == null ? null : new JSONObject(json);
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
        if (s == null) return;
        state = s;
        NotificationManager nm = getSystemService(NotificationManager.class);
        boolean call = !s.isNull("request");
        if (call && !calling) {
            nm.notify(CALL, call(s.optJSONObject("request").optString("name")));
            wake();
        } else if (!call && calling) {
            nm.cancel(CALL);
        }
        calling = call;
        boolean now = !s.isNull("active");
        if (now && !busy) {
            chatSeen = 0;
            if (!bright.isHeld()) bright.acquire();
        } else if (!now && busy) {
            if (bright.isHeld()) bright.release();
            nm.cancel(CHAT);
        }
        busy = now;
        rest();
        org.json.JSONArray chat = s.optJSONArray("chat");
        int n = chat == null ? 0 : chat.length();
        if (n > chatSeen && !chat.optJSONArray(n - 1).optBoolean(0) && !MainActivity.visible)
            nm.notify(CHAT, message(s, chat.optJSONArray(n - 1).optString(1)));
        chatSeen = n;
        nm.notify(SHARING, sharing());
        tell();
    }

    /** İstek geldiğinde kapalı ekranı kısa süreliğine açar. */
    @SuppressWarnings("deprecation")
    private void wake() {
        getSystemService(PowerManager.class).newWakeLock(
                PowerManager.SCREEN_DIM_WAKE_LOCK | PowerManager.ACQUIRE_CAUSES_WAKEUP, "rivadesk:istek").acquire(15_000);
    }

    private static void tell() {
        Runnable r = listener;
        if (r != null) r.run();
    }

    private void toast(String text) {
        android.widget.Toast.makeText(this, text, android.widget.Toast.LENGTH_LONG).show();
    }

    // ---- Bildirimler ----

    private void channels() {
        NotificationManager nm = getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel(CHANNEL, "Ekran paylaşımı", NotificationManager.IMPORTANCE_LOW));
        nm.createNotificationChannel(new NotificationChannel(CALLS, "Bağlantı istekleri", NotificationManager.IMPORTANCE_HIGH));
    }

    private PendingIntent service(String what) {
        return PendingIntent.getService(this, what.hashCode(), new Intent(this, Share.class).putExtra(DO, what),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    private Notification.Builder note(String channel) {
        Intent open = new Intent(this, MainActivity.class).putExtra("share", true).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return new Notification.Builder(this, channel).setSmallIcon(R.drawable.ic_notify).setColor(0xff2f5be7)
                .setContentIntent(PendingIntent.getActivity(this, 1, open,
                        PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
    }

    private static Notification.Action action(String name, PendingIntent to) {
        return new Notification.Action.Builder(null, name, to).build();
    }

    private Notification sharing() {
        JSONObject s = state, a = s == null ? null : s.optJSONObject("active");
        Notification.Builder b = note(CHANNEL).setOngoing(true).setOnlyAlertOnce(true);
        if (Build.VERSION.SDK_INT >= 31) b.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        if (a != null) {
            b.setContentTitle(a.optString("name") + " bağlı").setContentText("Bu telefonun ekranını görüyor")
                    .addAction(action("Bağlantıyı kes", service(KICK)));
        } else {
            b.setContentTitle("Bu telefon bağlantıya açık")
                    .setContentText(s == null || s.isNull("id") ? "Ağa bağlanılıyor…" : "Adres: " + s.optString("id"));
        }
        return b.addAction(action("Paylaşımı durdur", service(STOP))).build();
    }

    private Notification call(String name) {
        return note(CALLS).setCategory(Notification.CATEGORY_CALL).setAutoCancel(true)
                .setContentTitle(name + " bağlanmak istiyor")
                .setContentText("Kabul ederseniz bu telefonun ekranını görür")
                .addAction(action("Reddet", service(REJECT))).addAction(action("Kabul et", service(ACCEPT))).build();
    }

    private Notification message(JSONObject s, String text) {
        JSONObject a = s.optJSONObject("active");
        return note(CALLS).setCategory(Notification.CATEGORY_MESSAGE).setAutoCancel(true)
                .setContentTitle(a == null ? "Mesaj" : a.optString("name")).setContentText(text).build();
    }

    // ---- Ses ----

    private void sound(boolean play) {
        if (tap != null) tap.on = false;
        tap = null;
        if (!play) return;
        if (Build.VERSION.SDK_INT < 29
                || checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            Core.hostSound(new short[0], -1);
            return;
        }
        tap = new Tap(projection);
        tap.start();
    }

    /** Telefonun çaldığı sesi (mikrofonu değil) 20 ms'lik parçalarla çekirdeğe verir. */
    private static final class Tap extends Thread {
        volatile boolean on = true;
        private final MediaProjection from;

        Tap(MediaProjection from) {
            super("ses");
            this.from = from;
        }

        @Override
        @android.annotation.TargetApi(29)
        @android.annotation.SuppressLint("MissingPermission")
        public void run() {
            AudioRecord r = null;
            try {
                AudioFormat f = new AudioFormat.Builder().setSampleRate(48000).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setChannelMask(AudioFormat.CHANNEL_IN_STEREO).build();
                r = new AudioRecord.Builder().setAudioFormat(f).setBufferSizeInBytes(48000 / 5 * 4)
                        .setAudioPlaybackCaptureConfig(new AudioPlaybackCaptureConfiguration.Builder(from)
                                .addMatchingUsage(android.media.AudioAttributes.USAGE_MEDIA)
                                .addMatchingUsage(android.media.AudioAttributes.USAGE_GAME)
                                .addMatchingUsage(android.media.AudioAttributes.USAGE_UNKNOWN).build()).build();
                r.startRecording();
                short[] pcm = new short[960 * 2];
                while (on) {
                    int n = r.read(pcm, 0, pcm.length);
                    if (n < 0) throw new IllegalStateException("okunamadı: " + n);
                    if (on && n > 0) Core.hostSound(pcm, n);
                }
            } catch (RuntimeException e) {
                android.util.Log.w("rivadesk", "ses alınamadı", e);
                if (on) Core.hostSound(new short[0], -1);
            } finally {
                if (r != null) r.release();
            }
        }
    }

    /** Ekran paylaşım izninin penceresi. */
    static Intent ask(Activity a) {
        MediaProjectionManager m = a.getSystemService(MediaProjectionManager.class);
        // Tek uygulama değil, ekranın tamamı.
        if (Build.VERSION.SDK_INT >= 34)
            return m.createScreenCaptureIntent(android.media.projection.MediaProjectionConfig.createConfigForDefaultDisplay());
        return m.createScreenCaptureIntent();
    }
}
