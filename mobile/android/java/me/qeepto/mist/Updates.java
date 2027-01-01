package me.qeepto.mist;

import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageInfo;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import java.io.BufferedReader;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.Scanner;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Finds, downloads and installs a newer build of this app.
 *
 * <p>The client does the part that must be safe: it checks the signature of the list of the newest release
 * and the size and hash of the download. Android then refuses an app with another key or an older number.
 * {@code build.py --updates} adds the address and the key of the releases, and without them nothing here runs.
 *
 * <p>Installing ends this app. So it waits for the open game and for a form that the player fills in.
 * Everything here belongs to the main thread.
 */
final class Updates {
    enum Step { IDLE, LOOKING, ALLOW, DOWNLOADING, READY, INSTALLING }

    private static final long DAY = 24 * 60 * 60 * 1000L;
    /** How long Android may take to check and install the app. */
    private static final long ANSWER = 3 * 60 * 1000L;
    private static final String STATUS = "status", CHANNEL = "updates";
    private static final Handler main = new Handler(Looper.getMainLooper());
    private static Updates only;

    /** Screens of this app that the player sees. */
    private static int visible;
    /** Whether the player would lose what is in a form. */
    static boolean unfinished;

    Step step = Step.IDLE;
    /** Why the last step failed, or null. */
    String problem;
    /** The size of the download. */
    long bytes;
    private final Context app;
    private final SharedPreferences saved;
    private final String feed, key;
    private final int build;
    private final File part, file;
    private Process process;
    /** Counts the tasks, so that the end of a stopped one changes nothing. */
    private int turn;
    /** The player asked for this update, so it needs no other permission of theirs. */
    private boolean wanted;

    private Updates(Context app) {
        this.app = app;
        saved = app.getSharedPreferences("updates", Context.MODE_PRIVATE);
        part = new File(app.getNoBackupFilesDir(), "update.part");
        file = new File(app.getNoBackupFilesDir(), "update.apk");
        String from = "", check = "";
        try (InputStream config = app.getAssets().open("updates.json"); Scanner read = new Scanner(config, "UTF-8").useDelimiter("\\A")) {
            JSONObject json = new JSONObject(read.next());
            from = json.getString("feed");
            check = json.getString("public_key");
        } catch (IOException | JSONException error) {
            // A build without updates.
        }
        feed = from;
        key = check;
        build = number(app);
        bytes = saved.getLong("bytes", 0);
        part.delete();
        step = waiting();
    }

    /** What to do while nothing runs. A download that is no longer the newest build goes. */
    private Step waiting() {
        if (file.exists() && found() > build && saved.getInt("ready", 0) == found())
            return Step.READY;
        file.delete();
        return Step.IDLE;
    }

