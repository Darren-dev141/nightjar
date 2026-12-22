package com.limelight.nvstream;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import com.limelight.nativeapi.NativeApiException;
import com.limelight.nativeapi.NativeGuests;
import com.limelight.nativeapi.NativeSession;
import com.limelight.nvstream.jni.Json;

import org.junit.Test;

import java.util.Collections;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

/** A start that waits to be let in, or for Steam, says so once while it waits, and no other start says anything. */
public class JoinWaitTest {
    private static NativeGuests asking(int id) {
        return new NativeGuests(false, -1, id, "TV", NativeGuests.CONTROLLER, 4, 1, -1,
                Collections.emptyList(), Collections.emptyList());
    }

    private static NativeSession session(String step) {
        try {
            return NativeSession.parse(Json.parseObject("{\"revision\":1,\"state\":\"preparing\",\"owner\":\"you\","
                    + "\"app\":null,\"game_running\":false,\"actions\":[]" + step + "}"));
        } catch (Json.SyntaxException e) {
            throw new AssertionError(e);
        }
    }

    private static Runnable never() {
        return () -> { throw new AssertionError("the start does not wait for this"); };
    }

    @Test
    public void aStartThatWaitsForSteamSaysSoOnceHoweverLateItBegins() throws Exception {
        AtomicInteger guests = new AtomicInteger();
        AtomicInteger reads = new AtomicInteger();
        CountDownLatch said = new CountDownLatch(1);
        try (JoinWait ignored = JoinWait.watch(() -> { guests.incrementAndGet(); return asking(-1); },
                () -> session(reads.incrementAndGet() < 9 ? "" : ",\"launch_step\":\"steam_account\""),
                never(), said::countDown, 1, 1)) {
            assertTrue(said.await(30, TimeUnit.SECONDS));
        }
        assertEquals("the guests are read at the beginning only", 3, guests.get());
        assertEquals(9, reads.get());
    }

    @Test
    public void aStepFromANewerPcIsNotSteams() {
        assertFalse(session(",\"launch_step\":\"unknown\"").changesSteamAccount);
        assertFalse(session("").changesSteamAccount);
    }

    @Test
    public void aStartThatWaitsToBeLetInSaysSoOnce() throws Exception {
        AtomicInteger reads = new AtomicInteger();
        CountDownLatch said = new CountDownLatch(1);
        try (JoinWait ignored = JoinWait.watch(() -> asking(reads.incrementAndGet() == 1 ? -1 : 3),
                () -> session(""), said::countDown, never(), 1, 1)) {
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
        }, () -> session(""), said::incrementAndGet, never(), 1, 1)) {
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
            throw new NativeApiException(NativeApiException.Kind.NOT_FOUND, "no such route");
        }, () -> {
            watcher[0] = Thread.currentThread();
            reads.incrementAndGet();
            read.countDown();
            throw new NativeApiException(NativeApiException.Kind.NOT_FOUND, "no such route");
        }, never(), never(), 1, 1)) {
            assertTrue(read.await(30, TimeUnit.SECONDS));
            watcher[0].join();
        }
        assertEquals(1, reads.get());
    }
}
