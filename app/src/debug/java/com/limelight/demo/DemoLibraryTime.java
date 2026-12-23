package com.limelight.demo;

import android.app.Activity;
import android.os.SystemClock;
import android.util.Log;
import android.view.View;
import android.view.ViewTreeObserver;

import androidx.recyclerview.widget.RecyclerView;

/**
 * How long a demo screen takes from the launcher's start of it to the first frame with games on it, for a library of any size
 * ("--ei games 2000"). Logs one line per screen under {@link #TAG}.
 */
final class DemoLibraryTime {
    private static final String TAG = "NjLibrary";
    /** When the launcher asked for the screen. */
    static long askedAt;

    private DemoLibraryTime() {
    }

    static void watch(Activity activity, int listId) {
        long asked = askedAt;
        if (asked == 0) return;
        askedAt = 0;
        long created = SystemClock.elapsedRealtime();
        View decor = activity.getWindow().getDecorView();
        decor.getViewTreeObserver().addOnPreDrawListener(new ViewTreeObserver.OnPreDrawListener() {
            @Override public boolean onPreDraw() {
                RecyclerView list = activity.findViewById(listId);
                if (list == null || list.getChildCount() == 0 || !list.isShown()) return true;
                decor.getViewTreeObserver().removeOnPreDrawListener(this);
                // The frame is drawn in this same message.
                decor.getHandler().postAtFrontOfQueue(() -> {
                    long now = SystemClock.elapsedRealtime();
                    Log.i(TAG, activity.getClass().getSimpleName() + " games=" + (DemoConsole.LIBRARY.length + DemoConsole.more)
                            + " askedToCards=" + (now - asked) + " createdToCards=" + (now - created));
                });
                return true;
            }
        });
    }
}
