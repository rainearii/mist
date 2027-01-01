package me.qeepto.mist;

import android.app.Activity;
import android.content.res.ColorStateList;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.InputType;
import android.text.SpannableString;
import android.text.Spanned;
import android.text.TextPaint;
import android.text.TextUtils;
import android.text.method.LinkMovementMethod;
import android.text.style.ForegroundColorSpan;
import android.text.style.MetricAffectingSpan;
import android.text.style.RelativeSizeSpan;
import android.text.style.URLSpan;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Switch;
import android.widget.TextView;
import java.io.IOException;
import java.io.InputStream;
import java.util.function.Consumer;

/** The parts that the screens of {@link MainActivity} are made of. */
final class Views {
    static final int WRAP = LinearLayout.LayoutParams.WRAP_CONTENT, FILL = LinearLayout.LayoutParams.MATCH_PARENT;
    static final int QUIET = 0xff9fb0ba, LINE = 0xff25323a, MAIN = 0xff1f7480, OTHER = 0xff1e2a32;
    private static final int LIGHT = 0xffe6edf1, BLUE = 0xff93deee, GOLD = 0xfffebc1d, RUST = 0xffd86a34;
    private static final int[] TILES = {0xff1f484b, 0xff46345f, 0xff2a4a37, 0xff5c3e22, 0xff27436b, 0xff5b2b2c};

    private final Activity activity;

    Views(Activity activity) {
        this.activity = activity;
    }

    int size(int dp) {
        return Math.round(dp * activity.getResources().getDisplayMetrics().density);
    }

    LinearLayout column() {
        LinearLayout column = new LinearLayout(activity);
        column.setOrientation(LinearLayout.VERTICAL);
        return column;
    }

    /** Android tints what has the focus after a key was pressed: here that is the whole screen. */
    ScrollView scroll() {
        ScrollView scroll = new ScrollView(activity);
        scroll.setDefaultFocusHighlightEnabled(false);
        return scroll;
    }

    TextView text(String value) {
        TextView view = new TextView(activity);
        view.setText(value);
        view.setTextSize(16);
        // A screen reader says "M asterisk st".
        if (value.contains("M*st"))
            view.setContentDescription(value.replace("M*st", "Mist"));
        return view;
    }

    TextView note(String value) {
        TextView view = text(value);
        view.setTextSize(14);
        view.setTextColor(QUIET);
        return view;
    }

