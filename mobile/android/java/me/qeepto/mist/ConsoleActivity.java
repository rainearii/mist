package me.qeepto.mist;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.os.Message;
import android.text.InputType;
import android.util.Base64;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.JavascriptInterface;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.io.IOException;
import java.io.OutputStream;
import java.util.Objects;

/**
 * Shows the page of the open game. Going back leaves the game open.
 *
 * <p>The page comes from the client that {@link Session} runs. This screen adds what the page cannot
 * do itself: the SSH questions, choosing and saving a file and opening links in the browser. Back first closes
 * an open dialog of the page.
 */
public final class ConsoleActivity extends Activity {
    private static final int CHOOSE_FILE = 1;
    private static final int SAVE_FILE = 2;
    private static final String CLOSE_DIALOG =
            "(() => { const open = [...document.querySelectorAll('dialog[open]')].pop(); open?.close(); return !!open; })()";

    private final Runnable update = this::update;
    private FrameLayout frame;
    private TextView notice;
    private WebView web;
    private String shown;
    private Session.Prompt asked;
    private AlertDialog question;
    private ValueCallback<Uri[]> chosen;
    private byte[] saving;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        frame = new FrameLayout(this);
        notice = new TextView(this);
        notice.setGravity(Gravity.CENTER);
        notice.setTextSize(18);
        notice.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        frame.addView(notice);
        Screen.show(this, frame);
    }

    @Override
    protected void onStart() {
        super.onStart();
        Updates.opened(this);
        Session.changed = update;
        update();
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (Session.changed == update)
            Session.changed = () -> {};
        closeQuestion();
        Updates.left(this);
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        if (web != null) {
            frame.removeView(web);
            web.destroy();
        }
    }

    private void update() {
        Session.State state = Session.state;
        if (state.game == null) {
            leave();
            return;
        }
        // TalkBack reads it when the screen opens.
        setTitle(state.game);
        notice.setText(state.stopping ? "Closing " + state.game + "…" : "Connecting to " + state.game + "…");
        if (state.console != null && !state.console.equals(shown)) {
            shown = state.console;
            open(shown);
        }
        ask(state.prompt);
    }

    private void open(String console) {
        if (web != null) {
            frame.removeView(web);
            web.destroy();
        }
        web = new WebView(this);
        web.setBackgroundColor(Color.TRANSPARENT);
        web.getSettings().setJavaScriptEnabled(true);
        web.getSettings().setDomStorageEnabled(true);
        web.getSettings().setAllowFileAccess(false);
        web.getSettings().setAllowContentAccess(false);
        web.getSettings().setMediaPlaybackRequiresUserGesture(false);
        // Links open in the player's browser, never beside the console.
        web.getSettings().setSupportMultipleWindows(true);
        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                if (!request.isForMainFrame() || Objects.equals(request.getUrl().getAuthority(), Uri.parse(console).getAuthority()))
                    return false;
                browse(request.getUrl());
                return true;
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onCreateWindow(WebView view, boolean dialog, boolean gesture, Message result) {
                // Android gives the address only to a page, so this one exists until it has it.
                WebView link = new WebView(ConsoleActivity.this);
                link.setWebViewClient(new WebViewClient() {
                    @Override
                    public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                        browse(request.getUrl());
                        view.post(view::destroy);
                        return true;
                    }
                });
                ((WebView.WebViewTransport) result.obj).setWebView(link);
                result.sendToTarget();
                return true;
            }

            @Override
            public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback, FileChooserParams params) {
                if (chosen != null)
                    chosen.onReceiveValue(null);
                chosen = callback;
                // Android knows no type for Mudlet packages, so every file has to be on offer.
                startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), CHOOSE_FILE);
                return true;
            }
        });
        web.addJavascriptInterface(new Files(), "MistAndroid");
        frame.addView(web, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        notice.setVisibility(View.GONE);
        web.loadUrl(console);
        web.requestFocus();
    }

    /** What the page can ask of the app. The player picks the place, so a page can write nothing by itself. */
    private final class Files {
        @JavascriptInterface
        public void saveFile(String name, String type, String base64) {
            byte[] data = Base64.decode(base64, Base64.DEFAULT);
            runOnUiThread(() -> {
                saving = data;
                Updates.unfinished = true;
                try {
                    startActivityForResult(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                            .addCategory(Intent.CATEGORY_OPENABLE).setType(type).putExtra(Intent.EXTRA_TITLE, name), SAVE_FILE);
                } catch (ActivityNotFoundException error) {
                    Updates.unfinished = false;
                    Toast.makeText(ConsoleActivity.this, "No app can save files here", Toast.LENGTH_LONG).show();
                }
            });
        }
    }

    private void write(Uri place, byte[] data) {
        String said = "Saved";
        // "wt" also shortens a longer file that is written over.
        try (OutputStream file = getContentResolver().openOutputStream(place, "wt")) {
            file.write(data);
        } catch (IOException | RuntimeException error) {
            said = "The file was not saved";
        }
        Toast.makeText(this, said, Toast.LENGTH_LONG).show();
    }

    private void browse(Uri link) {
        if (!"https".equals(link.getScheme()) && !"http".equals(link.getScheme()))
            return;
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, link).addCategory(Intent.CATEGORY_BROWSABLE));
        } catch (ActivityNotFoundException error) {
            Toast.makeText(this, "No app can open this link", Toast.LENGTH_LONG).show();
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request == CHOOSE_FILE && chosen != null) {
            chosen.onReceiveValue(result == RESULT_OK && data != null && data.getData() != null ? new Uri[] {data.getData()} : null);
            chosen = null;
        }
        if (request == SAVE_FILE && result == RESULT_OK && data != null && data.getData() != null) {
            // Android may have ended this screen meanwhile, and the file with it.
            if (saving != null)
                write(data.getData(), saving);
            else
                Toast.makeText(this, "The file was not saved. Try again", Toast.LENGTH_LONG).show();
        }
        if (request == SAVE_FILE) {
            saving = null;
            Updates.unfinished = false;
        }
    }

    private void ask(Session.Prompt prompt) {
        if (prompt == asked)
            return;
        closeQuestion();
        asked = prompt;
        if (prompt == null)
            return;
        AlertDialog.Builder builder = new AlertDialog.Builder(this)
                .setCancelable(false)
                .setNegativeButton("Cancel", (dialog, button) -> Session.answer(prompt, null));
        if (prompt.fingerprint != null) {
            question = builder.setTitle("Is this the right server?")
                    .setMessage("First connection to " + prompt.address + ".\n\nIts fingerprint is\n" + prompt.fingerprint
                            + "\n\nContinue only if it matches the one the game publishes.")
                    .setPositiveButton("Trust", (dialog, button) -> Session.answer(prompt, "trust"))
                    .show();
        } else {
            EditText passphrase = new EditText(this);
            passphrase.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
            question = builder.setTitle("Passphrase for your SSH key")
                    .setView(passphrase)
                    .setPositiveButton("Unlock", (dialog, button) -> Session.answer(prompt, passphrase.getText().toString()))
                    .show();
        }
    }

    // The question itself stays open in the session and is asked again.
    private void closeQuestion() {
        if (question != null)
            question.dismiss();
        question = null;
        asked = null;
    }

    @Override
    @SuppressWarnings("deprecation") // The replacement needs Android 13.
    public void onBackPressed() {
        if (web == null) {
            leave();
            return;
        }
        web.evaluateJavascript(CLOSE_DIALOG, closed -> {
            if (!"true".equals(closed))
                leave();
        });
    }

    /** The list is not below this screen when the notification opened it. */
    private void leave() {
        startActivity(new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP));
        finish();
    }
}
