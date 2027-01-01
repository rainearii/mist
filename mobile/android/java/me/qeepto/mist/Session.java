package me.qeepto.mist;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.graphics.drawable.Icon;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import java.io.BufferedReader;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Runs the client, which is the same program as on a computer. Its console is a web page that only
 * this device can reach. A foreground service keeps the connection while another app is in front.
 *
 * <p>There is one game at a time. The client prints the address of its console, which holds the key
 * to it, and asks its SSH questions on the same output, marked with a random key so that nothing else
 * can pass for one. Answers go to its input. Both activities read the state here.
 */
public final class Session extends Service {
    private static final String START = "start", STOP = "stop", CHANNEL = "session";
    private static final String REASON = "mist-client: ";
    private static final int LINE_LIMIT = 64 * 1024;
    private static final Pattern CONSOLE = Pattern.compile("Console: (http://127\\.0\\.0\\.1:\\d+/#[0-9a-f]{64})");

    /** Everything below belongs to the main thread. */
    static final class State {
        String game, console, error;
        /** Whether the player has seen {@link #error}, or there is none. */
        boolean seen = true;
        Prompt prompt;
        boolean stopping;
    }

    static final class Prompt {
        String id, address, fingerprint;
    }

    static final State state = new State();
    static Runnable changed = () -> {};
    private static final Handler main = new Handler(Looper.getMainLooper());

    private static Session running;

    private Process process;

    @Override
    public void onCreate() {
        running = this;
    }

    @Override
    public void onDestroy() {
        running = null;
        if (process != null)
            process.destroyForcibly();
    }

    /** Names the game at once, because its screen opens before Android has started the service. */
    static void start(Context context, String game) {
        state.game = game;
        state.console = state.error = null;
        state.seen = true;
        state.prompt = null;
        state.stopping = false;
        context.startForegroundService(new Intent(context, Session.class).setAction(START));
    }

    static void stop() {
        if (running != null)
            running.quit();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        if (START.equals(intent.getAction())) {
            // Android requires this for every start, also one that changes nothing.
            show(state.game == null ? "" : state.game);
            if (process == null)
                launch(state.game);
        } else if (state.game != null) {
            quit();
        } else {
            stopSelf(id);
        }
        return START_NOT_STICKY;
    }

