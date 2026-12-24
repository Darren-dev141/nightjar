package com.limelight.binding.video;

/**
 * Counts what becomes of the pictures in Ultra low latency, where every one goes to the screen at once and
 * none gets a turn planned: which refresh each can still make, and so which ones the next picture replaced
 * before anybody saw them. It only watches and never changes when a picture goes out. The decoder thread
 * writes, any thread reads.
 */
final class ShownAtOnce {
    /** A longer wait for the next picture is a pause of the stream and no late picture, as in RefreshSlots. */
    private static final long PAUSE_NS = 100_000_000L;

    private long lastRefreshNs;
    private long lastIntervalNs;
    private volatile long pictures;
    private volatile long unseen;
    private volatile long late;
    private volatile long repeated;

    /** Forgets the last picture's refresh, as the screen's times are unknown; the counts stay. */
    void forgetScreen() {
        lastRefreshNs = 0;
    }

    /**
     * A picture that goes to the screen at {@code releaseNs}.
     *
     * @param vsyncNs    a refresh of the screen
     * @param intervalNs the time between two of them
     * @param leadNs     how long before a refresh a picture has to be there for it
     * @param frameNs    the time between two pictures of the stream
     */
    void onPicture(long releaseNs, long vsyncNs, long intervalNs, long leadNs, long frameNs) {
        long slackNs = frameNs > 0 ? MediaCodecVsyncPacer.latchSlackNs(releaseNs, vsyncNs, intervalNs, leadNs) : -1;
        if (slackNs < 0) {
            forgetScreen();
            return;
        }
        long refreshNs = releaseNs + Math.max(0, leadNs) + slackNs;
        long sinceNs = refreshNs - lastRefreshNs;
        if (lastRefreshNs != 0 && lastIntervalNs == intervalNs && sinceNs <= PAUSE_NS) {
            // A refresh's time moves a little from one report to the next.
            long refreshes = (sinceNs + intervalNs / 2) / intervalNs;
            // 60 fps on 120 Hz shows every picture twice, 60 fps on 90 Hz some of them.
            long usual = Math.max(1, (frameNs + intervalNs - 1 - intervalNs / 50) / intervalNs);
            if (refreshes <= 0) {
                unseen = unseen + 1;
            } else if (refreshes > usual) {
                late = late + 1;
                repeated = repeated + refreshes - usual;
            }
        }
        pictures = pictures + 1;
        lastRefreshNs = refreshNs;
        lastIntervalNs = intervalNs;
    }

    /** The pictures counted. */
    long pictures() {
        return pictures;
    }

    /** Those of them the next picture replaced before the screen showed them. */
    long unseen() {
        return unseen;
    }

    /** How often no new picture was ready for the refresh it should have come to. */
    long late() {
        return late;
    }

    /** The refreshes that showed the picture before once more then. */
    long repeated() {
        return repeated;
    }
}