    /** A text with links: a text, then a link and its address, then a text and so on. */
    TextView links(String... parts) {
        TextView view = note("");
        for (int i = 0; i < parts.length; i++) {
            SpannableString part = new SpannableString(parts[i]);
            if (i % 3 == 1)
                part.setSpan(new URLSpan(parts[++i]), 0, part.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            view.append(part);
        }
        view.setMovementMethod(LinkMovementMethod.getInstance());
        view.setLinkTextColor(0xff7fc8c0);
        return view;
    }

    /** A text that TalkBack reads by itself. It reads one that changes, not one that is there from the start. */
    void announce(TextView view, String value) {
        view.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        view.post(() -> view.setText(value));
    }

    TextView heading(String value, int size) {
        TextView heading = text(value);
        heading.setTextSize(size);
        if (Build.VERSION.SDK_INT >= 28)
            heading.setAccessibilityHeading(true);
        return heading;
    }

    Button button(String label, Runnable action) {
        Button button = new Button(activity);
        button.setText(label);
        button.setAllCaps(false);
        button.setOnClickListener(view -> action.run());
        return button;
    }

    /** A button over the whole width. */
    Button wide(String label, int color, Runnable action) {
        Button button = button(label, action);
        button.setBackgroundTintList(ColorStateList.valueOf(color));
        button.setTextColor(Color.WHITE);
        button.setMinHeight(size(56));
        return button;
    }

    EditText field(LinearLayout column, String label, String value, int type) {
        TextView name = text(label);
        name.setPadding(0, size(8), 0, 0);
        column.addView(name);
        EditText field = new EditText(activity);
        field.setInputType(type);
        field.setText(value);
        field.setId(View.generateViewId());
        name.setLabelFor(field.getId());
        column.addView(field);
        return field;
    }

    static int plain() {
        return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
    }

    View line() {
        View line = new View(activity);
        line.setBackgroundColor(LINE);
        line.setLayoutParams(new LinearLayout.LayoutParams(FILL, Math.max(1, size(1))));
        return line;
    }

    /** Makes a group of texts one thing to press. */
    void pressable(View view, Runnable action) {
        TypedValue pressed = new TypedValue();
        activity.getTheme().resolveAttribute(android.R.attr.selectableItemBackground, pressed, true);
        view.setBackgroundResource(pressed.resourceId);
        if (action != null)
            view.setOnClickListener(any -> action.run());
        role(view, Button.class.getName(), null);
    }

    void role(View view, String type, String name) {
        view.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
                super.onInitializeAccessibilityNodeInfo(host, info);
                info.setClassName(type);
                if (name != null)
                    info.getExtras().putCharSequence("AccessibilityNodeInfo.roleDescription", name);
            }
        });
    }

    /** A switch with an explanation, which a screen reader reads with it. */
    Switch toggle(String label, String about, boolean on, Consumer<Boolean> action) {
        SpannableString text = new SpannableString(about.isEmpty() ? label : label + "\n" + about);
        if (!about.isEmpty()) {
            text.setSpan(new RelativeSizeSpan(.875f), label.length(), text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            text.setSpan(new ForegroundColorSpan(QUIET), label.length(), text.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        Switch view = new Switch(activity);
        view.setText(text);
        if (about.contains("M*st"))
            view.setContentDescription(text.toString().replace("M*st", "Mist"));
        view.setTextSize(16);
        view.setMinHeight(size(56));
        view.setPadding(size(4), 0, size(4), 0);
        view.setSwitchPadding(size(12));
        view.setChecked(on);
        view.setOnCheckedChangeListener((any, now) -> action.accept(now));
        return view;
    }

    /** A framed part of a page that says something new. */
    LinearLayout card(String title) {
        LinearLayout card = column();
        GradientDrawable frame = new GradientDrawable();
        frame.setColor(0xff13272b);
        frame.setStroke(Math.max(1, size(1)), MAIN);
        frame.setCornerRadius(size(8));
        card.setBackground(frame);
        card.setPadding(size(14), size(12), size(14), size(10));
        card.addView(heading(title, 16));
        LinearLayout.LayoutParams space = new LinearLayout.LayoutParams(FILL, WRAP);
        space.topMargin = size(14);
        card.setLayoutParams(space);
        return card;
    }

    /** Two buttons beside each other, the first one is the usual choice. */
    View pair(String first, Runnable yes, String second, Runnable no) {
        LinearLayout pair = new LinearLayout(activity);
        pair.addView(wide(first, MAIN, yes), new LinearLayout.LayoutParams(0, WRAP, 1));
        pair.addView(wide(second, OTHER, no), new LinearLayout.LayoutParams(0, WRAP, 1));
        return pair;
    }

    /** A line that opens another page. */
    View row(String label, String value, Runnable action) {
        LinearLayout row = new LinearLayout(activity);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setMinimumHeight(size(52));
        row.setPadding(size(2), size(8), size(2), size(8));
        row.addView(text(label), new LinearLayout.LayoutParams(0, WRAP, 1));
        TextView state = note(value), arrow = note(" ›");
        state.setGravity(Gravity.END);
        arrow.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        row.addView(state);
        row.addView(arrow);
        pressable(row, action);
        return row;
    }

    TextView tab(String label, boolean selected, Runnable action) {
        TextView tab = text(label);
        tab.setGravity(Gravity.CENTER);
        tab.setMinHeight(size(48));
        tab.setTextColor(selected ? LIGHT : QUIET);
        pressable(tab, action);
        role(tab, TextView.class.getName(), "tab");
        tab.setSelected(selected);
        return tab;
    }

    /** The game's own picture, or its name on a colour. The name is always beside it as text. */
    View banner(String name, String badge, int textSize) {
        if (!badge.isEmpty()) {
            ImageView picture = new ImageView(activity);
            picture.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            try (InputStream file = activity.getAssets().open(badge)) {
                picture.setImageBitmap(BitmapFactory.decodeStream(file));
            } catch (IOException error) {
                throw new IllegalStateException("The listed games are damaged", error);
            }
            round(picture, Color.TRANSPARENT);
            return picture;
        }
        TextView plain = new TextView(activity);
        plain.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        plain.setText(name);
        plain.setTextSize(TypedValue.COMPLEX_UNIT_DIP, textSize);
        plain.setTextColor(Color.WHITE);
        plain.setTypeface(Typeface.DEFAULT_BOLD);
        plain.setGravity(Gravity.CENTER);
        plain.setMaxLines(2);
        plain.setEllipsize(TextUtils.TruncateAt.END);
        plain.setPadding(size(8), 0, size(8), 0);
        // From the name, so that it stays the same when the list changes.
        round(plain, TILES[Math.floorMod(name.hashCode(), TILES.length)]);
        return plain;
    }

    private void round(View view, int color) {
        GradientDrawable back = new GradientDrawable();
        back.setColor(color);
        back.setCornerRadius(size(6));
        view.setBackground(back);
        view.setClipToOutline(true);
    }

    LinearLayout.LayoutParams small() {
        return new LinearLayout.LayoutParams(size(160), size(40));
    }

    /** As wide as the page and four times as wide as high. */
    View large(View banner) {
        FrameLayout frame = new FrameLayout(activity) {
            @Override
            protected void onMeasure(int width, int height) {
                int wide = Math.min(MeasureSpec.getSize(width), size(480));
                super.onMeasure(MeasureSpec.makeMeasureSpec(wide, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(wide / 4, MeasureSpec.EXACTLY));
            }
        };
        frame.addView(banner);
        LinearLayout.LayoutParams place = new LinearLayout.LayoutParams(FILL, WRAP);
        place.bottomMargin = size(12);
        frame.setLayoutParams(place);
        return frame;
    }

    /** Beside the banner and never on it: the banner is the game's own. */
    TextView flag(boolean curated) {
        TextView flag = note("");
        flag.setTextSize(12);
        flag.setTypeface(Typeface.DEFAULT_BOLD);
        GradientDrawable back = new GradientDrawable();
        back.setColor(0xff0b1418);
        back.setStroke(size(1), curated ? BLUE : QUIET);
        back.setCornerRadius(size(3));
        flag.setBackground(back);
        flag.setPadding(size(6), size(2), size(6), size(2));
        if (!curated) {
            // The name as MUIndex writes it on its site, in its colours.
            SpannableString index = new SpannableString("mu*index");
            index.setSpan(new ForegroundColorSpan(0xff35d29a), 2, 3, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            flag.setText(index);
            flag.setTextColor(0xffe8eaec);
            flag.setContentDescription("from MUIndex");
            return flag;
        }
        SpannableString mist = new SpannableString("M*st");
        mist.setSpan(new MetricAffectingSpan() {
            @Override
            public void updateMeasureState(TextPaint paint) {
                paint.baselineShift += size(2);
            }

            @Override
            public void updateDrawState(TextPaint paint) {
                updateMeasureState(paint);
                paint.setColor(GOLD);
            }
        }, 1, 2, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        mist.setSpan(new ForegroundColorSpan(RUST), 2, 4, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        flag.setText(mist);
        flag.setTextColor(BLUE);
        flag.setContentDescription("listed with Mist");
        return flag;
    }
}
