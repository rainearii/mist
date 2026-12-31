package me.qeepto.mist;

import android.os.SystemClock;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.time.Instant;
import java.time.OffsetDateTime;
import java.time.format.DateTimeParseException;
import java.time.temporal.ChronoUnit;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.BooleanSupplier;
import java.util.function.Predicate;
import java.util.regex.Pattern;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * The games of MUIndex (https://mu-index.com, CC BY 4.0). It works like desktop/launcher/find-games.js.
 * It is asked only when the player opens Find games. All methods wait for the network.
 */
final class MuIndex {
    static final String SITE = "https://mu-index.com/", LICENCE = "https://creativecommons.org/licenses/by/4.0/";
    private static final String GAMES = SITE + "api/games", UNKNOWN = "~unknown";
    private static final int LONGEST = 5_000_000;
    /** Lists are kept this long, in milliseconds, so that MUIndex is not asked again for the same. */
    static final long FRESH = 60 * 60 * 1000;
    private static final Map<String, Answer> ANSWERS = new ConcurrentHashMap<>();

    private static final class Answer {
        final String text;
        final long at;

        Answer(String text, long at) {
            this.text = text;
            this.at = at;
        }
    }

    /** The answer to this question from the last hour, or null. */
    static String kept(String path, long now) {
        ANSWERS.values().removeIf(answer -> now - answer.at >= FRESH);
        Answer answer = ANSWERS.get(path);
        return answer == null ? null : answer.text;
    }

    /** Keeps lists only: a game's own page is asked for each time the player chooses it. */
    static void keep(String path, String text, long now) {
        if (path.startsWith("?"))
            ANSWERS.put(path, new Answer(text, now));
    }
    private static final Pattern OTHER_LETTERS = Pattern.compile("[^\\p{IsLatin}\\P{L}]");

    /** What a search for one language found. {@code failed} means that some or all are missing. */
    static final class Result {
        final List<Listing> games = new ArrayList<>();
        String language;
        boolean failed;
    }

    /** The languages with more than one game. */
    final Set<String> languages = new TreeSet<>();
    private List<String> several = List.of();
    /** Whether the player still waits for this. */
    private final BooleanSupplier wanted;

    MuIndex(BooleanSupplier wanted) {
        this.wanted = wanted;
    }

    /** With {@code guessed}, a language that has no games becomes English. An empty language is all of them. */
    Result load(String language, boolean guessed, List<Listing> curated) {
        Result result = new Result();
        result.language = language;
        List<Listing> games = result.games;
        try {
            askLanguage(language, games);
            if (guessed && games.isEmpty()) {
                result.language = "English";
                askLanguage("English", games);
            }
            // Two thirds of the games state no language. Their name shows the ones that are surely in another,
            // unless the chosen language is written in such letters too.
            if (!result.language.isEmpty()) {
                boolean either = !result.language.equals("English") && games.stream().anyMatch(MuIndex::foreign);
                askAll(UNKNOWN, "", games, game -> either || !foreign(game));
            }
        } catch (IOException | JSONException error) {
            result.failed = true;
        }
        boolean unknownLast = !result.language.isEmpty() && !result.language.equals("English");
        games.sort(Comparator.<Listing, Boolean>comparing(game -> unknownLast && game.language.isEmpty())
                .thenComparing(game -> -game.players).thenComparing(game -> game.name, String.CASE_INSENSITIVE_ORDER));
        count(curated, games);
        // The ones in another language are looked up by name.
        int asked = 0;
        for (Listing game : curated) {
            if (result.failed || !game.slug.isEmpty() || asked++ == 3)
                continue;
            List<Listing> found = new ArrayList<>();
            try {
                askAll("", "&q=" + encoded(game.name), found, any -> true);
                count(List.of(game), found);
            } catch (IOException | JSONException error) {
                break;
            }
        }
        // A game listed with M*st is shown once, with what its owner sent in.
        games.removeIf(game -> curated.stream().anyMatch(own -> own.plainName().equals(game.plainName())));
        return result;
    }

    private static void count(List<Listing> curated, List<Listing> games) {
        for (Listing own : curated)
            for (Listing game : games)
                if (own.plainName().equals(game.plainName())) {
                    own.players = game.players;
                    own.playersSaid = game.playersSaid;
                    own.slug = game.slug;
                    break;
                }
    }

    private static boolean foreign(Listing game) {
        return OTHER_LETTERS.matcher(game.name).find();
    }

    private static String encoded(String text) throws IOException {
        return URLEncoder.encode(text, "UTF-8");
    }

    private void askLanguage(String language, List<Listing> games) throws IOException, JSONException {
        askAll(language, "", games, any -> true);
        // Two are enough today, and MUIndex allows only a few questions at once.
        int asked = 0;
        for (String value : several)
            if (!language.isEmpty() && parts(value).contains(language) && asked++ < 2)
                askAll(value, "", games, any -> true);
    }

    /** Adds the games page by page, so that those stay if a later question fails. */
    private void askAll(String language, String more, List<Listing> games, Predicate<Listing> keep) throws IOException, JSONException {
        Instant lastWeek = Instant.now().minus(7, ChronoUnit.DAYS);
        // At most 10 pages: their list has 3 today.
        for (int page = 0, offset = 0; page < 10; page++) {
            JSONObject answer = ask("?limit=500&offset=" + offset + (language.isEmpty() ? "" : "&language=" + encoded(language)) + more);
            if (more.isEmpty())
                addLanguages(answer.optJSONArray("facets"));
            JSONArray items = answer.getJSONArray("games");
            for (int i = 0; i < Math.min(items.length(), 500); i++) {
                Listing game = listing(items.optJSONObject(i), lastWeek);
                if (game == null)
                    continue;
                game.language = language.equals(UNKNOWN) ? "" : language;
                if (keep.test(game))
                    games.add(game);
            }
            offset += items.length();
            if (items.length() == 0 || offset >= answer.optInt("total"))
                return;
        }
    }

    /** MUIndex is another program, so one odd entry must not take the others away: null for that, and for a game that is gone. */
    private static Listing listing(JSONObject item, Instant lastWeek) {
        if (item == null)
            return null;
        Listing game = new Listing();
        game.id = item.optString("id");
        game.slug = item.optString("slug");
        game.name = item.optString("name").trim();
        if (!game.id.matches("[\\w-]{1,100}") || !game.slug.matches("[a-z0-9-]{1,200}") || game.name.isEmpty() || game.name.length() > 200)
            return null;
        try {
            if (!OffsetDateTime.parse(item.optString("lastReachableAt")).toInstant().isAfter(lastWeek))
                return null;
        } catch (DateTimeParseException error) {
            return null;
        }
        readPlayers(item, game);
        return game;
    }

    private static void readPlayers(JSONObject item, Listing game) {
        game.players = item.isNull("playersNow") ? -1 : Math.max(-1, item.optInt("playersNow", -1));
        game.playersSaid = item.optString("playersNowState").equals("declared");
    }

    /** A game may state several: "English, German". It counts for each of them and is no choice of its own. */
    private static List<String> parts(String value) {
        List<String> parts = new ArrayList<>();
        for (String part : value.split("[,;/]"))
            if (!part.isBlank())
                parts.add(part.trim());
        return parts;
    }

    private void addLanguages(JSONArray facets) {
        JSONArray values = null;
        for (int i = 0; facets != null && i < facets.length(); i++) {
            JSONObject facet = facets.optJSONObject(i);
            if (facet != null && facet.optString("key").equals("language"))
                values = facet.optJSONArray("values");
        }
        if (values == null)
            return;
        several = new ArrayList<>();
        Map<String, Integer> counts = new HashMap<>();
        for (int i = 0; i < values.length(); i++) {
            JSONObject item = values.optJSONObject(i);
            if (item == null || item.optBoolean("unknown") || item.optString("value").equals(UNKNOWN))
                continue;
            List<String> parts = parts(item.optString("value"));
            if (parts.size() > 1)
                several.add(item.optString("value"));
            for (String part : parts)
                counts.merge(part, item.optInt("count"), Integer::sum);
        }
        // One game alone is mostly a typing mistake.
        counts.forEach((value, count) -> {
            if (count > 1)
                languages.add(value);
        });
    }

    /** The list has no addresses, so the chosen game is asked for. False if it has none that M*st can use. */
    boolean complete(Listing game) throws IOException, JSONException {
        JSONObject full = ask("/" + encoded(game.id));
        JSONArray endpoints = full.getJSONArray("endpoints");
        JSONObject place = null;
        int best = 0;
        for (int i = 0; i < endpoints.length(); i++) {
            JSONObject item = endpoints.optJSONObject(i);
            if (item == null || !item.optString("kind").equals("telnet") || !item.optString("host").matches("(?i)[a-z0-9.:-]+")
                    || item.optInt("port") < 1 || item.optInt("port") > 65535)
                continue;
            int rank = item.optBoolean("tlsMeasured") ? 3 : item.optString("state").equals("active") ? 2 : 1;
            if (rank > best) {
                best = rank;
                place = item;
            }
        }
        if (place == null)
            return false;
        game.host = place.getString("host").toLowerCase(Locale.ROOT);
        game.port = place.getInt("port");
        game.tls = place.optBoolean("tlsMeasured");
        for (String name : List.of("tls", "ssl")) {
            // Many say 1 there, for yes.
            String said = field(full, name);
            int port = said.matches("\\d{2,5}") ? Integer.parseInt(said) : 0;
            if (!game.tls && game.saidTls == 0 && port > 1 && port < 65536 && port != game.port)
                game.saidTls = port;
        }
        List<String> about = new ArrayList<>();
        String text = string(full, "tagline").isEmpty() ? string(full, "description") : string(full, "tagline");
        for (String part : List.of(text, field(full, "genre"), field(full, "subgenre"), field(full, "language"), string(full, "codebase")))
            if (!part.isBlank())
                about.add(part.trim());
        game.about = String.join(" · ", about);
        if (game.about.length() > 1000)
            game.about = game.about.substring(0, 1000) + "…";
        readPlayers(full, game);
        return true;
    }

    private static String string(JSONObject item, String name) {
        return item.isNull(name) ? "" : item.optString(name);
    }

    private static String field(JSONObject full, String name) {
        JSONObject fields = full.optJSONObject("fields"), field = fields == null ? null : fields.optJSONObject(name);
        return field == null ? "" : string(field, "value");
    }

    private JSONObject ask(String path) throws IOException, JSONException {
        String kept = kept(path, SystemClock.elapsedRealtime());
        if (kept != null)
            return parsed(kept);
        for (boolean again = true;; again = false) {
            if (!wanted.getAsBoolean())
                throw new IOException("The player went on");
            HttpURLConnection connection = (HttpURLConnection) new URL(GAMES + path).openConnection();
            try {
                connection.setConnectTimeout(15_000);
                connection.setReadTimeout(15_000);
                // Android's own text names the model of the phone.
                connection.setRequestProperty("User-Agent", "Mist");
                int status = connection.getResponseCode();
                if (status == 200) {
                    String text = textOf(connection);
                    JSONObject answer = parsed(text);
                    keep(path, text, SystemClock.elapsedRealtime());
                    return answer;
                }
                if (status != 429 || !again)
                    throw new JSONException("MUIndex answered with error " + status);
            } catch (IOException error) {
                if (!again)
                    throw error;
            } finally {
                connection.disconnect();
            }
            // Too many questions at once, for it allows two a second, or the connection failed for a moment.
            try {
                Thread.sleep(2500);
            } catch (InterruptedException stopped) {
                throw new IOException(stopped);
            }
        }
    }

    static JSONObject parsed(String text) throws JSONException {
        try {
            return new JSONObject(text);
        } catch (StackOverflowError error) {
            throw new JSONException("The answer of MUIndex is nested too deeply");
        }
    }

    /** Their longest answer has 0.4 MB. A compressed one could be small and still fill the memory. */
    private static String textOf(HttpURLConnection connection) throws IOException, JSONException {
        ByteArrayOutputStream text = new ByteArrayOutputStream();
        long end = SystemClock.elapsedRealtime() + 30_000;
        try (InputStream input = connection.getInputStream()) {
            byte[] part = new byte[16384];
            for (int n; (n = input.read(part)) >= 0;) {
                text.write(part, 0, n);
                if (text.size() > LONGEST)
                    throw new JSONException("The answer of MUIndex is too long");
                if (SystemClock.elapsedRealtime() > end)
                    throw new JSONException("The answer of MUIndex takes too long");
            }
        }
        return new String(text.toByteArray(), StandardCharsets.UTF_8);
    }
}
