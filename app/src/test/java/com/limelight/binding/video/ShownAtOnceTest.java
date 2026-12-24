package com.limelight.binding.video;

import org.junit.Test;

import static org.junit.Assert.assertEquals;

/** What Ultra low latency's pictures become on the screen, counted without holding any of them. */
public class ShownAtOnceTest {
    private static final long MS = 1_000_000L, VSYNC = 1_000_000_000L, HZ120 = 8_333_333L, FPS60 = 16_666_667L;

    private static void at(ShownAtOnce shown, long refresh, long lead, long frame, double... times) {
        for (double time : times) shown.onPicture(VSYNC + (long) (time * refresh), VSYNC, refresh, lead, frame);
    }

    private static void check(ShownAtOnce shown, long pictures, long unseen, long late, long repeated) {
        assertEquals("pictures", pictures, shown.pictures());
        assertEquals("nobody saw", unseen, shown.unseen());
        assertEquals("late", late, shown.late());
        assertEquals("repeated", repeated, shown.repeated());
    }

    @Test public void aPictureThatMeetsTheOneBeforeItWasNeverSeen() {
        ShownAtOnce shown = new ShownAtOnce();
        // The third comes late, past its refresh, and the fourth is on time for the same one.
        at(shown, HZ120, 2 * MS, HZ120, 0.2, 1.2, 2.8, 3.2, 4.2);
        check(shown, 5, 1, 1, 1);
    }

    @Test public void aSlowerStreamRepeatsItsPicturesWithoutBeingLate() {
        ShownAtOnce shown = new ShownAtOnce();
        at(shown, HZ120, 2 * MS, FPS60, 0.2, 2.2, 4.2, 6.2);
        check(shown, 4, 0, 0, 0);
        // One comes a refresh late, and the next in time for its own.
        at(shown, HZ120, 2 * MS, FPS60, 9.2, 10.2);
        check(shown, 6, 0, 1, 1);
        // 60 fps on 90 Hz: one refresh and two in turn, as nothing else fits.
        ShownAtOnce uneven = new ShownAtOnce();
        at(uneven, 11_111_111L, 2 * MS, FPS60, 0.2, 1.7, 3.2, 4.7, 6.2);
        check(uneven, 5, 0, 0, 0);
    }

    @Test public void aLeadLongerThanARefreshCountsTheSame() {
        for (long lead : new long[] {0, 2 * MS, 10_420_000L}) {
            ShownAtOnce shown = new ShownAtOnce();
            double shift = 1 - (lead % HZ120) / (double) HZ120;
            at(shown, HZ120, lead, HZ120, shift + 0.2, shift + 1.2, shift + 2.1, shift + 2.9, shift + 5.2);
            check(shown, 5, 1, 1, 2);
        }
    }

    @Test public void aPauseANewScreenModeOrNoTimesStartAfresh() {
        ShownAtOnce shown = new ShownAtOnce();
        at(shown, HZ120, 2 * MS, HZ120, 0.2, 1.2);
        at(shown, HZ120, 2 * MS, HZ120, 60.2);
        check(shown, 3, 0, 0, 0);
        at(shown, FPS60, 2 * MS, FPS60, 30.2);
        check(shown, 4, 0, 0, 0);
        // Without the screen's times nothing can be said, and the next picture has none before it.
        shown.onPicture(VSYNC + 600 * MS, 0, HZ120, 2 * MS, HZ120);
        shown.onPicture(VSYNC + 600 * MS, VSYNC, 0, 2 * MS, HZ120);
        shown.onPicture(VSYNC + 600 * MS, VSYNC, HZ120, 2 * MS, 0);
        at(shown, FPS60, 2 * MS, FPS60, 30.3);
        check(shown, 5, 0, 0, 0);
    }
}
