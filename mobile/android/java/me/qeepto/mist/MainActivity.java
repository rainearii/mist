package me.qeepto.mist;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.system.ErrnoException;
import android.system.Os;
import android.text.InputType;
import android.view.View;
import android.webkit.WebView;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.TextView;
import android.widget.Toast;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.security.GeneralSecurityException;
import java.util.Arrays;
import java.util.List;

/**
 * The list of games, and the form for one of them.
 *
 * <p>{@link Game} keeps the list and {@link Session} runs the chosen game. An SSH key is copied into
 * the app's private files, because the client needs a file that only this app can read.
 */
public final class MainActivity extends Activity {
    private static final int CHOOSE_KEY = 1, LIMIT = 64 * 1024;
    private static final String[] TRANSPORTS = {Game.TLS, Game.TELNET, Game.SSH};
    private static final String[] TRANSPORT_NAMES = {"Encrypted (TLS)", "Telnet, not encrypted", "SSH"};

    private final Runnable update = this::list;
    /** Whether something other than the list is on the screen. */
    private boolean away;
    private String key = "";
    private Button keyButton;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0);
    }

    /** A game that fails at once returns here before Android has stopped this screen, so onStart is too rare. */
    @Override
    protected void onResume() {
        super.onResume();
        Session.changed = update;
        if (!away)
            list();
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (Session.changed == update)
            Session.changed = () -> {};
    }

    private LinearLayout column(String title) {
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        int space = size(20);
        column.setPadding(space, space, space, space);
        TextView heading = text(title);
        heading.setTextSize(26);
        heading.setPadding(0, 0, 0, space);
        column.addView(heading);
        ScrollView scroll = new ScrollView(this);
        scroll.addView(column);
        Screen.show(this, scroll);
        return column;
    }

    private int size(int dp) {
        return Math.round(dp * getResources().getDisplayMetrics().density);
    }

    private TextView text(String value) {
        TextView view = new TextView(this);
        view.setText(value);
        view.setTextSize(16);
        return view;
    }

    private Button button(String label, Runnable action) {
        Button button = new Button(this);
        button.setText(label);
        button.setAllCaps(false);
        button.setOnClickListener(view -> action.run());
        return button;
    }

    private void list() {
        if (away)
            return;
        LinearLayout column = column("M*st");
        String open = Session.state.game;
        if (Session.state.error != null) {
            TextView error = text(Session.state.error);
            error.setTextIsSelectable(true);
            error.setPadding(0, 0, 0, size(16));
            column.addView(error);
        }
        List<Game> games = Game.load(this);
        if (games.isEmpty())
            column.addView(text("Add a game with the address and port from its website."));
        else
            column.addView(section("Your games"));
        for (Game game : games) {
            LinearLayout row = new LinearLayout(this);
            boolean isOpen = game.name.equals(open);
            row.addView(button(isOpen ? game.name + " (open)" : game.name, () -> play(game)),
                    new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1));
            row.addView(isOpen ? button("Close", Session::stop) : button("Edit", () -> edit(game)));
            column.addView(row);
        }
        column.addView(button("Add a game", () -> edit(null)));
        column.addView(button("Licences", this::licences));
    }

    private TextView section(String title) {
        TextView heading = text(title);
        heading.setTextSize(20);
        heading.setPadding(0, size(16), 0, size(4));
        if (Build.VERSION.SDK_INT >= 28)
            heading.setAccessibilityHeading(true);
        return heading;
    }

    private void licences() {
        away = true;
        WebView page = new WebView(this);
        page.loadUrl("file:///android_asset/licences.html");
        // A WebView ignores its own padding, which keeps content clear of the system bars.
        FrameLayout frame = new FrameLayout(this);
        frame.addView(page);
        Screen.show(this, frame);
    }

    private void play(Game game) {
        String open = Session.state.game;
        if (open != null && !open.equals(game.name)) {
            Toast.makeText(this, "Close " + open + " first", Toast.LENGTH_LONG).show();
            return;
        }
        if (open == null)
            Session.start(this, game.name);
        startActivity(new Intent(this, ConsoleActivity.class));
    }

    private EditText field(LinearLayout column, String label, String value, int type) {
        TextView name = text(label);
        column.addView(name);
        EditText field = new EditText(this);
        field.setInputType(type);
        field.setText(value);
        field.setId(View.generateViewId());
        name.setLabelFor(field.getId());
        column.addView(field);
        return field;
    }

    private void edit(Game old) {
        away = true;
        Game before = old == null ? new Game() : old;
        key = before.key;
        LinearLayout column = column(old == null ? "Add a game" : before.name);
        int plain = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        EditText name = old == null ? field(column, "Name", "", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_WORDS) : null;
        EditText host = field(column, "Address", before.host, plain | InputType.TYPE_TEXT_VARIATION_URI);
        EditText port = field(column, "Port", old == null ? "" : Integer.toString(before.port), InputType.TYPE_CLASS_NUMBER);
        column.addView(text("Connection"));
        Spinner transport = new Spinner(this);
        transport.setAdapter(new ArrayAdapter<>(this, android.R.layout.simple_spinner_dropdown_item, TRANSPORT_NAMES));
        transport.setSelection(List.of(TRANSPORTS).indexOf(before.transport));
        transport.setMinimumHeight(size(48));
        column.addView(transport);
        LinearLayout ssh = new LinearLayout(this);
        ssh.setOrientation(LinearLayout.VERTICAL);
        EditText user = field(ssh, "SSH user", before.user, plain);
        EditText subsystem = field(ssh, "SSH subsystem (optional)", before.subsystem, plain);
        keyButton = button("", () -> startActivityForResult(
                new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), CHOOSE_KEY));
        showKey();
        ssh.addView(keyButton);
        column.addView(ssh);
        LinearLayout login = new LinearLayout(this);
        login.setOrientation(LinearLayout.VERTICAL);
        boolean saved = old != null && Logins.has(this, old);
        login.addView(section("Sign in by itself (optional)"));
        login.addView(text(saved
                ? "A login is saved for this game. To replace it, enter another."
                : "M*st keeps the login encrypted on this device and enters it when the game asks."));
        TextView warning = text("Telnet sends the name and password over the network without encryption.");
        login.addView(warning);
        EditText loginName = field(login, "Login name", "", plain);
        EditText password = field(login, "Password", "", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        if (saved)
            login.addView(button("Forget the saved login", () -> {
                if (forget(old.name))
                    edit(old);
            }));
        column.addView(login);
        transport.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View view, int position, long id) {
                boolean isSsh = TRANSPORTS[position].equals(Game.SSH);
                ssh.setVisibility(isSsh ? View.VISIBLE : View.GONE);
                login.setVisibility(isSsh ? View.GONE : View.VISIBLE);
                warning.setVisibility(TRANSPORTS[position].equals(Game.TELNET) ? View.VISIBLE : View.GONE);
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {}
        });
        column.addView(button("Save", () -> {
            Game game = new Game();
            game.name = old == null ? name.getText().toString().trim() : old.name;
            game.host = host.getText().toString().trim();
            game.transport = TRANSPORTS[transport.getSelectedItemPosition()];
            boolean isSsh = game.transport.equals(Game.SSH);
            game.user = isSsh ? user.getText().toString().trim() : "";
            game.key = isSsh ? key : "";
            game.subsystem = isSsh ? subsystem.getText().toString().trim() : "";
            try {
                game.port = Integer.parseInt(port.getText().toString());
            } catch (NumberFormatException error) {
                game.port = 0;
            }
            save(old, game, isSsh ? "" : loginName.getText().toString().trim(), isSsh ? "" : password.getText().toString());
        }));
        if (old != null)
            column.addView(button("Remove", () -> new AlertDialog.Builder(this)
                    .setMessage("Remove " + old.name + " from the list? Its scripts, map and history stay on this device. A saved login is deleted.")
                    .setNegativeButton("Cancel", null)
                    .setPositiveButton("Remove", (dialog, which) -> {
                        if (!forget(old.name))
                            return;
                        List<Game> games = Game.load(this);
                        games.removeIf(game -> game.name.equals(old.name));
                        Game.save(this, games);
                        close();
                    })
                    .show()));
        column.addView(button("Cancel", this::close));
    }

    private boolean forget(String game) {
        try {
            Logins.forget(this, game);
            return true;
        } catch (IOException error) {
            Toast.makeText(this, "The saved login could not be deleted: " + error.getMessage(), Toast.LENGTH_LONG).show();
            return false;
        }
    }

    private void save(Game old, Game game, String loginName, String password) {
        List<Game> games = Game.load(this);
        String problem = game.problem();
        if (problem == null && old == null && games.stream().anyMatch(other -> other.name.equalsIgnoreCase(game.name)))
            problem = "There is already a game with this name";
        boolean login = !loginName.isEmpty() || !password.isEmpty();
        if (problem == null && login && !(Logins.valid(loginName) && Logins.valid(password)))
            problem = "Enter both a login name and a password, or neither";
        if (problem != null) {
            Toast.makeText(this, problem, Toast.LENGTH_LONG).show();
            return;
        }
        if (login) {
            try {
                Logins.save(this, game, loginName, password);
            } catch (IOException | GeneralSecurityException error) {
                Toast.makeText(this, "The login could not be saved: " + error.getMessage(), Toast.LENGTH_LONG).show();
                return;
            }
        } else if (old == null || !Logins.server(old).equals(Logins.server(game))) {
            // It was for another server.
            boolean had = old != null && Logins.has(this, old);
            if (!forget(game.name))
                return;
            if (had)
                Toast.makeText(this, "The saved login was for the old server and is deleted", Toast.LENGTH_LONG).show();
        }
        if (old == null)
            games.add(game);
        else
            games.replaceAll(other -> other.name.equals(old.name) ? game : other);
        Game.save(this, games);
        close();
    }

    private void close() {
        away = false;
        list();
    }

    private void showKey() {
        keyButton.setText(key.isEmpty() ? "Choose private key file" : "Private key: " + key);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request != CHOOSE_KEY || result != RESULT_OK || data == null || data.getData() == null)
            return;
        try {
            key = copyKey(data.getData());
            if (away)
                showKey();
        } catch (IOException | ErrnoException | SecurityException error) {
            Toast.makeText(this, "The key could not be read: " + error.getMessage(), Toast.LENGTH_LONG).show();
        }
    }

    /** Copies the key into the app's own files, which other apps cannot read. */
    private String copyKey(Uri source) throws IOException, ErrnoException {
        String name = "key";
        try (Cursor found = getContentResolver().query(source, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (found != null && found.moveToFirst() && !found.isNull(0))
                name = found.getString(0).replaceAll("[^A-Za-z0-9._-]", "_").replaceAll("^\\.+", "_");
        }
        ByteArrayOutputStream read = new ByteArrayOutputStream();
        try (InputStream input = getContentResolver().openInputStream(source)) {
            byte[] part = new byte[4096];
            for (int n; input != null && read.size() <= LIMIT && (n = input.read(part)) >= 0;)
                read.write(part, 0, n);
        }
        byte[] text = read.toByteArray();
        if (text.length > LIMIT || !new String(text, StandardCharsets.ISO_8859_1).contains("PRIVATE KEY"))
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
        if (away)
            close();
        else
            super.onBackPressed();
    }
}
