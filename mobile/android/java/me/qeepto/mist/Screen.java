package me.qeepto.mist;

import android.app.Activity;
import android.graphics.Insets;
import android.os.Build;
import android.view.View;
import android.view.WindowInsets;

/** Recent Android versions draw apps below the system bars and the keyboard. */
final class Screen {
    private Screen() {}

    @SuppressWarnings("deprecation") // The replacements need Android 11.
    static void show(Activity activity, View view) {
        view.setOnApplyWindowInsetsListener((target, all) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                Insets edge = all.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                target.setPadding(edge.left, edge.top, edge.right, edge.bottom);
                return WindowInsets.CONSUMED;
            }
            target.setPadding(all.getSystemWindowInsetLeft(), all.getSystemWindowInsetTop(),
                    all.getSystemWindowInsetRight(), all.getSystemWindowInsetBottom());
            return all.consumeSystemWindowInsets();
        });
        activity.setContentView(view);
    }
}
