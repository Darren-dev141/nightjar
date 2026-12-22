package com.limelight.nvstream;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import com.limelight.nativeapi.NativeApiException;
import com.limelight.nativeapi.NativeGuests;

import org.junit.Test;

import java.util.Collections;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

/** A start that waits to be let in says so once while it waits, and no other start says anything. */
public class JoinWaitTest {
    private static NativeGuests asking(int id) {
        return new NativeGuests(false, -1, id, "TV", NativeGuests.CONTROLLER, 4, 1, -1,
                Collections.emptyList(), Collections.emptyList());
    }

    @Test
    public void aStartThatWaitsToBeLetInSaysSoOnce() throws Exception {
        AtomicInteger reads = new AtomicInteger();
        CountDownLatch said = new CountDownLatch(1);
        try (JoinWait ignored = JoinWait.watch(() -> asking(reads.incrementAndGet() == 1 ? -1 : 3), said::countDown, 1, 1)) {
            assertTrue(said.await(30, TimeUnit.SECONDS));
        }
        assertEquals("it asks no more once it was said", 2, reads.get());
    }

    @Test
    public void anAnswerAfterTheStartSaysNothing() throws Exception {
        CountDownLatch reading = new CountDownLatch(1);
        CountDownLatch answer = new CountDownLatch(1);
        AtomicInteger said = new AtomicInteger();
        Thread[] watcher = new Thread[1];
        try (JoinWait ignored = JoinWait.watch(() -> {
            watcher[0] = Thread.currentThread();
            reading.countDown();
            try {
                answer.await();
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
            return asking(3);
        }, said::incrementAndGet, 1, 1)) {
            assertTrue(reading.await(30, TimeUnit.SECONDS));
        }
        answer.countDown();
        watcher[0].join();
        assertEquals(0, said.get());
    }

    @Test
    public void aPcThatDoesNotAnswerIsNotAskedAgain() throws Exception {
        AtomicInteger reads = new AtomicInteger();
        CountDownLatch read = new CountDownLatch(1);
        Thread[] watcher = new Thread[1];
        try (JoinWait ignored = JoinWait.watch(() -> {
            watcher[0] = Thread.currentThread();
            reads.incrementAndGet();
            read.countDown();
            throw new NativeApiException(NativeApiException.Kind.NOT_FOUND, "no such route");
        }, () -> { throw new AssertionError("nobody waits"); }, 1, 1)) {
            assertTrue(read.await(30, TimeUnit.SECONDS));
            watcher[0].join();
        }
        assertEquals(1, reads.get());
    }
}
