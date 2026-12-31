package me.qeepto.mist;

import android.content.Context;
import android.content.SharedPreferences;
import java.io.File;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** One saved game. The name is also the client's profile, so it stays the same once saved. */
final class Game {
    static final String TLS = "tls", TELNET = "tcp", SSH = "ssh";

    String name = "", host = "", transport = TLS, user = "", key = "", subsystem = "";
    /** The description and page of a game from {@link MuIndex}, if it came from there. */
    String about = "", page = "";
    int port = 23;

    static List<Game> load(Context context) {
        List<Game> games = new ArrayList<>();
        try {
            JSONArray saved = new JSONArray(preferences(context).getString("games", "[]"));
            for (int i = 0; i < saved.length(); i++) {
                JSONObject item = saved.getJSONObject(i);
                Game game = new Game();
                game.name = item.getString("name");
                game.host = item.getString("host");
                game.port = item.getInt("port");
                game.transport = item.getString("transport");
                game.user = item.optString("user");
                game.key = item.optString("key");
                game.subsystem = item.optString("subsystem");
                game.about = item.optString("about");
                game.page = item.optString("page");
                games.add(game);
            }
        } catch (JSONException error) {
            throw new IllegalStateException("The list of games is damaged", error);
        }
        return games;
    }

    static Game find(Context context, String name) {
        for (Game game : load(context))
            if (game.name.equals(name))
                return game;
        return null;
    }

    static void save(Context context, List<Game> games) {
        JSONArray saved = new JSONArray();
        try {
            for (Game game : games)
                saved.put(new JSONObject()
                        .put("name", game.name)
                        .put("host", game.host)
                        .put("port", game.port)
                        .put("transport", game.transport)
                        .put("user", game.user)
                        .put("key", game.key)
                        .put("subsystem", game.subsystem)
                        .put("about", game.about)
                        .put("page", game.page));
        } catch (JSONException error) {
            throw new IllegalStateException(error);
        }
        preferences(context).edit().putString("games", saved.toString()).apply();
    }

    /** A name like {@code name} that a new game can have. */
    static String freshName(Context context, String name) {
        String base = name.replaceAll("[/\\\\:*?\"<>|\\p{Cntrl}\\p{Cf}]", " ").replaceAll("\\s+", " ").replaceFirst("^[-.\\s]+", "").trim();
        if (base.length() > 55)
            base = base.substring(0, Character.isHighSurrogate(base.charAt(54)) ? 54 : 55).trim();
        if (base.isEmpty())
            base = "New game";
        List<Game> games = load(context);
        String fresh = base;
        for (int i = 2; ; i++) {
            String wanted = fresh;
            if (games.stream().noneMatch(game -> game.name.equalsIgnoreCase(wanted)))
                return fresh;
            fresh = base + " " + i;
        }
    }

    private static SharedPreferences preferences(Context context) {
        return context.getSharedPreferences("games", Context.MODE_PRIVATE);
    }

    static File keys(Context context) {
        return new File(context.getFilesDir(), "keys");
    }

    /** What is wrong with these settings, or null. The same rules as the desktop launcher. */
    String problem() {
        if (name.isEmpty() || name.length() > 60 || name.startsWith("--") || name.equals(".") || name.equals("..")
                || name.matches(".*[/\\\\:\\p{Cntrl}].*"))
            return "Choose a name without / \\ or :";
        return serverProblem();
    }

    String serverProblem() {
        if (host.isEmpty() || host.length() > 255 || host.startsWith("-") || host.matches("[^:]*:[^:]*") || host.matches(".*[\\s\\[\\]*!?,#|@/\\\\\\p{Cntrl}].*"))
            return "Enter the game's address, such as game.example";
        if (port < 1 || port > 65535)
            return "Enter a port from 1 to 65535";
        if (transport.equals(SSH) && (user.isEmpty() || user.startsWith("-") || user.matches(".*[\\s\\p{Cntrl}].*")))
            return "Enter the SSH user";
        if (transport.equals(SSH) && key.isEmpty())
            return "Choose your SSH private key file";
        if (subsystem.startsWith("-") || subsystem.matches(".*[\\s\\p{Cntrl}].*"))
            return "Enter the SSH subsystem without spaces, or leave it empty";
        return null;
    }

    List<String> arguments(Context context) {
        List<String> args = new ArrayList<>(List.of(host, Integer.toString(port), "--web", "--no-browser", "--profile", name, "--reconnect"));
        if (transport.equals(TLS))
            args.add("--tls");
        if (transport.equals(SSH))
            args.addAll(List.of("--ssh", user, "--identity", new File(keys(context), key).getPath()));
        if (transport.equals(SSH) && !subsystem.isEmpty())
            args.addAll(List.of("--subsystem", subsystem));
        return args;
    }
}