    private static int number(Context app) {
        try {
            return number(app.getPackageManager().getPackageInfo(app.getPackageName(), 0));
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
    }

    @SuppressWarnings("deprecation") // The replacement needs Android 9.
    private static int number(PackageInfo info) {
        return info.versionCode;
    }

    static Updates get(Context context) {
        if (only == null)
            only = new Updates(context.getApplicationContext());
        return only;
    }

    boolean possible() {
        return !feed.isEmpty();
    }

    int build() {
        return build;
    }

    /** The newest build that was found, also if it is not newer. */
    int found() {
        return saved.getInt("found", 0);
    }

    String news() {
        return feed + "tag/build-" + found();
    }

    boolean looks() {
        return saved.getBoolean("look", true);
    }

    boolean installs() {
        return saved.getBoolean("install", false);
    }

    void setLooks(boolean on) {
        saved.edit().putBoolean("look", on).apply();
        changed();
    }

    void setInstalls(boolean on) {
        saved.edit().putBoolean("install", on).apply();
        if (on)
            again();
        if (on && found() > build && step == Step.IDLE)
            automatic();
        changed();
    }

    long looked() {
        return saved.getLong("looked", 0);
    }

    /** Whether the last look had no answer. */
    boolean missed() {
        return saved.getBoolean("missed", false);
    }

    /** Whether My games says something: not for an update that the player has put off. */
    boolean shown() {
        boolean underway = step == Step.ALLOW || step == Step.DOWNLOADING || step == Step.INSTALLING;
        return possible() && (underway || found() > build && !postponed());
    }

    private boolean postponed() {
        return saved.getInt("later", 0) == found();
    }

    /** What makes a page look different, without the progress of a download. */
    String outside() {
        return step + "\n" + problem + "\n" + found() + "\n" + shown() + "\n" + looked();
    }

    long progress() {
        return part.length();
    }

    private void changed() {
        Session.changed.run();
    }

    boolean allowed() {
        return app.getPackageManager().canRequestPackageInstalls();
    }

    /** The page of Android where the player allows this app to install apps. */
    Intent setting() {
        return new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + app.getPackageName()));
    }

    /** Android 12 and later can install an update of this app without a question. */
    private boolean silent() {
        return Build.VERSION.SDK_INT >= 31 && allowed();
    }

    // What the player and the time do.

    /** A screen of the app opens. */
    static void opened(Activity screen) {
        visible++;
        Updates updates = get(screen);
        long now = System.currentTimeMillis();
        if (!updates.possible())
            return;
        // The player has come back from the setting, or has left Android's own question.
        if (updates.step == Step.ALLOW && updates.allowed())
            updates.download();
        boolean due = now - updates.looked() >= DAY || updates.looked() > now;
        if (updates.resting() && updates.looks() && due && updates.network().getActiveNetwork() != null)
            updates.look();
    }

    /** The player leaves a screen of the app. */
    static void left(Activity screen) {
        visible--;
        if (!screen.isChangingConfigurations())
            rest(screen);
    }

    /** Installs what is waiting if the player neither sees the app nor has a game open. */
    static void rest(Context context) {
        Updates updates = get(context);
        if (visible == 0 && updates.step == Step.READY && updates.free() && Session.state.seen
                && (updates.wanted || updates.installs() && !updates.postponed()) && updates.silent())
            updates.install();
    }

    /** Whether the end of the app costs the player nothing. */
    private boolean free() {
        return Session.state.game == null && !unfinished;
    }

    /** Whether there is time for a look. */
    boolean resting() {
        return step == Step.IDLE || step == Step.READY;
    }

    private ConnectivityManager network() {
        return app.getSystemService(ConnectivityManager.class);
    }

    void look() {
        saved.edit().putLong("looked", System.currentTimeMillis()).apply();
        begin(Step.LOOKING);
        run(null, said -> {
            saved.edit().remove("missed").apply();
            if (!said)
                saved.edit().remove("found").apply();
            step = waiting();
            if (step == Step.READY)
                rest(app);
            else if (said)
                automatic();
        });
    }

    private void automatic() {
        if (installs() && !postponed() && !network().isActiveNetworkMetered())
            download();
    }

    /** The player wants the update that was found. */
    void update() {
        wanted = true;
        if (allowed()) {
            download();
        } else {
            begin(Step.ALLOW);
            changed();
        }
    }

    void later() {
        saved.edit().putInt("later", found()).apply();
        wanted = false;
        problem = null;
        if (step == Step.ALLOW)
            step = Step.IDLE;
        changed();
    }

    /** Shows an update again that the player has put off. */
    void again() {
        saved.edit().remove("later").apply();
    }

    void stop() {
        if (process != null)
            process.destroyForcibly();
        begin(Step.IDLE);
        wanted = false;
        changed();
    }

    private void begin(Step next) {
        turn++;
        problem = null;
        step = next;
    }

    private void download() {
        begin(Step.DOWNLOADING);
        part.delete();
        if (!wanted)
            onlyOnWifi();
        run(part, said -> {
            if (!said || !part.renameTo(file)) {
                // The release was taken back.
                if (!said)
                    saved.edit().remove("found").apply();
                step = Step.IDLE;
                return;
            }
            saved.edit().putInt("ready", found()).apply();
            step = Step.READY;
            if (wanted && free() && (visible > 0 || silent()))
                install();
            else
                rest(app);
        });
    }

    /** Ends a download that the player did not ask for when the device leaves the Wi-Fi. */
    private void onlyOnWifi() {
        int mine = turn;
        network().registerDefaultNetworkCallback(new ConnectivityManager.NetworkCallback() {
            @Override
            public void onCapabilitiesChanged(Network network, NetworkCapabilities can) {
                if (turn != mine || step != Step.DOWNLOADING)
                    network().unregisterNetworkCallback(this);
                else if (!wanted && !can.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED))
                    stop();
            }
        }, main);
    }

    private interface Then {
        /** {@code said} is whether there is a newer build. */
        void run(boolean said);
    }

    /** Asks the client for the newest build, and to put it into {@code into} if that is not null. */
    private void run(File into, Then then) {
        int mine = turn;
        List<String> command = new ArrayList<>(List.of(app.getApplicationInfo().nativeLibraryDir + "/libmist.so",
                "--app-update", feed, key, Integer.toString(build)));
        if (into != null)
            command.add(into.getPath());
        Process started;
        try {
            started = new ProcessBuilder(command).redirectErrorStream(true).start();
        } catch (IOException error) {
            stopped(error.getMessage());
            changed();
            return;
        }
        process = started;
        changed();
        new Thread(() -> {
            String last = "";
            boolean newer = false;
            int code = -1;
            try (BufferedReader read = new BufferedReader(new InputStreamReader(started.getInputStream(), StandardCharsets.UTF_8))) {
                for (String line; (line = read.readLine()) != null;) {
                    if (line.matches("\\d{1,9} \\d{1,10}")) {
                        newer = true;
                        String[] said = line.split(" ");
                        main.post(() -> {
                            if (turn != mine)
                                return;
                            bytes = Long.parseLong(said[1]);
                            saved.edit().putInt("found", Integer.parseInt(said[0])).putLong("bytes", bytes).apply();
                            changed();
                        });
                    } else {
                        last = line;
                    }
                }
                code = started.waitFor();
            } catch (IOException | InterruptedException error) {
                // It was stopped.
            }
            boolean done = code == 0, said = newer;
            String reason = last;
            main.post(() -> {
                if (turn != mine)
                    return;
                process = null;
                if (done) {
                    then.run(said);
                } else {
                    stopped(reason.isEmpty() ? "It was interrupted" : reason);
                }
                changed();
            });
        }, "update").start();
    }

    // Android's part.

    /** The player wants the update that is downloaded. */
    void now() {
        wanted = true;
        install();
    }

    private void install() {
        begin(Step.INSTALLING);
        int mine = turn, number = found();
        boolean hidden = visible == 0;
        saved.edit().putInt("asked", wanted ? number : 0).apply();
        changed();
        new Thread(() -> {
            String error = null;
            try {
                PackageInfo info = app.getPackageManager().getPackageArchiveInfo(file.getPath(), 0);
                // Android refuses these too, but it would take the same build again and again.
                if (info == null || !info.packageName.equals(app.getPackageName()) || number(info) <= build)
                    throw new IOException("The download is not a newer M*st");
                int id = give();
                main.post(() -> commit(id, mine, hidden));
            } catch (IOException | RuntimeException problem) {
                error = problem.getMessage() == null ? problem.toString() : problem.getMessage();
            }
            String reason = error;
            if (reason != null)
                main.post(() -> {
                    if (turn == mine)
                        failed(reason);
                });
        }, "install").start();
    }

    /** Copies the download to Android and returns the number of the installation. */
    private int give() throws IOException {
        PackageInstaller installer = app.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        params.setAppPackageName(app.getPackageName());
        params.setSize(file.length());
        if (Build.VERSION.SDK_INT >= 31)
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
        int id = installer.createSession(params);
        try (PackageInstaller.Session session = installer.openSession(id)) {
            try (OutputStream out = session.openWrite("mist.apk", 0, file.length())) {
                Files.copy(file.toPath(), out);
                session.fsync(out);
            }
            return id;
        } catch (IOException | RuntimeException error) {
            installer.abandonSession(id);
            throw error;
        }
    }

    private void commit(int id, int mine, boolean hidden) {
        // The player may have come back or opened a game during the copy.
        if (turn != mine || !free() || hidden && visible > 0) {
            abandon(id);
            if (turn == mine)
                begin(Step.READY);
            changed();
            return;
        }
        int before = saved.getInt("session", 0);
        saved.edit().putInt("session", id).apply();
        abandon(before);
        try (PackageInstaller.Session session = app.getPackageManager().getPackageInstaller().openSession(id)) {
            // Android writes the result into it.
            int change = Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0;
            Intent status = new Intent(app, Receiver.class).setAction(STATUS);
            session.commit(PendingIntent.getBroadcast(app, id, status, PendingIntent.FLAG_UPDATE_CURRENT | change).getIntentSender());
        } catch (IOException | RuntimeException error) {
            abandon(id);
            failed(String.valueOf(error.getMessage()));
            return;
        }
        // No game can be opened while this waits, so it must not wait for ever.
        main.postDelayed(() -> {
            if (turn != mine)
                return;
            abandon(id);
            wanted = false;
            stopped("Android gave no answer");
            changed();
        }, ANSWER);
    }

    private void stopped(String reason) {
        boolean looking = step == Step.LOOKING;
        if (looking)
            saved.edit().putBoolean("missed", true).apply();
        problem = (looking ? "M*st could not look for updates: " : "The update did not work: ") + reason;
        step = waiting();
    }

    private void failed(String reason) {
        file.delete();
        turn++;
        stopped(reason);
        wanted = false;
        changed();
    }

    /** The result of an installation, and the first start after an update. */
    public static final class Receiver extends BroadcastReceiver {
        @Override
        public void onReceive(Context context, Intent intent) {
            Updates updates = get(context);
            if (STATUS.equals(intent.getAction()))
                updates.result(intent);
            else if (Intent.ACTION_MY_PACKAGE_REPLACED.equals(intent.getAction()))
                updates.replaced();
        }
    }

    @SuppressWarnings("deprecation") // The replacement needs Android 13.
    private void result(Intent intent) {
        // The answer to an older question says nothing about this installation.
        int id = intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, 0);
        if (id != saved.getInt("session", 0))
            return;
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent question = intent.getParcelableExtra(Intent.EXTRA_INTENT);
            begin(Step.READY);
            if (visible > 0 && question != null && Session.state.game == null)
                app.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            else
                abandon(id);
            changed();
        } else if (status == PackageInstaller.STATUS_FAILURE_ABORTED) {
            begin(Step.READY);
            wanted = false;
            changed();
        } else if (status != PackageInstaller.STATUS_SUCCESS) {
            String text = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
            failed("Android refused it" + (text == null ? "" : ": " + text));
        }
    }

    private void abandon(int id) {
        if (saved.getInt("session", 0) == id)
            saved.edit().remove("session").apply();
        try {
            app.getPackageManager().getPackageInstaller().abandonSession(id);
        } catch (SecurityException error) {
            // It has ended already.
        }
    }

    /** An update ends the app, so that the player who asked for it gets a way back. */
    private void replaced() {
        if (saved.getInt("asked", 0) != build)
            return;
        saved.edit().remove("asked").apply();
        NotificationManager manager = app.getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(CHANNEL, "Updates", NotificationManager.IMPORTANCE_DEFAULT));
        PendingIntent open = PendingIntent.getActivity(app, 0, new Intent(app, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
        manager.notify(2, new Notification.Builder(app, CHANNEL)
                .setSmallIcon(R.drawable.status)
                .setContentTitle("Mist is updated")
                .setContentText("This is build " + build + ". Tap to open it.")
                .setContentIntent(open)
                .setAutoCancel(true)
                .build());
    }
}
