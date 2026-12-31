package me.qeepto.mist;

import android.content.Context;
import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Scanner;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** A game under Find games: one whose owner asked to be listed with M*st, or one from {@link MuIndex}. */
final class Listing {
    /** The page on MUIndex has the slug in its address. A game listed with M*st has no id. */
    String id = "", slug = "";
    String name = "", about = "", language = "", website = "", badge = "", host = "";
    int port, players = -1;
    /** A TLS port that the game states and nobody has tested, or 0. */
    int saidTls;
    boolean tls, playersSaid;

    boolean curated() {
        return id.isEmpty();
    }

    /** The games of the games folder. tools/listings.py puts them into the app. */
    static List<Listing> curated(Context context) {
        List<Listing> games = new ArrayList<>();
        try (InputStream file = context.getAssets().open("listed.json"); Scanner read = new Scanner(file, "UTF-8").useDelimiter("\\A")) {
            JSONArray items = new JSONArray(read.next());
            for (int i = 0; i < items.length(); i++) {
                JSONObject item = items.getJSONObject(i);
                Listing game = new Listing();
                game.name = item.getString("name");
                game.host = item.getString("host");
                game.port = item.getInt("port");
                game.tls = item.getBoolean("tls");
                game.about = item.getString("about");
                game.language = item.getString("language");
                game.website = item.optString("website");
                game.badge = item.optString("badge");
                games.add(game);
            }
        } catch (IOException | JSONException error) {
            throw new IllegalStateException("The listed games are damaged", error);
        }
        return games;
    }

    Game game() {
        Game game = new Game();
        game.name = name;
        game.host = host;
        game.port = port;
        game.transport = tls ? Game.TLS : Game.TELNET;
        game.about = curated() ? "" : about;
        game.page = curated() ? "" : slug;
        return game;
    }

    boolean isAt(Game game) {
        return game.host.equalsIgnoreCase(host) && game.port == port && game.transport.equals(tls ? Game.TLS : Game.TELNET);
    }

    String counted() {
        return players < 0 ? "" : players + (players == 1 ? " player" : " players");
    }

    /** For comparing: two lists seldom write a name in the same way. */
    String plainName() {
        return name.toLowerCase(Locale.ROOT).replaceAll("[^\\p{L}\\p{N}]", "");
    }

    boolean matches(String search) {
        String text = String.join(" ", name, about, language, host).toLowerCase(Locale.ROOT);
        for (String word : search.toLowerCase(Locale.ROOT).trim().split("\\s+"))
            if (!text.contains(word))
                return false;
        return true;
    }
}
