/** Android ClipboardManager bridge for live Nightjar Workstation clipboard sync. */
package com.limelight.workstation;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.os.PersistableBundle;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Bridges the Android local clipboard to a live Work session. It strictly checks the host
 * grants ({@link WorkHostState.Grants#clipboardRead} for host-to-device pastes and
 * {@link WorkHostState.Grants#clipboardWrite} for device-to-host copies) on every poll and
 * change, suppresses echo loops using host revision tracking and last-applied text, and detaches
 * the platform listener immediately on detach, revocation, handoff or isolation loss. Clipboard
 * contents are never logged or included in string representations.
 *
 * <p>{@link LocalClipboard} is injectable so JVM/Robolectric tests never touch Android IPC.
 */
public final class WorkClipboardBridge {
    /** Receives local clipboard text that the session may write to the host. */
    public interface Listener {
        void onLocalClipboardText(@NonNull String text);
    }

    /** Testable local clipboard seam. */
    public interface LocalClipboard {
        @Nullable String readText();

        boolean writeText(@NonNull String text);

        void setListener(@Nullable Runnable listener);

        void clearListener();
    }

    private final LocalClipboard clipboard;
    @Nullable private Listener listener;
    private boolean readGranted;
    private boolean writeGranted;
    private boolean listening;
    private long lastIncomingRevision;
    @Nullable private String lastRemoteText;
    @Nullable private String lastSentText;
    private boolean applyingRemote;

    /** Uses the platform {@link ClipboardManager} when {@code context} is available. */
    public WorkClipboardBridge(@Nullable Context context, @NonNull Listener listener) {
        this(context == null ? new NullClipboard() : new AndroidClipboard(context), listener);
    }

    /** Test/preview constructor with an injectable local clipboard seam. */
    public WorkClipboardBridge(@NonNull LocalClipboard clipboard, @Nullable Listener listener) {
        if (clipboard == null) throw new IllegalArgumentException("clipboard");
        this.clipboard = clipboard;
        this.listener = listener;
    }

    /** Replaces the local-clipboard listener (wired by the session controller). */
    public synchronized void setListener(@Nullable Listener listener) {
        this.listener = listener;
    }

    /**
     * Applies current host grants and local user toggles, double-checking the raw
     * {@code grants.clipboardRead} / {@code grants.clipboardWrite} fields before enabling either
     * direction.
     */
    public synchronized void sync(@Nullable WorkHostState.Grants grants,
                                  boolean readToggle, boolean writeToggle) {
        boolean read = grants != null && grants.clipboardRead && readToggle;
        boolean write = grants != null && grants.clipboardWrite && writeToggle;
        updateGrants(read, write);
    }

    /** Enables or disables the two clipboard directions; disables detach the platform listener. */
    public synchronized void updateGrants(boolean read, boolean write) {
        if (readGranted == read && writeGranted == write) return;
        readGranted = read;
        writeGranted = write;
        if (!read && !write) {
            clearTracking();
        }
        if (write) {
            if (!listening) {
                clipboard.setListener(this::onLocalClipboardChanged);
                listening = true;
            }
        } else if (listening) {
            clipboard.clearListener();
            listening = false;
        }
        if (!read) {
            // Never apply a stale remote paste after read access is withdrawn.
            lastRemoteText = null;
        }
    }

    /**
     * Applies one granted host clipboard item. Returns true only when it was written locally.
     * Revisions must advance monotonically; echoed remote text and empty items are ignored.
     */
    public synchronized boolean applyRemote(long revision, @Nullable String text) {
        if (!readGranted || text == null || text.isEmpty()) return false;
        if (revision <= lastIncomingRevision) return false;
        lastIncomingRevision = revision;
        if (text.equals(lastSentText) || text.equals(lastRemoteText)) {
            return false;
        }
        String previousRemote = lastRemoteText;
        lastRemoteText = text;
        applyingRemote = true;
        boolean written;
        try {
            written = clipboard.writeText(text);
        } catch (RuntimeException failure) {
            written = false;
        } finally {
            applyingRemote = false;
        }
        if (!written) lastRemoteText = previousRemote;
        return written;
    }

    /** Called by the platform clipboard listener when local clipboard content changes. */
    public synchronized void onLocalClipboardChanged() {
        if (!writeGranted || applyingRemote) return;
        String text;
        try {
            text = clipboard.readText();
        } catch (RuntimeException failure) {
            return;
        }
        if (text == null || text.isEmpty()) return;
        // Suppress synchronous or delayed echoes of remote text we wrote or local duplicates.
        if (text.equals(lastRemoteText) || text.equals(lastSentText)) return;
        lastSentText = text;
        if (listener != null) listener.onLocalClipboardText(text);
    }

    /** Detaches the platform listener and clears every piece of clipboard tracking state. */
    public synchronized void detach() {
        if (listening) {
            clipboard.clearListener();
            listening = false;
        }
        readGranted = false;
        writeGranted = false;
        clearTracking();
    }

    public synchronized boolean isReadGranted() {
        return readGranted;
    }

    public synchronized boolean isWriteGranted() {
        return writeGranted;
    }

    public synchronized boolean isListening() {
        return listening;
    }

    public synchronized long lastIncomingRevision() {
        return lastIncomingRevision;
    }

    private void clearTracking() {
        lastIncomingRevision = 0;
        lastRemoteText = null;
        lastSentText = null;
        applyingRemote = false;
    }

    @Override
    public String toString() {
        return "WorkClipboardBridge{listening=" + isListening()
                + ",read=" + isReadGranted() + ",write=" + isWriteGranted() + "}";
    }

    private static final class NullClipboard implements LocalClipboard {
        @Override
        @Nullable
        public String readText() {
            return null;
        }

        @Override
        public boolean writeText(@NonNull String text) {
            return false;
        }

        @Override
        public void setListener(@Nullable Runnable listener) {
        }

        @Override
        public void clearListener() {
        }
    }

    private static final class AndroidClipboard implements LocalClipboard {
        @Nullable private final ClipboardManager manager;
        @Nullable private Runnable listener;
        private final ClipboardManager.OnPrimaryClipChangedListener platformListener =
                () -> {
                    Runnable current = listener;
                    if (current != null) current.run();
                };

        AndroidClipboard(@NonNull Context context) {
            ClipboardManager service = null;
            try {
                Object raw = context.getSystemService(Context.CLIPBOARD_SERVICE);
                if (raw instanceof ClipboardManager) service = (ClipboardManager) raw;
            } catch (RuntimeException ignored) {
            }
            this.manager = service;
        }

        @Override
        @Nullable
        public String readText() {
            if (manager == null) return null;
            try {
                ClipData clip = manager.getPrimaryClip();
                if (clip == null || clip.getItemCount() == 0) return null;
                ClipData.Item item = clip.getItemAt(0);
                CharSequence text = item == null ? null : item.getText();
                return text == null ? null : text.toString();
            } catch (RuntimeException denied) {
                return null;
            }
        }

        @Override
        public boolean writeText(@NonNull String text) {
            if (manager == null) return false;
            try {
                ClipData clip = ClipData.newPlainText(
                        com.limelight.BuildConfig.BRAND_NAME, text);
                PersistableBundle extras = new PersistableBundle();
                extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
                clip.getDescription().setExtras(extras);
                manager.setPrimaryClip(clip);
                return true;
            } catch (RuntimeException denied) {
                return false;
            }
        }

        @Override
        public void setListener(@Nullable Runnable listener) {
            if (manager == null) {
                this.listener = null;
                return;
            }
            if (this.listener != null) {
                try {
                    manager.removePrimaryClipChangedListener(platformListener);
                } catch (RuntimeException ignored) {
                }
            }
            this.listener = listener;
            if (listener != null) {
                try {
                    manager.addPrimaryClipChangedListener(platformListener);
                } catch (RuntimeException ignored) {
                    this.listener = null;
                }
            }
        }

        @Override
        public void clearListener() {
            setListener(null);
        }
    }
}
