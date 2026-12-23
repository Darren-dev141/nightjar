package com.limelight.utils;

/**
 * Frames that arrived at least {@link #thresholdUs} later than the host's timestamps put them after
 * the frame before, for the stream doctor's BURSTS vote (nightjar-policy's stats::LateFrames): a
 * network, or this device's Wi-Fi, holding frames back and handing them over in a burst. A still
 * desktop, a game that slows down or a capture stall, where the timestamps step as far as the
 * arrivals, is never late.
 * <p>
 * The timestamps are taken at capture, so a frame the host itself sent later after its capture than
 * the frame before (a slower encode, a wait for its turn, paced sending after a loss) also arrives
 * later, and that change comes off. The host's timing report for the frame tells it: present to last
 * packet sent less the send stage, i.e. present to the first packet sent, which is when the measured
 * first packet left. Frames and reports are matched by frame number. Without a report for the frame
 * or the one before, the change of the frame header's processing time comes off instead, which
 * covers only packetizing.
 * <p>
 * Once the host has sent a report, a frame waits for its own (reports follow the frame's last
 * packet) for {@link #REPORT_WAIT_US} on the arrivals' clock, then counts without it: when a frame
 * that much newer arrives, or at a tick that much later, as when the picture stops. A late frame
 * counts in the tick it is judged in. Fed by the decoder and control threads, read by the health
 * sample.
 * <p>
 * Every late frame also goes to {@link Stalls}, which looks for a router that keeps leaving its channel.
 */
public final class LateFrames implements AutoCloseable {
    /** What looks for a beat in the stalls ({@link ChannelScan}). */
    public interface Stalls extends AutoCloseable {
        /** A frame came {@code lateUs} later than the PC's own times explain; it was due at {@code dueUs}. */
        void stall(long dueUs, long lateUs);
        /** Once a second. The beat, null while there is none. */
        ChannelScan.Beat tick(long nowUs);
        @Override void close();
    }

    /** Timestamp steps longer than this start over (a new stream or a long pause). */
    private static final long MAX_HOST_STEP_US = 1_000_000;
    /** How long a frame waits for its timing report, on the arrivals' clock. */
    public static final long REPORT_WAIT_US = 250_000;
    /** Frames waiting for reports past this count without them: a quarter second at 2000 fps. */
    private static final int MAX_PENDING = 512;
    /** Power-of-two capacity (> MAX_PENDING) for zero-allocation primitive ring storage. */
    private static final int PENDING_CAP = 1024;
    private static final int PENDING_MASK = PENDING_CAP - 1;
    /** Reports kept for frames that have not arrived yet. */
    private static final int MAX_EARLY = 64;

    // Primitive ring buffer for pending frames (zero per-frame heap allocation on VideoRecv).
    private final int[] pendingFrame = new int[PENDING_CAP];
    private final long[] pendingPtsUs = new long[PENDING_CAP];
    private final long[] pendingProcessingUs = new long[PENDING_CAP];
    private final long[] pendingReceiveUs = new long[PENDING_CAP];
    private final int[] pendingFps = new int[PENDING_CAP];
    private final long[] pendingFirstSentUs = new long[PENDING_CAP];
    private int pendingHead;
    private int pendingSize;

    // Primitive array for early reports (MAX_EARLY = 64, compact on match/evict).
    private final int[] earlyFrame = new int[MAX_EARLY];
    private final long[] earlyFirstSentUs = new long[MAX_EARLY];
    private int earlySize;

    // Last judged frame state.
    private boolean hasLast;
    private int lastFrame;
    private long lastPtsUs, lastProcessingUs, lastReceiveUs, lastFirstSentUs;

    /** The host sends timing reports: frames wait for theirs. */
    private boolean reports;
    private int count;
    private long worstUs;
    /** How late the last tick's latest frame was. */
    private volatile long worstMs;

    private final Stalls stalls;
    private volatile ChannelScan.Beat channelScan;

    /** Counts late frames only. */
    public LateFrames() {
        this(null);
    }

    public LateFrames(Stalls stalls) {
        this.stalls = stalls;
    }

    /**
     * How late a frame must be to count: three quarters of a frame interval, at least 8 ms. At that
     * delay the frame misses its refresh and the one before is shown twice.
     */
    public static long thresholdUs(int fps) {
        return fps <= 0 ? Long.MAX_VALUE : Math.max(750_000L / fps, 8_000L);
    }

    /** {@link #push(int, long, long, long, int)} without a frame number, as from a host that sends no timing reports. */
    public void push(long ptsUs, long processingUs, long receiveUs, int fps) {
        push(0, ptsUs, processingUs, receiveUs, fps);
    }

