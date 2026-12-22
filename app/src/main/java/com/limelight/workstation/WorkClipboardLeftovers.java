/** Clears what an ended Work session left on the device's clipboard as soon as Nightjar can see it again. */
package com.limelight.workstation;

import android.app.Activity;
import android.app.Application;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import android.os.PersistableBundle;
import android.view.View;
import android.view.ViewTreeObserver;

import com.limelight.GameSecondary;

import java.io.File;
import java.util.Map;
import java.util.Set;
import java.util.WeakHashMap;
import java.util.concurrent.ConcurrentHashMap;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Since Android 10 an app without the focus can't see whose text is on the clipboard. So a session that ends while
 * another app is in front, or with Nightjar itself, can't clear it. Every copy from Work carries its session's name;
 * whenever one of Nightjar's windows gets the focus, one whose session is over goes.
 */
public final class WorkClipboardLeftovers implements Application.ActivityLifecycleCallbacks {
    private static final String OWNER_KEY = "com.limelight.workstation.CLIP_OWNER";
    /** Sessions of this process that still own what they put on the clipboard. */
    static final Set<String> LIVE = ConcurrentHashMap.newKeySet();

    private final Map<Activity, ViewTreeObserver.OnWindowFocusChangeListener> watched = new WeakHashMap<>();
    private boolean started;

    private WorkClipboardLeftovers() {
    }

    public static void install(@NonNull Application application) {
        application.registerActivityLifecycleCallbacks(new WorkClipboardLeftovers());
    }

    /** Names {@code owner} in a copy from Work and keeps the copy until {@link #retire}. */
    static void mark(@NonNull PersistableBundle extras, @NonNull String owner) {
        LIVE.add(owner);
        extras.putString(OWNER_KEY, owner);
    }

    static void retire(@NonNull String owner) {
        LIVE.remove(owner);
    }

    /** The session a copy came from; null for any other copy. */
    @Nullable
    static String ownerOf(@Nullable ClipDescription description) {
        PersistableBundle extras = description == null ? null : description.getExtras();
        return extras == null ? null : extras.getString(OWNER_KEY);
    }

    static void empty(@NonNull ClipboardManager manager) {
        if (Build.VERSION.SDK_INT >= 28) manager.clearPrimaryClip();
        else manager.setPrimaryClip(ClipData.newPlainText("", ""));
    }

    /** The folder of the one picture from Work that is on the clipboard. */
    static File pictures(@NonNull Context context) {
        return new File(new File(context.getCacheDir(), "clipboard"), "work");
    }

    static void deletePictures(@NonNull Context context) {
        File[] files = pictures(context).listFiles();
        if (files == null) return;
        for (File file : files) {
            if (file.isFile()) file.delete();
        }
    }

    static void clear(@NonNull Context context) {
        try {
            ClipboardManager manager = context.getSystemService(ClipboardManager.class);
            // The description alone: reading the text itself would show Android's paste notice.
            String owner = manager == null ? null : ownerOf(manager.getPrimaryClipDescription());
            if (owner != null && !LIVE.contains(owner)) empty(manager);
        } catch (RuntimeException ignored) {
            // The next focus tries again.
        }
    }

    @Override
    public void onActivityResumed(@NonNull Activity activity) {
        // The second screen's stream is a process of its own and knows nothing of the sessions here.
        if (activity instanceof GameSecondary || watched.containsKey(activity)) return;
        if (!started) {
            started = true;
            // A picture that a Nightjar which was killed left in its folder.
            Context app = activity.getApplicationContext();
            WorkFileStore.ioExecutor().execute(() -> {
                if (LIVE.isEmpty()) deletePictures(app);
            });
        }
        View view = activity.getWindow().getDecorView();
        ViewTreeObserver.OnWindowFocusChangeListener listener = focused -> {
            if (focused) clear(activity);
        };
        watched.put(activity, listener);
        view.getViewTreeObserver().addOnWindowFocusChangeListener(listener);
        if (view.hasWindowFocus()) clear(activity);
    }

    @Override
    public void onActivityPaused(@NonNull Activity activity) {
        ViewTreeObserver.OnWindowFocusChangeListener listener = watched.remove(activity);
        if (listener != null) {
            activity.getWindow().getDecorView().getViewTreeObserver().removeOnWindowFocusChangeListener(listener);
        }
    }

    @Override public void onActivityCreated(@NonNull Activity activity, @Nullable Bundle state) { }
    @Override public void onActivityStarted(@NonNull Activity activity) { }
    @Override public void onActivityStopped(@NonNull Activity activity) { }
    @Override public void onActivitySaveInstanceState(@NonNull Activity activity, @NonNull Bundle state) { }
    @Override public void onActivityDestroyed(@NonNull Activity activity) { }
}
