package com.limelight.nativeapi;

import androidx.annotation.VisibleForTesting;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArraySet;

/**
 * The last GET /capabilities each host answered in this process, as the {@code capabilities} op returned it, for
 * menus that decide without asking the host (see
 * {@link com.limelight.nvstream.http.HostCapabilities#withNativeCapabilities}). The computer manager reads every
 * native host's capabilities when a poll first finds it online and again while it polls, so a menu opened after that
 * knows them and a permission changed in the console arrives within half a minute. It lacks the file permissions the {@code files.capabilities} op adds: gate files on that op, not on this.
 */
public final class KnownCapabilities {
    /** Observer invoked after native capabilities JSON is cached for a host. */
    public interface Listener {
        void onCapabilitiesRecorded(String hostUuid);
    }

    // A read is also its own identity token. A late response cannot restore a revoked grant.
    static final class Read {
        final String last;
        final boolean current;

        Read(String last, boolean current) {
            this.last = last;
            this.current = current;
        }
    }

    private static final Map<String, Read> byHost = new ConcurrentHashMap<>();
    private static volatile Listener listener;
    private static final CopyOnWriteArraySet<Listener> observers = new CopyOnWriteArraySet<>();

    /** Foreground pages also need withdrawals, without replacing the Hub sync callback. */
    public static void observe(Listener observer) {
        observers.add(observer);
    }

    public static void removeObserver(Listener observer) {
        observers.remove(observer);
    }

    private KnownCapabilities() {
    }

    public static void setListener(Listener newListener) {
        listener = newListener;
    }

    static Read begin(String hostUuid) {
        if (hostUuid == null) return null;
        return byHost.compute(hostUuid, (id, prior) -> prior == null
                ? new Read(null, false) : new Read(prior.last, prior.current));
    }

    @VisibleForTesting
    static void record(String hostUuid, String json) {
        finish(hostUuid, begin(hostUuid), json);
    }

    static void finish(String hostUuid, Read request, String json) {
        if (request == null) return;
        Read result = json == null ? new Read(request.last, false) : new Read(json, true);
        if (!byHost.replace(hostUuid, request, result)) return;
        for (Listener observer : observers) observer.onCapabilitiesRecorded(hostUuid);
        Listener active = listener;
        if (json != null && active != null) active.onCapabilitiesRecorded(hostUuid);
    }

    /** Existing menus can use the last known listing while offline. */
    public static String of(String hostUuid) {
        Read entry = hostUuid == null ? null : byHost.get(hostUuid);
        return entry == null ? null : entry.last;
    }

    /** Work requires a successful listing since the last disconnect or failed read. */
    public static String current(String hostUuid) {
        Read entry = hostUuid == null ? null : byHost.get(hostUuid);
        return entry != null && entry.current ? entry.last : null;
    }

    public static void disconnected(String hostUuid) {
        if (hostUuid == null) return;
        Read old = byHost.get(hostUuid);
        if (old == null) return;
        byHost.computeIfPresent(hostUuid, (id, entry) -> new Read(entry.last, false));
        for (Listener observer : observers) observer.onCapabilitiesRecorded(hostUuid);
    }

    /** Clears cached native capabilities when a host is forgotten or unpaired. */
    public static void forget(String hostUuid) {
        if (hostUuid != null && byHost.remove(hostUuid) != null) {
            for (Listener observer : observers) observer.onCapabilitiesRecorded(hostUuid);
        }
    }

    @VisibleForTesting
    public static void clear() {
        byHost.clear();
    }
}
