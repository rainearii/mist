package me.qeepto.mist;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.provider.OpenableColumns;
import android.system.ErrnoException;
import android.system.Os;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.text.format.DateUtils;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.BaseAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.Switch;
import android.widget.TextView;
import android.widget.Toast;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.GeneralSecurityException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.Scanner;
import java.util.TreeSet;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONException;

/**
 * The two lists of games (My games and Find games), the page of one game, and the pages behind it.
 *
 * <p>{@link Game} keeps the saved games and {@link Session} runs the chosen one. An SSH key is copied into
 * the app's private files, because the client needs a file that only this app can read.
 */
public final class MainActivity extends Activity {
    private static final int CHOOSE_KEY = 1, CHOOSE_WORLD = 2, KEY_LIMIT = 64 * 1024;
    private static final long FRESH = MuIndex.FRESH;
    private static final String[] TRANSPORTS = {Game.TLS, Game.TELNET, Game.SSH};
    private static final String[] TRANSPORT_NAMES = {"Encrypted (TLS)", "Telnet, not encrypted", "SSH"};
    private static final String EVERY = "All languages";

    /** The game that was started last here: only its page shows why it ended. */
    private static String played = "";

    private final Views views = new Views(this);
    private final Runnable update = this::refresh;
    private final ExecutorService network = Executors.newSingleThreadExecutor();

