package com.limelight;

import androidx.lifecycle.ViewModelProvider;

import com.limelight.nativeapi.NativeDvrClips;

/** Gives the page of saved clips what a PC would have answered, for its pictures and for the way of its focus. */
public final class ClipPages {
    private static final long DAY = 86_400_000L, START = 1_796_000_000_000L;

    private ClipPages() {
    }

    /** With clips, one with a long name, or with the answer that there are none. */
    public static void fill(DvrClipsActivity page, boolean clips) {
        DvrClipsActivity.ClipsWork work = new ViewModelProvider(page).get(DvrClipsActivity.ClipsWork.class);
        work.initialized = work.loaded = true;
        work.loading = false;
        work.error = null;
        work.canDelete = true;
        work.quotaLimitBytes = 50L << 30;
        work.clips.clear();
        if (clips) {
            work.quotaUsedBytes = 12L << 30;
            work.clips.add(clip("a1", "Racing Game", 0, 30_000, 3840, 2160, 120, "av1", true, 412L << 20, "replay", false));
            work.clips.add(clip("a2", "Tidebreaker: The Complete Collector's Edition with Every Expansion", 1, 754_000, 2560, 1440, 60,
                    "hevc", false, 3L << 30, "manual", false));
            work.clips.add(clip("a3", "Space Sim", 3, 60_000, 1920, 1080, 60, "h264", false, 96L << 20, "replay", true));
            work.nextCursor = "more";
        }
        work.changed.setValue(1L);
    }

    /** With more clips than a screen shows; while one of them is deleted, none can be pressed. */
    public static void fillLong(DvrClipsActivity page, boolean deleting) {
        DvrClipsActivity.ClipsWork work = new ViewModelProvider(page).get(DvrClipsActivity.ClipsWork.class);
        work.clips.clear();
        for (int i = 0; i < 40; i++) {
            work.clips.add(clip("long" + i, "Racing Game", i, 30_000, 1920, 1080, 60, "h264", false, 96L << 20, "manual", false));
        }
        work.deletingId = deleting ? "long0" : null;
        work.changed.setValue(2L);
    }

    private static NativeDvrClips.Clip clip(String id, String title, int daysAgo, long duration, int width, int height, double fps,
                                            String codec, boolean hdr, long bytes, String kind, boolean recovered) {
        return new NativeDvrClips.Clip(id, title, START - daysAgo * DAY, duration, width, height, fps, codec, hdr, "mp4", bytes, kind, recovered);
    }
}
