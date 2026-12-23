package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.TreeSet;

/** Plays a PC whose windows come and go, and a session that shows what its last answer listed. */
public class WorkWindowSearchTest {
    /** The PC lists its windows this long after a request, and they are shown as long after that. */
    private static final long WAY = 150;
    private static final int OLD = 1;
    private static final int NEW = 2;
    private static final int OTHER = 3;

    private static final class Window {
        final int app;
        final long opens;
        final long closes;

        Window(int app, long opens, long closes) {
            this.app = app;
            this.opens = opens;
            this.closes = closes;
        }
    }

    private static final class Pc {
        final WorkWindowSearch search = new WorkWindowSearch();
        final List<Window> windows = new ArrayList<>();
        final List<Long> asks = new ArrayList<>();
        final List<Long> reads = new ArrayList<>();
        List<Window> known = Collections.emptyList();
        private List<Window> answer;
        private long asked = -1;
        private boolean oneMore;
        private long now;

        Pc has(int app, long opens, long closes) {
            windows.add(new Window(app, opens, closes));
            return this;
        }

        private List<Window> open() {
            List<Window> open = new ArrayList<>();
            for (Window one : windows) if (one.opens <= now && now < one.closes) open.add(one);
            return open;
        }

        private void list() {
            if (asked < 0) asked = now;
        }

        private List<WorkHostState.App> apps() {
            TreeSet<Integer> shown = new TreeSet<>();
            for (Window one : open()) shown.add(one.app);
            List<WorkHostState.App> apps = new ArrayList<>();
            for (int app = OLD; app <= OTHER; app++) {
                apps.add(new WorkHostState.App(app, "running", shown.contains(app) ? 1L : null));
            }
            return apps;
        }

        Pc until(long end) {
            for (; now < end; now += 50) {
                if (asked >= 0 && now == asked + WAY) answer = open();
                if (asked >= 0 && now == asked + 2 * WAY) {
                    known = answer;
                    asked = oneMore ? now : -1;
                    oneMore = false;
                }
                // The session asks by itself when a window ends, and while there is none.
                if (known.isEmpty() ? now % 1_000 == 0 : !open().containsAll(known)) list();
                search.windows(known.size(), known.isEmpty(), now);
                if (!search.read(now)) continue;
                reads.add(now);
                if (search.listed(apps(), now)) {
                    asks.add(now);
                    oneMore = asked >= 0;
                    list();
                }
            }
            return this;
        }

        /** Somebody taps the program in the switcher. */
        boolean choose(int app) {
            boolean ask = search.chosen(apps(), app, now);
            if (ask) list();
            return ask;
        }

        Pc start(int app) {
            search.start(app, now);
            return this;
        }

        boolean shows(int app) {
            for (Window one : known) if (one.app == app) return true;
            return false;
        }
    }

    private static final long STAYS = Long.MAX_VALUE;

    private static Pc withOneWindow() {
        return new Pc().has(OLD, 0, STAYS).until(1_000);
    }

    @Test
    public void aProgramThatNeedsTenSecondsIsShownAndAskedForOnce() {
        Pc pc = withOneWindow().has(NEW, 11_000, STAYS).start(NEW).until(10_900);
        assertEquals("nothing to interrupt anybody for", 0, pc.asks.size());
        assertTrue(pc.reads.size() >= 5);
        pc.until(13_000);
        assertTrue(pc.shows(NEW));
        pc.until(120_000);
        assertEquals(1, pc.asks.size());
    }

    @Test
    public void theWindowAfterASplashScreenIsLookedForOnceMore() {
        Pc pc = withOneWindow().has(NEW, 2_000, 6_000).has(NEW, 9_000, STAYS).start(NEW);
        assertTrue(pc.until(5_000).shows(NEW));
        assertTrue(!pc.until(8_900).shows(NEW));
        assertTrue(pc.until(11_000).shows(NEW));
        assertEquals(2, pc.asks.size());
        // It is gone before anybody could show it.
        pc = withOneWindow().has(NEW, 2_400, 2_520).has(NEW, 2_900, STAYS).start(NEW);
        assertTrue(pc.until(8_000).shows(NEW));
        // And the same with a window of the program right behind it.
        pc = withOneWindow().has(NEW, 2_000, 2_600).has(NEW, 2_950, STAYS).start(NEW);
        assertTrue(pc.until(8_000).shows(NEW));
    }

    @Test
    public void theWindowAfterASplashScreenAndAnUpdaterIsStillLookedFor() {
        Pc pc = withOneWindow().has(NEW, 2_000, 6_000).has(NEW, 9_000, 13_000)
                .has(NEW, 16_000, STAYS).start(NEW);
        assertTrue(pc.until(12_000).shows(NEW));
        assertTrue(!pc.until(15_900).shows(NEW));
        assertTrue(pc.until(18_500).shows(NEW));
        assertEquals(3, pc.asks.size());
    }

    /** The program still has its window, and somebody is typing in it. */
    @Test
    public void afterADialogClosedTheWindowsAreAskedForOnlyOnce() {
        Pc pc = withOneWindow().has(NEW, 2_000, STAYS).has(NEW, 2_100, 12_000)
                .start(NEW).until(11_900);
        assertEquals(3, pc.known.size());
        assertEquals(1, pc.asks.size());
        pc.until(120_000);
        assertTrue(pc.shows(NEW));
        assertEquals(2, pc.asks.size());
    }

    @Test
    public void aChosenProgramIsAskedForOnlyIfItsWindowMayBeNew() {
        Pc pc = withOneWindow().has(NEW, 2_000, STAYS).has(OTHER, 3_000, 9_000);
        assertTrue("nobody has looked since", pc.until(4_000).choose(NEW));
        assertTrue(pc.until(5_000).shows(NEW) && pc.shows(OTHER));
        assertTrue(!pc.choose(NEW));
        assertTrue(!pc.choose(OLD));
        assertTrue("came with the same answer", !pc.choose(OTHER));
        assertTrue("one has ended, so nothing is sure", pc.until(10_000).choose(NEW));
        assertTrue(!pc.until(11_000).choose(NEW));
        assertTrue("started again", pc.start(NEW).choose(NEW));

        pc = withOneWindow();
        assertTrue("the only window is on the screen", !pc.choose(OLD));
    }

    @Test
    public void twoProgramsStartedWithinASecondAreBothShown() {
        Pc pc = withOneWindow().has(NEW, 3_000, STAYS).has(OTHER, 9_000, STAYS)
                .start(NEW).until(1_500).start(OTHER).until(5_000);
        assertTrue(pc.shows(NEW) && !pc.shows(OTHER));
        assertTrue(pc.until(12_000).shows(OTHER));
        assertEquals(2, pc.asks.size());
    }

    @Test
    public void aProgramWithoutAWindowIsNotLookedForLongerThanAMinute() {
        Pc pc = withOneWindow().start(NEW).until(200_000);
        assertEquals(0, pc.asks.size());
        long last = pc.reads.get(pc.reads.size() - 1);
        assertTrue("last read at " + last, last > 55_000 && last < 61_000);
        assertTrue(pc.reads.size() <= 40);
    }

    /** The session already waits for it, and asking again would interrupt the first picture. */
    @Test
    public void theFirstWindowOfWorkIsNotAskedForTwice() {
        Pc pc = new Pc().until(1_000).start(NEW).has(NEW, 2_300, STAYS).until(20_000);
        assertTrue(pc.shows(NEW));
        assertEquals(0, pc.asks.size());
    }
}