    /**
     * Frame {@code frame} arrived (its first packet at {@code receiveUs}) with the host timestamp
     * {@code ptsUs} after {@code processingUs} of host processing as its header says (0 when the host
     * does not report it).
     */
    public synchronized void push(int frame, long ptsUs, long processingUs, long receiveUs, int fps) {
        long firstSentUs = -1;
        for (int i = 0; i < earlySize; i++) {
            if (earlyFrame[i] == frame) {
                firstSentUs = earlyFirstSentUs[i];
                int tail = earlySize - i - 1;
                if (tail > 0) {
                    System.arraycopy(earlyFrame, i + 1, earlyFrame, i, tail);
                    System.arraycopy(earlyFirstSentUs, i + 1, earlyFirstSentUs, i, tail);
                }
                earlySize--;
                break;
            }
        }
        int slot = (pendingHead + pendingSize) & PENDING_MASK;
        pendingFrame[slot] = frame;
        pendingPtsUs[slot] = ptsUs;
        pendingProcessingUs[slot] = processingUs;
        pendingReceiveUs[slot] = receiveUs;
        pendingFps[slot] = fps;
        pendingFirstSentUs[slot] = firstSentUs;
        pendingSize++;
        settle(receiveUs);
    }

    /**
     * The host's timing report for frame {@code frame}: present to last packet sent ({@code hostUs})
     * and its send stage, first to last packet ({@code sendUs}).
     */
    public synchronized void report(int frame, long hostUs, long sendUs) {
        reports = true;
        long firstSentUs = Math.max(0, hostUs - sendUs);
        int matched = -1;
        for (int i = 0; i < pendingSize; i++) {
            int slot = (pendingHead + i) & PENDING_MASK;
            if (pendingFrame[slot] == frame) {
                matched = slot;
                break;
            }
        }
        if (matched >= 0) {
            pendingFirstSentUs[matched] = firstSentUs;
        } else if (!hasLast || frame - lastFrame > 0) {
            if (earlySize == MAX_EARLY) {
                System.arraycopy(earlyFrame, 1, earlyFrame, 0, MAX_EARLY - 1);
                System.arraycopy(earlyFirstSentUs, 1, earlyFirstSentUs, 0, MAX_EARLY - 1);
                earlySize--;
            }
            earlyFrame[earlySize] = frame;
            earlyFirstSentUs[earlySize] = firstSentUs;
            earlySize++;
        }
        settle(-1);
    }

    /**
     * Judges the waiting frames, oldest first, that have their report, have waited until the arrival
     * at {@code nowUs} (-1 for none), or need none because the host sends no reports.
     */
    private void settle(long nowUs) {
        while (pendingSize > 0) {
            int slot = pendingHead;
            boolean ready = !reports || pendingFirstSentUs[slot] >= 0 ||
                    (nowUs >= 0 && nowUs - pendingReceiveUs[slot] >= REPORT_WAIT_US) || pendingSize > MAX_PENDING;
            if (!ready) break;
            pendingHead = (pendingHead + 1) & PENDING_MASK;
            pendingSize--;
            judge(pendingFrame[slot], pendingPtsUs[slot], pendingProcessingUs[slot],
                    pendingReceiveUs[slot], pendingFps[slot], pendingFirstSentUs[slot]);
        }
    }

    private void judge(int frame, long ptsUs, long processingUs, long receiveUs, int fps, long firstSentUs) {
        if (hasLast) {
            long hostUs = ptsUs - lastPtsUs;
            if (hostUs > 0 && hostUs <= MAX_HOST_STEP_US && receiveUs >= lastReceiveUs) {
                // Only a change of the host's own time moves the arrival, and only when both are known:
                // from the reports, else from the headers.
                long hostStepUs;
                if (firstSentUs >= 0 && lastFirstSentUs >= 0) {
                    hostStepUs = firstSentUs - lastFirstSentUs;
                } else if (processingUs > 0 && lastProcessingUs > 0) {
                    hostStepUs = processingUs - lastProcessingUs;
                } else {
                    hostStepUs = 0;
                }
                long lateUs = receiveUs - lastReceiveUs - hostUs - hostStepUs;
                if (lateUs >= thresholdUs(fps)) {
                    count++;
                    worstUs = Math.max(worstUs, lateUs);
                    if (stalls != null) stalls.stall(receiveUs - lateUs, lateUs);
                }
            }
        }
        hasLast = true;
        lastFrame = frame;
        lastPtsUs = ptsUs;
        lastProcessingUs = processingUs;
        lastReceiveUs = receiveUs;
        lastFirstSentUs = firstSentUs;
    }

    /** {@link #tick(long)} without a time: no waiting frame times out. */
    public int tick() {
        return tick(-1);
    }

    /**
     * The late frames judged since the last tick, then starts the next one. {@code nowUs}, on the
     * arrivals' clock (-1 for none), first judges the frames that waited {@link #REPORT_WAIT_US} for a
     * report.
     */
    public int tick(long nowUs) {
        int late;
        synchronized (this) {
            settle(nowUs);
            late = count;
            count = 0;
            worstMs = worstUs / 1000;
            worstUs = 0;
        }
        // Outside the lock: once a minute this looks at the whole minute, and frames keep arriving.
        if (stalls != null && nowUs >= 0) channelScan = stalls.tick(nowUs);
        return late;
    }

    /** The beat of a router that keeps leaving its channel, as of the last {@link #tick(long)}; null without one. */
    public ChannelScan.Beat channelScan() {
        return channelScan;
    }

    /** How late the latest frame of the last {@link #tick(long)} was, in milliseconds; 0 when none was late. */
    public long worstMs() {
        return worstMs;
    }

    @Override public void close() {
        if (stalls != null) stalls.close();
    }
}