    private void show(String name) {
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(CHANNEL, "Open game", NotificationManager.IMPORTANCE_LOW));
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, ConsoleActivity.class), PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(this, 0, new Intent(this, Session.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        Notification notification = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.status)
                .setContentTitle(name)
                .setContentText("The game is open")
                .setContentIntent(open)
                .setOngoing(true)
                .addAction(new Notification.Action.Builder(Icon.createWithResource(this, R.drawable.status), "Close game", stop).build())
                .build();
        if (Build.VERSION.SDK_INT >= 34)
            startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        else
            startForeground(1, notification);
    }

    /** Holds "on" or "off" for all games. A game writes it too. */
    static File readerFile(Context context) {
        return new File(context.getFilesDir(), "screen-reader");
    }

    private void launch(String name) {
        Game game = Game.find(this, name);
        if (game == null) {
            finished("This game is no longer saved.");
            return;
        }
        byte[] random = new byte[32];
        new SecureRandom().nextBytes(random);
        StringBuilder key = new StringBuilder();
        for (byte value : random)
            key.append(String.format("%02x", value));
        List<String> command = new ArrayList<>();
        command.add(getApplicationInfo().nativeLibraryDir + "/libmist.so");
        command.addAll(game.arguments(this));
        boolean login = Logins.has(this, game);
        if (login)
            command.add("--piped-login");
        ProcessBuilder builder = new ProcessBuilder(command).directory(getFilesDir());
        builder.environment().put("HOME", getFilesDir().getPath());
        builder.environment().put("TMPDIR", getCacheDir().getPath());
        builder.environment().put("MUD_PROFILE_PIPE", key.toString());
        builder.environment().put("MIST_SCREEN_READER_FILE", readerFile(this).getPath());
        try {
            process = builder.start();
        } catch (IOException error) {
            finished("The client could not start: " + error.getMessage());
            return;
        }
        Process started = process;
        new Thread(() -> prompts(started.getInputStream(), key.toString()), "client output").start();
        new Thread(() -> watch(started), "client").start();
        if (login)
            new Thread(() -> write(started, Logins.line(this, game)), "login").start();
        changed.run();
    }

    /** Reads the client's messages until it ends. */
    private void watch(Process started) {
        ArrayDeque<String> last = new ArrayDeque<>();
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(started.getErrorStream(), StandardCharsets.UTF_8))) {
            for (String line; (line = reader.readLine()) != null;) {
                Matcher found = CONSOLE.matcher(line);
                if (found.matches()) {
                    String console = found.group(1);
                    main.post(() -> {
                        state.console = console;
                        changed.run();
                    });
                } else if (!line.isBlank()) {
                    // This starts the reason why the client ends. Notices came before it.
                    boolean reason = line.startsWith(REASON);
                    if (reason)
                        last.clear();
                    last.add(reason ? line.substring(REASON.length()) : line);
                    if (last.size() > 5)
                        last.remove();
                }
            }
        } catch (IOException ignored) {
            // The client was killed.
        }
        int code;
        try {
            code = started.waitFor();
        } catch (InterruptedException error) {
            throw new IllegalStateException(error);
        }
        String text = String.join("\n", last);
        // Above 128 something else ended it, and its last words are about something else.
        main.post(() -> finished(code == 0 || state.stopping ? null : text.isEmpty() || code > 128 ? "The client stopped (code " + code + ")." : text));
    }

    private void finished(String error) {
        state.game = state.console = null;
        state.prompt = null;
        state.error = error;
        state.seen = error == null;
        process = null;
        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
        changed.run();
        Updates.rest(this);
    }

    /** The client asks about SSH host keys and key passphrases here. Other output is ignored. */
    private void prompts(InputStream output, String key) {
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(output, StandardCharsets.UTF_8), LINE_LIMIT)) {
            for (String line; (line = reader.readLine()) != null;) {
                if (!line.startsWith(key) || line.length() > LINE_LIMIT)
                    continue;
                String text = line.substring(key.length());
                if (text.equals("\"SshFinished\"")) {
                    // Scripts run from now on, and they must not be able to ask for a passphrase.
                    main.post(() -> {
                        state.prompt = null;
                        changed.run();
                    });
                    break;
                }
                Prompt prompt = new Prompt();
                try {
                    JSONObject ssh = new JSONObject(text).getJSONObject("Ssh");
                    prompt.id = ssh.getString("id");
                    prompt.address = ssh.getString("address");
                    prompt.fingerprint = ssh.isNull("fingerprint") ? null : ssh.getString("fingerprint");
                } catch (JSONException error) {
                    continue;
                }
                main.post(() -> {
                    state.prompt = prompt;
                    changed.run();
                });
            }
            // A full pipe would stop the client.
            char[] rest = new char[4096];
            while (reader.read(rest) >= 0)
                ;
        } catch (IOException ignored) {
            // The client has ended.
        }
    }

    /** The answer is "trust" for a host key, a passphrase for a key, or null to refuse. */
    static void answer(Prompt prompt, String answer) {
        if (state.prompt != prompt || running == null || running.process == null)
            return;
        state.prompt = null;
        if (answer == null) {
            // Nothing has connected yet, and no script runs.
            running.quit();
            return;
        }
        String line;
        try {
            line = new JSONObject().put("id", prompt.id).put("answer", answer).toString();
        } catch (JSONException error) {
            throw new IllegalStateException(error);
        }
        Process client = running.process;
        new Thread(() -> write(client, line), "answer").start();
    }

    private static void write(Process client, String line) {
        OutputStream input = client.getOutputStream();
        try {
            input.write((line + "\n").getBytes(StandardCharsets.UTF_8));
            input.flush();
        } catch (IOException ignored) {
            // The client has ended, and watch() reports why.
        }
    }

    /** Asks first, so that scripts see the exit and the profile is saved. */
    private void quit() {
        if (state.stopping || process == null)
            return;
        state.stopping = true;
        Process client = process;
        String console = state.console;
        new Thread(() -> {
            try {
                if (console != null) {
                    ask(console);
                    if (client.waitFor(5, TimeUnit.SECONDS))
                        return;
                }
            } catch (IOException | InterruptedException ignored) {
                // It does not answer.
            }
            client.destroyForcibly();
        }, "quit").start();
        changed.run();
    }

    private static void ask(String console) throws IOException {
        Uri page = Uri.parse(console);
        HttpURLConnection request = (HttpURLConnection) new URL("http://127.0.0.1:" + page.getPort() + "/input").openConnection();
        request.setConnectTimeout(1000);
        request.setReadTimeout(1000);
        request.setRequestMethod("POST");
        request.setRequestProperty("Authorization", "Bearer " + page.getFragment());
        request.setRequestProperty("Content-Type", "application/json");
        request.setDoOutput(true);
        try (OutputStream body = request.getOutputStream()) {
            body.write("{\"type\":\"quit\"}".getBytes(StandardCharsets.UTF_8));
        }
        try {
            if (request.getResponseCode() / 100 != 2)
                throw new IOException("quit refused");
        } catch (IOException error) {
            // The client may exit before it replies.
            if ("quit refused".equals(error.getMessage()))
                throw error;
        } finally {
            request.disconnect();
        }
    }
}