    /** What the back button does, or null on the two lists. */
    private volatile Runnable back;
    /** Draws a page again that shows what a game can change, or null. */
    private Runnable redraw;
    private String drawn = "";
    private boolean shown;
    private String key = "";
    /** On the page for the connection, or null. */
    private Button keyButton;
    private Finder finder;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0);
    }

    @Override
    protected void onStart() {
        super.onStart();
        Updates.opened(this);
    }

    /** A game that fails at once returns here before Android has stopped this screen, so onStart is too rare. */
    @Override
    protected void onResume() {
        super.onResume();
        Session.changed = update;
        if (!shown)
            mine();
        else
            refresh();
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (Session.changed == update)
            Session.changed = () -> {};
        Updates.left(this);
    }

    @Override
    protected void onDestroy() {
        network.shutdownNow();
        if (!isChangingConfigurations())
            Updates.unfinished = false;
        super.onDestroy();
    }

    private String outside() {
        return Session.state.game + "\n" + Session.state.error + "\n" + readerOn() + "\n" + Updates.get(this).outside();
    }

    private void refresh() {
        if (redraw != null && !drawn.equals(outside()))
            redraw.run();
    }

    private void show(String title, View page, Runnable back, Runnable redraw) {
        this.back = back;
        this.redraw = redraw;
        drawn = outside();
        shown = true;
        keyButton = null;
        Updates.unfinished = false;
        // TalkBack reads it when the page changes.
        setTitle(title.replace("M*st", "Mist"));
        Screen.show(this, page);
    }

    /** A page with its title and a way back. */
    private LinearLayout page(String title, Runnable back, Runnable redraw) {
        LinearLayout column = views.column(), top = new LinearLayout(this);
        int space = views.size(20);
        column.setPadding(space, views.size(12), space, space);
        top.setGravity(Gravity.CENTER_VERTICAL);
        Button leave = views.button("‹", back);
        leave.setContentDescription("Back");
        leave.setTextSize(26);
        leave.setBackground(null);
        leave.setMinWidth(0);
        leave.setMinimumWidth(views.size(48));
        leave.setPadding(0, 0, views.size(12), 0);
        top.addView(leave);
        top.addView(views.heading(title, 24), new LinearLayout.LayoutParams(0, Views.WRAP, 1));
        top.setPadding(0, 0, 0, views.size(8));
        column.addView(top);
        ScrollView scroll = views.scroll();
        scroll.addView(column);
        show(title, scroll, back, redraw);
        return column;
    }

    private void toast(String text) {
        Toast.makeText(this, text, Toast.LENGTH_LONG).show();
    }

    private void open(String address) {
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(address)));
        } catch (ActivityNotFoundException error) {
            toast("No app can open " + address);
        }
    }

    // The lists.

    private void home() {
        if (finder != null && finder.open)
            find();
        else
            mine();
    }

    private void addTop(LinearLayout column, boolean finding) {
        TextView title = views.heading("M*st", 26);
        title.setPadding(0, 0, 0, views.size(8));
        column.addView(title);
        LinearLayout tabs = new LinearLayout(this);
        for (boolean second : new boolean[] {false, true}) {
            LinearLayout tab = views.column();
            tab.addView(views.tab(second ? "Find games" : "My games", second == finding, second ? this::find : this::mine));
            View line = new View(this);
            line.setBackgroundColor(second == finding ? 0xff5cb8c4 : Views.LINE);
            tab.addView(line, new LinearLayout.LayoutParams(Views.FILL, views.size(second == finding ? 3 : 1)));
            tabs.addView(tab, new LinearLayout.LayoutParams(0, Views.WRAP, 1));
        }
        column.addView(tabs);
    }

    private void addError(LinearLayout column) {
        String message = Session.state.error;
        if (message == null)
            return;
        Session.state.seen = true;
        TextView error = views.text("");
        views.announce(error, message);
        error.setTextIsSelectable(true);
        error.setPadding(0, views.size(12), 0, views.size(8));
        column.addView(error);
    }

    private void mine() {
        if (finder != null)
            finder.open = false;
        LinearLayout column = views.column();
        int space = views.size(20);
        column.setPadding(space, space, space, space);
        addTop(column, false);
        addError(column);
        addUpdate(column);
        List<Game> games = Game.load(this);
        List<Listing> curated = Listing.curated(this);
        if (games.isEmpty()) {
            TextView none = views.text("Find a game, or add one with the address and port from its website.");
            none.setPadding(0, space, 0, space);
            column.addView(none);
            column.addView(views.wide("Find games", Views.MAIN, this::find));
        }
        for (Game game : games) {
            boolean isOpen = game.name.equals(Session.state.game);
            LinearLayout row = new LinearLayout(this), words = views.column();
            row.setGravity(Gravity.CENTER_VERTICAL);
            words.setPadding(0, views.size(10), 0, views.size(10));
            Listing listing = listingOf(curated, game);
            words.addView(views.banner(game.name, listing == null ? "" : listing.badge, 14), views.small());
            words.addView(views.text(game.name));
            if (isOpen)
                words.addView(views.note("Open"));
            views.pressable(words, () -> game(game, listing));
            row.addView(words, new LinearLayout.LayoutParams(0, Views.WRAP, 1));
            Button play = views.button(isOpen ? "Return" : "Play", () -> play(game));
            play.setContentDescription((isOpen ? "Return to " : "Play ") + game.name);
            row.addView(play);
            column.addView(row);
            column.addView(views.line());
        }
        View gap = new View(this);
        column.addView(gap, new LinearLayout.LayoutParams(1, views.size(12)));
        column.addView(views.wide("Add a game", Views.OTHER, () -> connection(null, new Game(), null)));
        column.addView(views.wide("Import from MUSHclient", Views.OTHER, () -> choose(CHOOSE_WORLD)));
        column.addView(readerSwitch());
        if (Updates.get(this).possible()) {
            column.addView(views.line());
            column.addView(views.row("Updates", Updates.get(this).looks() ? "On" : "Off", this::updates));
            column.addView(views.line());
        }
        column.addView(views.wide("Licences", Views.OTHER, this::licences));
        ScrollView scroll = views.scroll();
        scroll.addView(column);
        show("M*st: My games", scroll, null, this::mine);
    }

    private boolean readerOn() {
        Path file = Session.readerFile(this).toPath();
        try {
            return Files.exists(file) && new String(Files.readAllBytes(file), StandardCharsets.UTF_8).equals("on\n");
        } catch (IOException error) {
            // A new choice replaces the file.
            return false;
        }
    }

    /** For the games that the player opens from now on. */
    private Switch readerSwitch() {
        return views.toggle("Screen reader mode", "", readerOn(), on -> {
            try {
                Files.write(Session.readerFile(this).toPath(), (on ? "on\n" : "off\n").getBytes(StandardCharsets.UTF_8));
            } catch (IOException error) {
                toast("Screen reader mode could not be saved: " + error.getMessage());
            }
        });
    }

    // Updates of the app.

    private void addUpdate(LinearLayout column) {
        Updates updates = Updates.get(this);
        if (!updates.shown())
            return;
        String size = Math.max(1, updates.bytes / 1_000_000) + " MB", build = "build " + updates.found();
        LinearLayout card;
        if (updates.step == Updates.Step.ALLOW) {
            card = views.card("Let M*st update itself?");
            card.addView(views.note("Android asks you once to allow M*st to install apps. M*st uses this only for its own updates. Your games stay."));
            card.addView(views.pair("Open the setting", this::allow, "Not now", updates::later));
        } else if (updates.step == Updates.Step.DOWNLOADING) {
            card = views.card("Downloading " + build);
            TextView done = views.note("");
            ProgressBar bar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
            bar.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            card.addView(done);
            card.addView(bar);
            new Runnable() {
                @Override
                public void run() {
                    bar.setMax(1000);
                    bar.setProgress((int) (updates.progress() * 1000 / Math.max(1, updates.bytes)));
                    done.setText(updates.progress() / 1_000_000 + " of " + size);
                    if (updates.step == Updates.Step.DOWNLOADING && (bar.isAttachedToWindow() || bar.getTag() == null))
                        bar.postDelayed(this, 500);
                    bar.setTag(this);
                }
            }.run();
            card.addView(views.wide("Stop", Views.OTHER, updates::stop));
        } else if (updates.step == Updates.Step.INSTALLING) {
            card = views.card("Installing " + build);
            card.addView(views.note("M*st closes for this. Open it again when it is done."));
        } else if (updates.step == Updates.Step.READY) {
            card = views.card("Build " + updates.found() + " is downloaded");
            addProblem(card);
            if (Session.state.game != null) {
                card.addView(views.note("It installs when no game is open."));
            } else {
                card.addView(views.note("M*st closes to install it. Open it again when it is done."));
                card.addView(views.pair("Install", updates::now, "Later", updates::later));
            }
        } else {
            card = views.card("A new version of M*st is ready");
            card.addView(views.links("Build " + updates.found() + ", " + size + ". ", "What is new", updates.news()));
            addProblem(card);
            card.addView(views.pair(updates.problem == null ? "Update" : "Try again", updates::update, "Later", updates::later));
        }
        column.addView(card);
    }

    private void addProblem(LinearLayout column) {
        if (Updates.get(this).problem == null)
            return;
        TextView text = views.text("");
        views.announce(text, Updates.get(this).problem);
        text.setTextIsSelectable(true);
        column.addView(text);
    }

    private void allow() {
        // Some versions of Android end an app when this setting changes.
        if (Session.state.game != null) {
            toast("Close " + Session.state.game + " first");
            return;
        }
        try {
            startActivity(Updates.get(this).setting());
        } catch (ActivityNotFoundException error) {
            toast("This device has no such setting. Look for “Install unknown apps” in Android’s settings.");
        }
    }

    private void updates() {
        Updates updates = Updates.get(this);
        LinearLayout column = page("Updates", this::home, this::updates);
        column.addView(views.toggle("Look for updates", "Asks GitHub at most once a day, when you open M*st.", updates.looks(), updates::setLooks));
        column.addView(views.line());
        String more = Build.VERSION.SDK_INT >= 31 ? "" : " You still tap Install.";
        column.addView(views.toggle("Install updates by itself", "Downloads on Wi-Fi only and installs when no game is open." + more,
                updates.installs(), on -> {
                    updates.setInstalls(on);
                    if (on && !updates.allowed())
                        new AlertDialog.Builder(this)
                                .setMessage("Android asks you once to allow M*st to install apps. M*st uses this only for its own updates.")
                                .setNegativeButton("Not now", null)
                                .setPositiveButton("Open the setting", (dialog, which) -> allow())
                                .show();
                }));
        column.addView(views.line());
        boolean looking = updates.step == Updates.Step.LOOKING;
        if (updates.resting() || looking) {
            Button look = views.wide(looking ? "Looking…" : "Look now", Views.OTHER, updates::look);
            look.setEnabled(!looking);
            column.addView(look);
        }
        String said = "This is build " + updates.build() + ".";
        if (updates.looked() > 0 && !looking) {
            String time = DateUtils.formatDateTime(this, updates.looked(), DateUtils.FORMAT_SHOW_DATE | DateUtils.FORMAT_SHOW_TIME | DateUtils.FORMAT_ABBREV_MONTH);
            said += " Last looked " + time + (updates.missed() ? " without an answer." : updates.found() > updates.build() ? ": build " + updates.found() + " is ready." : ": nothing new.");
        }
        TextView status = views.note("");
        views.announce(status, said);
        column.addView(status);
        addProblem(column);
        if (updates.found() > updates.build())
            column.addView(views.wide("To the update", Views.MAIN, () -> {
                updates.again();
                mine();
            }));
    }

    private static Listing listingOf(List<Listing> curated, Game game) {
        for (Listing listing : curated)
            if (listing.isAt(game))
                return listing;
        return null;
    }

    private void find() {
        if (finder == null)
            finder = new Finder();
        finder.open = true;
        show("M*st: Find games", finder.screen, null, null);
        // A list that comes back takes no taps before its next layout.
        finder.notifyDataSetChanged();
        finder.load(false);
    }

    /** The Find games page. It stays, with its search, while the player looks at a game. */
    private final class Finder extends BaseAdapter {
        final LinearLayout page = views.column();
        /** Around the page, for {@link Screen} sets the space at the edges of what it shows. */
        final FrameLayout screen = new FrameLayout(MainActivity.this) {
            @Override
            protected void onMeasure(int width, int height) {
                arrange();
                super.onMeasure(width, height);
            }
        };
        /** What is above the games, or beside them on a wide and low screen. */
        final ScrollView top = views.scroll();
        final LinearLayout games = views.column();
        final List<Listing> curated = Listing.curated(MainActivity.this);
        final SharedPreferences saved = getSharedPreferences("find", MODE_PRIVATE);
        final EditText search = new EditText(MainActivity.this);
        final Spinner languages = new Spinner(MainActivity.this);
        final TextView status = views.note("");
        final Button again = views.button("Try again", () -> load(true));
        List<Listing> index = List.of(), hits = List.of();
        List<String> choices = new ArrayList<>();
        boolean open, guessed, arranged;
        String language;
        /** What to say about loading, beside what the search found. */
        String news = "";
        long loaded = -FRESH;
        volatile int turn;

        Finder() {
            int space = views.size(20);
            page.setPadding(space, space, space, 0);
            screen.addView(page);
            LinearLayout controls = views.column();
            top.addView(controls);
            page.addView(top);
            page.addView(games);
            addTop(controls, true);
            search.setHint("Search games");
            search.setInputType(Views.plain());
            search.setSingleLine();
            search.setMinHeight(views.size(48));
            search.addTextChangedListener(new TextWatcher() {
                @Override
                public void beforeTextChanged(CharSequence text, int start, int count, int after) {}

                @Override
                public void onTextChanged(CharSequence text, int start, int before, int count) {}

                @Override
                public void afterTextChanged(Editable text) {
                    filter();
                }
            });
            controls.addView(search);
            LinearLayout choice = new LinearLayout(MainActivity.this);
            choice.setGravity(Gravity.CENTER_VERTICAL);
            TextView label = views.note("Language");
            languages.setId(View.generateViewId());
            languages.setMinimumHeight(views.size(48));
            label.setLabelFor(languages.getId());
            choice.addView(label);
            choice.addView(languages, new LinearLayout.LayoutParams(0, Views.WRAP, 1));
            controls.addView(choice);
            status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
            controls.addView(status);
            controls.addView(again);
            again.setVisibility(View.GONE);
            ListView list = new ListView(MainActivity.this);
            list.setAdapter(this);
            list.setOnItemClickListener((parent, view, position, id) -> choose(hits.get(position)));
            games.addView(list, new LinearLayout.LayoutParams(Views.FILL, 0, 1));
            TextView credit = views.links("Games provided by ", "MUIndex", MuIndex.SITE, " (", "CC BY 4.0", MuIndex.LICENCE, ")");
            credit.setGravity(Gravity.CENTER_VERTICAL);
            credit.setMinHeight(views.size(44));
            games.addView(credit);
            // The language the player chose last. Before that the one of the phone, if MUIndex has games in it.
            language = saved.getString("language", null);
            if (language == null) {
                language = Locale.getDefault().getDisplayLanguage(Locale.ENGLISH);
                guessed = !language.equals("English");
            }
            showLanguages(List.of());
            languages.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
                @Override
                public void onItemSelected(AdapterView<?> parent, View view, int position, long id) {
                    String chosen = position == 0 ? "" : choices.get(position);
                    // Android calls this for a choice of the app too.
                    if (chosen.equals(language))
                        return;
                    language = chosen;
                    guessed = false;
                    saved.edit().putString("language", language).apply();
                    load(true);
                }

                @Override
                public void onNothingSelected(AdapterView<?> parent) {}
            });
            filter();
        }

        private void arrange() {
            boolean wide = getResources().getConfiguration().orientation == Configuration.ORIENTATION_LANDSCAPE;
            if (arranged && wide == (page.getOrientation() == LinearLayout.HORIZONTAL))
                return;
            arranged = true;
            page.setOrientation(wide ? LinearLayout.HORIZONTAL : LinearLayout.VERTICAL);
            top.setLayoutParams(wide ? new LinearLayout.LayoutParams(0, Views.FILL, 1) : new LinearLayout.LayoutParams(Views.FILL, Views.WRAP));
            LinearLayout.LayoutParams rest = wide ? new LinearLayout.LayoutParams(0, Views.FILL, 1) : new LinearLayout.LayoutParams(Views.FILL, 0, 1);
            rest.setMarginStart(wide ? views.size(20) : 0);
            games.setLayoutParams(rest);
        }

        private void showLanguages(Iterable<String> found) {
            TreeSet<String> all = new TreeSet<>(choices.subList(Math.min(1, choices.size()), choices.size()));
            found.forEach(all::add);
            all.add("English");
            if (!language.isEmpty())
                all.add(language);
            List<String> next = new ArrayList<>(List.of(EVERY));
            next.addAll(all);
            if (!next.equals(choices)) {
                choices = next;
                languages.setAdapter(new ArrayAdapter<>(MainActivity.this, android.R.layout.simple_spinner_dropdown_item, choices));
            }
            languages.setSelection(language.isEmpty() ? 0 : choices.indexOf(language));
        }

        void load(boolean now) {
            if (!now && SystemClock.elapsedRealtime() - loaded < FRESH)
                return;
            loaded = SystemClock.elapsedRealtime();
            int mine = ++turn;
            if (now)
                index = List.of();
            again.setVisibility(View.GONE);
            news = "Loading more games from MUIndex…";
            filter();
            String wanted = language;
            boolean guess = guessed;
            MuIndex source = new MuIndex(() -> turn == mine && !isDestroyed());
            // Other objects than those on the screen, for this runs beside it.
            List<Listing> own = Listing.curated(MainActivity.this);
            network.execute(() -> {
                MuIndex.Result result = source.load(wanted, guess, own);
                runOnUiThread(() -> {
                    if (turn == mine && !isDestroyed())
                        show(source, result, own);
                });
            });
        }

        private void show(MuIndex source, MuIndex.Result result, List<Listing> own) {
            curated.clear();
            curated.addAll(own);
            index = result.games;
            language = result.language;
            guessed &= result.failed;
            showLanguages(source.languages);
            again.setVisibility(result.failed ? View.VISIBLE : View.GONE);
            if (result.failed)
                loaded = -FRESH;
            news = !result.failed ? "" : index.isEmpty() ? "The games from MUIndex could not be loaded." : "Some games from MUIndex could not be loaded.";
            filter();
            if (!result.failed)
                search.setHint("Search " + (curated.size() + index.size()) + " games");
        }

        private void filter() {
            String words = search.getText().toString();
            List<Listing> found = new ArrayList<>();
            for (List<Listing> games : List.of(curated, index))
                for (Listing game : games)
                    if (game.matches(words))
                        found.add(game);
            hits = found;
            String count = words.isBlank() ? "" : hits.isEmpty() ? "No game matches." : hits.size() == 1 ? "1 game." : hits.size() + " games.";
            status.setText((count + " " + news).trim());
            notifyDataSetChanged();
        }

        private void choose(Listing listing) {
            for (Game game : Game.load(MainActivity.this))
                if (listing.isAt(game) || !listing.curated() && game.page.equals(listing.slug)) {
                    game(game, listing);
                    return;
                }
            if (listing.curated() || listing.port > 0)
                game(null, listing.game(), listing);
            else
                lookUp(listing);
        }

        @Override
        public int getCount() {
            return hits.size();
        }

        @Override
        public Listing getItem(int position) {
            return hits.get(position);
        }

        @Override
        public long getItemId(int position) {
            return position;
        }

        @Override
        public View getView(int position, View old, ViewGroup parent) {
            Listing game = hits.get(position);
            LinearLayout row = new LinearLayout(MainActivity.this), words = views.column(), side = views.column();
            words.addView(views.banner(game.name, game.badge, 13), views.small());
            words.addView(views.text(game.name));
            side.setGravity(Gravity.END);
            side.addView(views.flag(game.curated()), new LinearLayout.LayoutParams(Views.WRAP, Views.WRAP));
            for (String detail : List.of(game.counted(), game.language)) {
                if (detail.isEmpty())
                    continue;
                TextView line = views.note(detail);
                line.setGravity(Gravity.END);
                // The banner needs the rest of a narrow screen.
                line.setMaxWidth(views.size(140));
                side.addView(line, new LinearLayout.LayoutParams(Views.WRAP, Views.WRAP));
            }
            row.addView(words, new LinearLayout.LayoutParams(0, Views.WRAP, 1));
            row.addView(side);
            row.setPadding(0, views.size(10), 0, views.size(10));
            // The list has the click, so this has only the role.
            views.role(row, Button.class.getName(), null);
            return row;
        }
    }

    // The page of a game.

    private void lookUp(Listing listing) {
        LinearLayout column = page(listing.name, this::home, null);
        column.addView(views.large(views.banner(listing.name, listing.badge, 22)));
        TextView status = views.text("");
        views.announce(status, "Looking up its address on MUIndex…");
        column.addView(status);
        Runnable here = back;
        network.execute(() -> {
            // `back` belongs to the page, so another one there means that the player went on.
            String problem = null;
            try {
                if (!new MuIndex(() -> back == here && !isDestroyed()).complete(listing))
                    problem = "MUIndex has no address for this game that M*st can use.";
            } catch (IOException | JSONException error) {
                problem = "MUIndex could not be reached for the address of this game.";
            }
            String text = problem;
            runOnUiThread(() -> {
                if (back != here || isDestroyed())
                    return;
                if (text == null) {
                    finder.choose(listing);
                    return;
                }
                status.setText(text);
                column.addView(views.button("Try again", () -> lookUp(listing)));
                column.addView(views.button("Its page on MUIndex", () -> open(MuIndex.SITE + "g/" + listing.slug)));
            });
        });
    }

    /** The page of a saved game. */
    private void game(Game saved, Listing listing) {
        game(saved, saved, listing);
    }

    /** The page of a game. {@code old} is null as long as it is not one of the player's games. */
    private void game(Game old, Game game, Listing listing) {
        LinearLayout column = page(game.name, this::home, () -> game(old, game, listing));
        boolean isOpen = old != null && old.name.equals(Session.state.game);
        column.addView(views.large(views.banner(game.name, listing == null ? "" : listing.badge, 22)));
        if (game.name.equals(played))
            addError(column);
        String players = listing == null ? "" : listing.counted();
        if (!players.isEmpty())
            column.addView(views.note(players + (listing.playersSaid ? ", by the game’s own count" : "")));
        String about = listing == null || listing.about.isEmpty() ? game.about : listing.about;
        if (!about.isEmpty()) {
            TextView text = views.text(about);
            text.setPadding(0, views.size(4), 0, views.size(4));
            column.addView(text);
        }
        if (!game.page.isEmpty())
            column.addView(views.links("From ", "this game’s page on MUIndex", MuIndex.SITE + "g/" + game.page,
                    ", shortened, under ", "CC BY 4.0", MuIndex.LICENCE, "."));
        View gap = new View(this);
        column.addView(gap, new LinearLayout.LayoutParams(1, views.size(8)));
        column.addView(views.wide(isOpen ? "Return to the game" : "Play", Views.MAIN, () -> {
            Game ready = old == null ? add(game) : old;
            if (ready == null)
                return;
            if (old == null)
                game(ready, listing);
            play(ready);
        }));
        if (isOpen)
            column.addView(views.wide("Close the game", Views.OTHER, Session::stop));
        if (old == null)
            column.addView(views.wide("Add to My games", Views.OTHER, () -> {
                Game added = add(game);
                if (added == null)
                    return;
                toast(added.name + " is in My games");
                game(added, listing);
            }));
        if (!game.transport.equals(Game.SSH)) {
            column.addView(views.line());
            column.addView(views.row("Sign in by itself", old != null && Logins.has(this, old) ? "On" : "Off", () -> {
                if (closed(old))
                    login(old, game, listing);
            }));
        }
        column.addView(views.line());
        String kind = game.transport.equals(Game.TLS) ? "TLS" : game.transport.equals(Game.SSH) ? "SSH" : "Telnet";
        column.addView(views.row("Connection", kind + " · port " + game.port, () -> {
            if (closed(old))
                connection(old, game, listing);
        }));
        if (old == null && listing != null && listing.saidTls > 0 && game.port != listing.saidTls) {
            column.addView(views.note("The game says that it also has TLS, which encrypts the connection. Nobody has tested it."));
            column.addView(views.button("Use TLS port " + listing.saidTls, () -> {
                game.port = listing.saidTls;
                game.transport = Game.TLS;
                game(null, game, listing);
            }));
        }
        if (listing != null && listing.website.startsWith("https://")) {
            column.addView(views.line());
            column.addView(views.row("Website", "", () -> open(listing.website)));
        }
        if (old != null && !isOpen) {
            column.addView(views.line());
            column.addView(views.button("Remove from My games", () -> remove(old)));
        }
    }

    /** Whether the game may be changed. A change would leave it running with no way to close it. */
    private boolean closed(Game game) {
        if (game == null || !game.name.equals(Session.state.game))
            return true;
        toast("Close " + game.name + " first");
        return false;
    }

    private void play(Game game) {
        if (Updates.get(this).step == Updates.Step.INSTALLING) {
            toast("M*st is installing its update");
            return;
        }
        String open = Session.state.game;
        if (open != null && !open.equals(game.name)) {
            toast("Close " + open + " first");
            return;
        }
        if (open == null) {
            played = game.name;
            Session.start(this, game.name);
        }
        startActivity(new Intent(this, ConsoleActivity.class));
    }

    /** Saves a new game, under another name if there is one with this name already. Null if it cannot be saved. */
    private Game add(Game game) {
        game.name = Game.freshName(this, game.name);
        String problem = game.problem();
        // A login that stayed behind belongs to no game.
        if (problem == null && !forget(game.name))
            return null;
        if (problem != null) {
            toast(problem);
            return null;
        }
        List<Game> games = Game.load(this);
        games.add(game);
        Game.save(this, games);
        return game;
    }

    private void remove(Game game) {
        new AlertDialog.Builder(this)
                .setMessage("Remove " + game.name + " from My games? Its scripts, map and history stay on this device. A saved login is deleted.")
                .setNegativeButton("Cancel", null)
                .setPositiveButton("Remove", (dialog, which) -> {
                    if (!forget(game.name))
                        return;
                    List<Game> games = Game.load(this);
                    games.removeIf(other -> other.name.equals(game.name));
                    Game.save(this, games);
                    home();
                })
                .show();
    }

    private void login(Game old, Game game, Listing listing) {
        Runnable leave = () -> game(old, game, listing);
        LinearLayout column = page("Sign in by itself", leave, null);
        Updates.unfinished = true;
        boolean saved = old != null && Logins.has(this, old);
        column.addView(views.note(saved
                ? "A login is saved for this game. To replace it, enter another."
                : "M*st keeps the login encrypted on this device and enters it when the game asks."));
        if (game.transport.equals(Game.TELNET))
            column.addView(views.note("Telnet sends the name and password over the network without encryption."));
        EditText name = views.field(column, "Login name", "", Views.plain());
        EditText password = views.field(column, "Password", "", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        column.addView(views.wide("Save login", Views.MAIN, () -> {
            String loginName = name.getText().toString().trim(), secret = password.getText().toString();
            if (!Logins.valid(loginName) || !Logins.valid(secret)) {
                toast("Enter both a login name and a password");
                return;
            }
            // A login belongs to a saved game.
            Game ready = old == null ? add(game) : old;
            if (ready == null)
                return;
            try {
                Logins.save(this, ready, loginName, secret);
            } catch (IOException | GeneralSecurityException error) {
                toast("The login could not be saved: " + error.getMessage());
            }
            game(ready, listing);
        }));
        column.addView(views.wide("Not now", Views.OTHER, leave));
        if (saved)
            column.addView(views.wide("Forget the saved login", Views.OTHER, () -> {
                if (forget(old.name))
                    leave.run();
            }));
        column.addView(views.note("Both take you back to the game’s page. New to this game? Choose Not now, press Play and make a character first."));
    }

    private boolean forget(String game) {
        try {
            Logins.forget(this, game);
            return true;
        } catch (IOException error) {
            toast("The saved login could not be deleted: " + error.getMessage());
            return false;
        }
    }

    /**
     * The form for the address. {@code old} is the saved game, or null. Without a listing and a saved game it
     * makes a new game, with a name and the settings in {@code before}.
     */
    private void connection(Game old, Game before, Listing listing) {
        boolean isNew = old == null && listing == null;
        Runnable leave = isNew ? this::home : () -> game(old, before, listing);
        LinearLayout column = page(isNew ? "Add a game" : "Connection", leave, null);
        Updates.unfinished = true;
        key = before.key;
        EditText name = isNew ? views.field(column, "Name", before.name, InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_WORDS) : null;
        EditText host = views.field(column, "Address", before.host, Views.plain() | InputType.TYPE_TEXT_VARIATION_URI);
        EditText port = views.field(column, "Port", before.host.isEmpty() ? "" : Integer.toString(before.port), InputType.TYPE_CLASS_NUMBER);
        TextView label = views.text("Connection");
        column.addView(label);
        Spinner transport = new Spinner(this);
        transport.setId(View.generateViewId());
        label.setLabelFor(transport.getId());
        transport.setAdapter(new ArrayAdapter<>(this, android.R.layout.simple_spinner_dropdown_item, TRANSPORT_NAMES));
        transport.setSelection(List.of(TRANSPORTS).indexOf(before.transport));
        transport.setMinimumHeight(views.size(48));
        column.addView(transport);
        LinearLayout ssh = views.column();
        EditText user = views.field(ssh, "SSH user", before.user, Views.plain());
        EditText subsystem = views.field(ssh, "SSH subsystem (optional)", before.subsystem, Views.plain());
        keyButton = views.button("", () -> choose(CHOOSE_KEY));
        showKey();
        ssh.addView(keyButton);
        column.addView(ssh);
        transport.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View view, int position, long id) {
                ssh.setVisibility(TRANSPORTS[position].equals(Game.SSH) ? View.VISIBLE : View.GONE);
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {}
        });
        column.addView(views.wide("Save", Views.MAIN, () -> {
            Game game = new Game();
            game.name = isNew ? name.getText().toString().trim() : before.name;
            game.host = host.getText().toString().trim();
            game.transport = TRANSPORTS[transport.getSelectedItemPosition()];
            game.about = before.about;
            game.page = before.page;
            if (game.transport.equals(Game.SSH)) {
                game.user = user.getText().toString().trim();
                game.key = key;
                game.subsystem = subsystem.getText().toString().trim();
            }
            try {
                game.port = Integer.parseInt(port.getText().toString());
            } catch (NumberFormatException error) {
                game.port = 0;
            }
            String problem = old == null && !isNew ? game.serverProblem() : game.problem();
            if (problem == null && isNew && Game.load(this).stream().anyMatch(other -> other.name.equalsIgnoreCase(game.name)))
                problem = "There is already a game with this name";
            if (problem != null) {
                toast(problem);
                return;
            }
            if (isNew) {
                if (add(game) != null)
                    game(game, null);
            } else if (old == null) {
                game(null, game, listing);
            } else if (change(old, game)) {
                game(game, listing);
            }
        }));
        column.addView(views.wide("Cancel", Views.OTHER, leave));
    }

    private boolean change(Game old, Game game) {
        if (!Logins.server(old).equals(Logins.server(game))) {
            // It was for another server.
            boolean had = Logins.has(this, old);
            if (!forget(game.name))
                return false;
            if (had)
                toast("The saved login was for the old server and is deleted");
        }
        List<Game> games = Game.load(this);
        games.replaceAll(other -> other.name.equals(old.name) ? game : other);
        Game.save(this, games);
        return true;
    }

    /** Every licence has its own page. TalkBack cannot read them all as one web page. */
    private void licences() {
        LinearLayout list = page("Licences", this::home, null);
        View all = (View) list.getParent();
        try (InputStream file = getAssets().open("licences.json"); Scanner read = new Scanner(file, "UTF-8").useDelimiter("\\A")) {
            JSONArray parts = new JSONArray(read.next());
            for (int i = 0; i < parts.length(); i++) {
                String title = parts.getJSONArray(i).getString(0), text = parts.getJSONArray(i).getString(1);
                String[] names = title.split(", ");
                // Some texts belong to dozens of crates.
                String label = names.length < 4 ? title : names[0] + ", " + names[1] + " and " + (names.length - 2) + " more";
                list.addView(views.row(label, "", () -> licence(label, names.length < 4 ? text : title + "\n\n" + text, all)));
            }
        } catch (IOException | JSONException error) {
            throw new IllegalStateException("The licences are damaged", error);
        }
    }

    private void licence(String title, String text, View all) {
        LinearLayout page = page(title, () -> show("Licences", all, this::home, null), null);
        // One text for each paragraph, as TalkBack reads a text to its end.
        for (String paragraph : text.split("\n\\s*\n")) {
            TextView part = views.text(paragraph);
            part.setTypeface(Typeface.MONOSPACE);
            part.setTextSize(12);
            part.setPadding(0, 0, 0, views.size(12));
            page.addView(part);
        }
    }

    // Files from the phone.

    private void choose(int request) {
        // The choice opens a form.
        boolean before = Updates.unfinished;
        Updates.unfinished = true;
        try {
            startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), request);
        } catch (ActivityNotFoundException error) {
            Updates.unfinished = before;
            toast("This device has no app to choose a file with");
        }
    }

    private void showKey() {
        keyButton.setText(key.isEmpty() ? "Choose private key file" : "Private key: " + key);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        // Without a new form, this page has one only if it did before.
        Updates.unfinished = keyButton != null;
        if (result != RESULT_OK || data == null || data.getData() == null)
            return;
        if (request == CHOOSE_WORLD) {
            try {
                Game world = World.read(read(data.getData(), World.LIMIT));
                world.name = Game.freshName(this, world.name);
                connection(null, world, null);
            } catch (IOException | SecurityException error) {
                toast("The world could not be read: " + error.getMessage());
            }
        } else if (request == CHOOSE_KEY) {
            try {
                key = copyKey(data.getData());
                if (keyButton != null)
                    showKey();
            } catch (IOException | ErrnoException | SecurityException error) {
                toast("The key could not be read: " + error.getMessage());
            }
        }
    }

    /** At most one part more than {@code limit}. */
    private byte[] read(Uri source, int limit) throws IOException {
        ByteArrayOutputStream read = new ByteArrayOutputStream();
        try (InputStream input = getContentResolver().openInputStream(source)) {
            byte[] part = new byte[4096];
            for (int n; input != null && read.size() <= limit && (n = input.read(part)) >= 0;)
                read.write(part, 0, n);
        }
        return read.toByteArray();
    }

    /** Copies the key into the app's own files, which other apps cannot read. */
    private String copyKey(Uri source) throws IOException, ErrnoException {
        String name = "key";
        try (Cursor found = getContentResolver().query(source, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (found != null && found.moveToFirst() && !found.isNull(0))
                name = found.getString(0).replaceAll("[^A-Za-z0-9._-]", "_").replaceAll("^\\.+", "_");
        }
        byte[] text = read(source, KEY_LIMIT);
        if (text.length > KEY_LIMIT || !new String(text, StandardCharsets.ISO_8859_1).contains("PRIVATE KEY"))
            throw new IOException("this is not a private key file");
        File folder = Game.keys(this);
        Files.createDirectories(folder.toPath());
        // Another game may use an earlier key with the same name.
        File file = new File(folder, name);
        for (int i = 2; file.exists() && !Arrays.equals(Files.readAllBytes(file.toPath()), text); i++)
            file = new File(folder, name + "-" + i);
        Files.write(file.toPath(), text);
        Os.chmod(file.getPath(), 0600);
        return file.getName();
    }

    @Override
    @SuppressWarnings("deprecation") // The replacement needs Android 13.
    public void onBackPressed() {
        if (back != null)
            back.run();
        else
            super.onBackPressed();
    }
}
