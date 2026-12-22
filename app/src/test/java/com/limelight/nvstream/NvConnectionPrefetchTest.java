/** When a stream's start uses the PC's state that was asked for before it. */
package com.limelight.nvstream;

import org.junit.Test;

import java.io.IOException;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicLong;

import static org.junit.Assert.*;

public class NvConnectionPrefetchTest {
    private final AtomicLong now = new AtomicLong();

    private NvConnectionPrefetch.Answer answer(String serverInfo) {
        return new NvConnectionPrefetch.Answer(null, serverInfo);
    }

    @Test(timeout = 30_000)
    public void aStartWaitsForTheAnswerThatIsOnItsWay() throws Exception {
        CountDownLatch started = new CountDownLatch(1);
        NvConnectionPrefetch prefetch = new NvConnectionPrefetch(() -> {
            started.await();
            return answer("info");
        }, now::get);
        now.set(NvConnectionPrefetch.FRESH_MS);
        Thread later = new Thread(started::countDown);
        later.start();
        assertEquals("info", prefetch.take().serverInfo);
        later.join();
    }

    @Test(timeout = 30_000)
    public void anOldAnswerIsAskedForAgain() throws Exception {
        NvConnectionPrefetch prefetch = new NvConnectionPrefetch(() -> answer("info"), now::get);
        now.set(NvConnectionPrefetch.FRESH_MS + 1);
        assertNull(prefetch.take());
    }

    @Test(timeout = 30_000)
    public void aFailureBeforeTheStartIsNotTheStarts() throws Exception {
        CountDownLatch failed = new CountDownLatch(1);
        NvConnectionPrefetch prefetch = new NvConnectionPrefetch(() -> {
            try {
                throw new IOException("the network was still waking up");
            } finally {
                failed.countDown();
            }
        }, now::get);
        assertTrue(failed.await(20, TimeUnit.SECONDS));
        // The task ends a moment after its body did; until then its failure still counts as the start's.
        for (;;) {
            try {
                assertNull(prefetch.take());
                return;
            } catch (IOException stillEnding) {
                Thread.sleep(1);
            }
        }
    }

    @Test(timeout = 30_000)
    public void aFailureTheStartWaitedForIsReportedOnce() throws Exception {
        CountDownLatch waiting = new CountDownLatch(1);
        NvConnectionPrefetch prefetch = new NvConnectionPrefetch(() -> {
            waiting.await();
            throw new IOException("the PC did not answer");
        }, () -> {
            // The start reads the clock after it saw the request still running.
            if (now.getAndIncrement() > 0) waiting.countDown();
            return 0;
        });
        IOException failure = assertThrows(IOException.class, prefetch::take);
        assertEquals("the PC did not answer", failure.getMessage());
    }
}
