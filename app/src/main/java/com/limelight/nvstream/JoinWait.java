package com.limelight.nvstream;

import com.limelight.LimeLog;
import com.limelight.nativeapi.NativeApiException;
import com.limelight.nativeapi.NativeGuests;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * A start that waits for the person playing to let this device in: the PC holds the launch's answer back for up to
 * 45 s, so this asks the PC beside it and says once who the start waits for. Never after {@link #close}, and never on a
 * PC that does not say so. Desktop: {@code nightjar_core::connect::join_wait}.
 */
final class JoinWait implements AutoCloseable {
    /** How long a start may take before the PC is asked: most are answered by then. */
    static final long FIRST_READ_MS = 1_000;
    /** The PC asks the person playing before anything else: a start that takes longer than these reads waits for nobody. */
    private static final int READS = 3;

    /** One read of the PC's guests. */
    interface Read {
        NativeGuests read() throws NativeApiException;
    }

    private final CountDownLatch over = new CountDownLatch(1);
    private boolean closed;

    private JoinWait() {
    }

    /** Watches until closed; {@code waiting} runs on its own thread. A null {@code read} watches nothing. */
    static JoinWait watch(Read read, Runnable waiting, long firstReadMs, long thenMs) {
        JoinWait wait = new JoinWait();
        if (read == null) return wait;
        Thread thread = new Thread(() -> wait.watch(read, waiting, firstReadMs, thenMs, READS), "Join wait");
        thread.setDaemon(true);
        thread.start();
        return wait;
    }

    private void watch(Read read, Runnable waiting, long firstReadMs, long thenMs, int reads) {
        try {
            long pause = firstReadMs;
            for (int i = 0; i < reads; i++) {
                if (over.await(pause, TimeUnit.MILLISECONDS)) return;
                pause = thenMs;
                if (read.read().asking < 0) continue;
                synchronized (this) {
                    // The start's next stage comes after these words.
                    if (!closed) waiting.run();
                }
                return;
            }
        } catch (NativeApiException e) {
            LimeLog.info("Whether this start waits to be let in was not read: " + e.getMessage());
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
