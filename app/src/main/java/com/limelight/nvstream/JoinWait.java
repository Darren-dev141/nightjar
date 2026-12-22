package com.limelight.nvstream;

import com.limelight.LimeLog;
import com.limelight.nativeapi.NativeApiException;
import com.limelight.nativeapi.NativeGuests;
import com.limelight.nativeapi.NativeSession;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * A start that waits for the person playing to let this device in, or for Steam on the PC to change to the account
 * chosen for this device: the PC holds the launch's answer back for up to a minute and a half, so this asks the PC
 * beside it and says once what the start waits for. Never after {@link #close}, and never on a PC that does not say so.
 * Desktop: {@code nightjar_core::connect::join_wait}.
 */
final class JoinWait implements AutoCloseable {
    /** How long a start may take before the PC is asked: most are answered by then. */
    static final long FIRST_READ_MS = 1_000;
    /** The PC asks the person playing before anything else: a start that takes longer than these reads waits for nobody. */
    private static final int GUEST_READS = 3;
    /** Longer than the PC waits for Steam. */
    private static final int READS = 60;

    /** One read of the PC's guests. */
    interface Read {
        NativeGuests read() throws NativeApiException;
    }

    /** One read of the PC's session. */
    interface SessionRead {
        NativeSession read() throws NativeApiException;
    }

    private final CountDownLatch over = new CountDownLatch(1);
    private boolean closed;

    private JoinWait() {
    }

    /**
     * Watches until closed; {@code joins} (to be let in) or {@code steam} (another account) runs on its own thread. A
     * null {@code guests} watches nothing.
     */
    static JoinWait watch(Read guests, SessionRead session, Runnable joins, Runnable steam,
                          long firstReadMs, long thenMs) {
        JoinWait wait = new JoinWait();
        if (guests == null) return wait;
        Thread thread = new Thread(() -> wait.run(guests, session, joins, steam, firstReadMs, thenMs), "Join wait");
        thread.setDaemon(true);
        thread.start();
        return wait;
    }

    private static boolean asksToJoin(Read guests) {
        try {
            return guests.read().asking >= 0;
        } catch (NativeApiException e) {
            return false;
        }
    }

    private void run(Read guests, SessionRead session, Runnable joins, Runnable steam, long firstReadMs, long thenMs) {
        try {
            long pause = firstReadMs;
            for (int i = 0; i < READS; i++) {
                if (over.await(pause, TimeUnit.MILLISECONDS)) return;
                pause = thenMs;
                Runnable waiting;
                if (i < GUEST_READS && asksToJoin(guests)) waiting = joins;
                else if (session.read().changesSteamAccount) waiting = steam;
                else continue;
                synchronized (this) {
                    // The start's next stage comes after these words.
                    if (!closed) waiting.run();
                }
                return;
            }
        } catch (NativeApiException e) {
            LimeLog.info("What this start waits for was not read: " + e.getMessage());
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    @Override
    public void close() {
        synchronized (this) {
            closed = true;
        }
        over.countDown();
    }
}
