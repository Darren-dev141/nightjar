package com.limelight.workstation;

import androidx.annotation.NonNull;

import java.util.HashSet;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Finds the windows of programs that were started from here. The PC doesn't say when one opens,
 * and asking for the open windows interrupts input and picture. Its list of programs does neither
 * and tells which of them has a window, so that one is read again and again and the windows are
 * asked for only then. All times are milliseconds of one clock.
 */
final class WorkWindowSearch {
    static final long READ_MS = 1_500;
    static final long LONGEST_MS = 60_000;
    /** The windows that were asked for are there by then. */
    static final long ANSWER_MS = 2_500;

    private static final class Started {
        final long until;
        /** Work had no window then. The session itself waits for the first one. */
        final boolean first;
        boolean asked;
        boolean askedAgain;
        long askedAt;
        int windowsBefore;

        Started(long until, boolean first) {
            this.until = until;
            this.first = first;
        }

        /** A splash screen may be gone before the windows were listed. */
        boolean cameToNothing(int windows, long now) {
            return asked && !askedAgain && windows <= windowsBefore && now - askedAt >= ANSWER_MS;
        }
    }

    private final Map<Long, Started> started = new LinkedHashMap<>();
    /** Programs whose window was there when the windows were asked for. None has ended since. */
    private final Set<Long> known = new HashSet<>();
    private int windows;
    private boolean noWindow;
    private boolean reading;
    private long nextRead;

    void start(long appId, long now) {
        known.remove(appId);
        if (started.isEmpty()) nextRead = now + READ_MS;
        started.put(appId, new Started(now + LONGEST_MS, noWindow));
    }

    /** A program was started that is not looked for. */
    void forget(long appId) {
        known.remove(appId);
    }

    void clear() {
        started.clear();
        known.clear();
    }

    /** What the session shows now. A count of 0 says nothing unless {@code none} does. */
    void windows(int count, boolean none, long now) {
        noWindow = none;
        if (count == 0 && !none) return;
        if (count < windows) {
            // One ended, maybe a splash screen. Its program is looked for once more, and only
            // once: after a dialog nothing new comes, and somebody may be typing again.
            for (Started one : started.values()) {
                one.asked = false;
                one.askedAgain = true;
            }
            known.clear();
            nextRead = Math.min(nextRead, now);
        }
        windows = count;
    }

    /** Whether to read the list of programs now. True counts as a read until {@link #listed}. */
    boolean read(long now) {
        for (Iterator<Started> all = started.values().iterator(); all.hasNext(); ) {
            if (now >= all.next().until) all.remove();
        }
        if (reading || now < nextRead) return false;
        for (Started one : started.values()) {
            if (!one.asked || one.cameToNothing(windows, now)) {
                reading = true;
                nextRead = now + READ_MS;
                return true;
            }
        }
        return false;
    }

    void failed() {
        reading = false;
    }

    /** The programs of the PC. True if a window is there that the session has to ask for. */
    boolean listed(@NonNull List<WorkHostState.App> apps, long now) {
        reading = false;
        boolean ask = false;
        for (WorkHostState.App app : apps) {
            if (app.presentation == null) known.remove(app.appId);
            Started one = started.get(app.appId);
            if (one == null || app.presentation == null || noWindow) continue;
            boolean again = one.cameToNothing(windows, now);
            if (one.asked && !again) continue;
            if (one.first && started.size() == 1 && !one.asked && windows > 0) {
                // Its window is the one that the session waited for.
                one.asked = true;
                one.askedAgain = true;
                known.add(app.appId);
                continue;
            }
            asked(one, again, now);
            ask = true;
        }
        if (ask) remember(apps);
        return ask;
    }

    /**
     * Somebody chose a program that has a window. True if the session has to ask for it. Otherwise
     * it is open already, and asking would only interrupt input and picture.
     */
    boolean chosen(@NonNull List<WorkHostState.App> apps, long appId, long now) {
        int open = 0;
        for (WorkHostState.App app : apps) if (app.presentation != null) open++;
        if (known.contains(appId) || open == 1 && windows > 0) return false;
        Started one = started.get(appId);
        if (one != null) asked(one, one.askedAgain, now);
        remember(apps);
        return true;
    }

    private void asked(Started one, boolean again, long now) {
        one.asked = true;
        one.askedAgain |= again;
        one.askedAt = now;
        one.windowsBefore = windows;
    }

    private void remember(List<WorkHostState.App> apps) {
        for (WorkHostState.App app : apps) if (app.presentation != null) known.add(app.appId);
    }
}
