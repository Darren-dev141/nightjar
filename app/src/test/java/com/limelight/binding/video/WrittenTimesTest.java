package com.limelight.binding.video;

import android.app.Application;
import android.os.Handler;
import android.os.Looper;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowLooper;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;

import static org.junit.Assert.*;

/** When the pictures are written: which picture an answer belongs to, and what the figure is used for. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class WrittenTimesTest {
    private static final long MS = 1_000_000L;
    private static final long INTERVAL = 8 * MS, DEADLINE = 10 * MS;
    private static final WrittenTimes.Screen SCREEN = new WrittenTimes.Screen() {
        @Override public long intervalNs() { return INTERVAL; }
        @Override public long deadlineNs() { return DEADLINE; }
    };

    private static final class System14 implements WrittenTimes.Probe {
        final List<Integer> asked = new ArrayList<>();
        final ArrayDeque<long[]> answers = new ArrayDeque<>();
        Runnable whileAsking = () -> { };
        boolean surface = true;

        @Override public boolean ask(int id) {
            whileAsking.run();
            if (surface) asked.add(id);
            return surface;
        }

        @Override public boolean poll(long[] out) {
            long[] answer = answers.poll();
            if (answer != null) System.arraycopy(answer, 0, out, 0, 3);
            return answer != null;
        }

        void answer(long writtenNs, long takenNs) {
            answers.add(new long[] {asked.get(asked.size() - 1), writtenNs, takenNs});
        }
    }

    private final System14 system = new System14();
    private long nowNs = 1000 * MS;
    private final WrittenTimes times = new WrittenTimes() {
        @Override long nowNs() { return nowNs; }
    };

    @Before public void start() {
        times.start(0, system, SCREEN);
    }

    /** The question, then a picture out of the decoder, handed over holdNs later, and what the system says of it. */
    private void picture(long holdNs, long writtenAfterNs, long takenAfterNs) {
        times.tick(nowNs += 100 * MS);
        long outNs = nowNs + 5 * MS;
        times.gaveOut(3, outNs);
        times.handedOver(3, outNs + holdNs, 0, null);
        // The next picture is none of this answer's business.
        times.gaveOut(4, outNs + INTERVAL);
        times.handedOver(4, outNs + INTERVAL, 0, null);
        system.answer(writtenAfterNs < 0 ? -1 : outNs + writtenAfterNs, outNs + takenAfterNs);
    }

    @Test public void theStreamsOwnMedianReplacesTheDecoderTests() {
        times.start(2 * MS, system, SCREEN);
        assertEquals(2 * MS, times.lagNs());
        assertEquals("Picture written: 2.0 ms after the decoder gave it out (decoder test)", times.describe());
        for (long lag : new long[] {3, 5, 4, 30}) picture(0, lag * MS, 7 * MS);
        times.tick(nowNs += 100 * MS);
        assertEquals("four are not enough", 2 * MS, times.lagNs());
        picture(0, 4 * MS, 7 * MS);
        times.tick(nowNs += 100 * MS);
        assertEquals(4 * MS, times.lagNs());
        assertEquals("Picture written: 4.0 ms after the decoder gave it out (this stream, 5 pictures; 1 taken by the " +
                "system before that, 0 a refresh later for it)", times.describe());
    }

    @Test public void theTimeCountsFromTheDecoderAndNotFromTheHandOver() {
        for (int i = 0; i < 5; i++) picture(3 * MS, 4 * MS, 9 * MS);
        times.tick(nowNs += 100 * MS);
        assertEquals(4 * MS, times.lagNs());
    }

    @Test public void aPictureWithoutAFenceIsWrittenWhenItComesOut() {
        times.start(2 * MS, system, SCREEN);
        for (int i = 0; i < 5; i++) picture(0, -1, 9 * MS);
        times.tick(nowNs += 100 * MS);
        assertEquals(0, times.lagNs());
        assertTrue(times.describe(), times.describe().startsWith("Picture written: 0.0 ms after"));
    }

    @Test public void anAnswerThatMayBelongToTwoPicturesIsNotCounted() {
        // One leaves while the question is on its way.
        system.whileAsking = () -> times.handedOver(5, nowNs, 0, null);
        for (int i = 0; i < 9; i++) picture(0, 4 * MS, 9 * MS);
        system.whileAsking = () -> { };
        times.tick(nowNs += 100 * MS);
        assertNull(times.describe());
        // One has just left: it is not even asked.
        int asked = system.asked.size();
        system.answer(0, 0);
        times.handedOver(5, nowNs += 100 * MS, 0, null);
        times.tick(nowNs + MS / 2);
        assertEquals(asked, system.asked.size());
        // Taken before it was handed over: the one before it.
        for (int i = 0; i < 9; i++) picture(3 * MS, 4 * MS, 2 * MS);
        times.tick(nowNs += 100 * MS);
        assertNull(times.describe());
    }

    @Test public void anotherStreamsAnswerIsNotCounted() {
        for (int i = 0; i < 9; i++) {
            times.tick(nowNs += 100 * MS);
            times.handedOver(3, nowNs + 5 * MS, 0, null);
            system.answers.add(new long[] {system.asked.get(system.asked.size() - 1) - 1, nowNs + 9 * MS, nowNs + 12 * MS});
            times.tick(nowNs += WrittenTimes.FORGET_NS);
        }
        assertNull(times.describe());
        assertTrue("a question nobody answers is given up", system.asked.size() > 9);
    }

    @Test public void picturesThatCameLaterBecauseTheyWereStillWrittenAreCounted() {
        // Handed over 6 ms before the refresh's turn, written 1 ms after it, taken a refresh later.
        for (int i = 0; i < 3; i++) picture(0, 7 * MS, 6 * MS + INTERVAL);
        // Written in time, taken for the refresh it could make.
        for (int i = 0; i < 3; i++) picture(0, 5 * MS, 6 * MS);
        times.tick(nowNs += 100 * MS);
        assertTrue(times.describe(), times.describe().endsWith("(this stream, 6 pictures; 0 taken by the system before " +
                "that, 3 a refresh later for it)"));
    }

    @Test public void itAsksOffTheReleasingThreadOftenAtFirstAndSeldomLater() {
        Handler handler = new Handler(Looper.getMainLooper());
        for (int i = 0; i < 2000; i++) {
            nowNs += 10 * MS;
            ShadowLooper.idleMainLooper(10, TimeUnit.MILLISECONDS);
            if (!system.asked.isEmpty() && system.answers.isEmpty()) system.answer(nowNs + 3 * MS, nowNs + 5 * MS);
            times.gaveOut(1, nowNs);
            int before = system.asked.size();
            times.handedOver(1, nowNs, 0, handler);
            assertEquals("not on this thread", before, system.asked.size());
        }
        // 20 s: ten a second for the first 30 answers, then one a second.
        assertTrue("asked " + system.asked.size(), system.asked.size() >= 40 && system.asked.size() <= 60);
        assertEquals(3 * MS, times.lagNs());
        times.stop();
        int asked = system.asked.size();
        times.handedOver(1, nowNs += 5000 * MS, 0, handler);
        ShadowLooper.idleMainLooper(10, TimeUnit.SECONDS);
        assertEquals("not after the stream", asked, system.asked.size());
    }

    @Test public void aScreenThatCannotBeAskedKeepsTheDecoderTests() {
        times.start(3 * MS, system, SCREEN);
        system.surface = false;
        for (int i = 0; i < 9; i++) {
            times.tick(nowNs += 100 * MS);
            times.handedOver(3, nowNs + 5 * MS, 0, null);
        }
        assertEquals(3 * MS, times.lagNs());
        // A TextureView, or nobody said which view: the system doesn't take these pictures itself.
        times.start(3 * MS, SCREEN);
        assertEquals(0, times.lagNs());
        assertNull(times.describe());
    }

    @Test @Config(sdk = 32) public void upToAndroid12AnOpenPictureNeedsAllOfTheTime() {
        times.start(4 * MS, null, SCREEN);
        assertEquals(4 * MS, times.leadNs(0, DEADLINE));
        assertEquals("held here for a while already", MS, times.leadNs(3 * MS, DEADLINE));
        assertEquals(0, times.leadNs(5 * MS, DEADLINE));
        assertEquals("Picture written: 4.0 ms after the decoder gave it out, asked for 4.0 ms earlier (decoder test)",
                times.describe());
        times.start(WrittenTimes.LEAST_LAG_NS - 1, null, SCREEN);
        assertEquals("the measuring's own way", 0, times.leadNs(0, DEADLINE));
    }

    @Test @Config(sdk = 33) public void fromAndroid13OnItOnlyHasToBeWrittenByTheRefresh() {
        times.start(4 * MS, null, SCREEN);
        assertEquals(0, times.leadNs(0, DEADLINE));
        assertEquals("Picture written: 4.0 ms after the decoder gave it out (decoder test)", times.describe());
        times.start(9 * MS, null, SCREEN);
        assertEquals(9 * MS - (DEADLINE - WrittenTimes.COMMIT_NS), times.leadNs(0, DEADLINE));
        assertEquals("no deadline known yet", 0, times.leadNs(0, 0));
    }
}
