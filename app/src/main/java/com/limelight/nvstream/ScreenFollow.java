package com.limelight.nvstream;

import com.limelight.nvstream.jni.HandleReaper;
import com.limelight.nvstream.jni.NightjarPolicyJni;

/**
 * Thin JNI delegate for {@code nightjar_policy::screen_change}: which of a foldable's two screens one
 * stream plays on, and what to ask for and when. One per connection; times are uptimeMillis().
 */
public final class ScreenFollow implements AutoCloseable {
    /** The device's own display at one moment. Which way round it is held makes no difference. */
    public static final class Sample {
        final int boundsWidth, boundsHeight, modeWidth, modeHeight;
        final boolean inFront;

        /**
         * @param boundsWidth the display's real size, and the size of its active mode after it
         * @param inFront     the stream fills this display: no window, picture-in-picture or cover over it
         */
        public Sample(int boundsWidth, int boundsHeight, int modeWidth, int modeHeight, boolean inFront) {
            this.boundsWidth = boundsWidth;
            this.boundsHeight = boundsHeight;
            this.modeWidth = modeWidth;
            this.modeHeight = modeHeight;
            this.inFront = inFront;
        }
    }

    /** One thing to do, in the order given: a {@code NightjarPolicyJni.SCREEN_*} kind and its values. */
    public static final class Action {
        public final int kind, sequence, panel, width, height;

        private Action(int[] values, int at) {
            kind = values[at];
            sequence = values[at + 1];
            panel = values[at + 2];
            width = values[at + 3];
            height = values[at + 4];
        }
    }

    private static final Action[] NOTHING = {};

    private final long handle;
    private final HandleReaper.Token reaper;

    /** A stream that started on the first screen of {@link #screens}. */
    public ScreenFollow(int[] screens) {
        handle = NightjarPolicyJni.screenFollowCreate(screens[0], screens[1], screens[2], screens[3]);
        reaper = HandleReaper.register(this, handle, NightjarPolicyJni::screenFollowDestroy);
    }

    /**
     * {width, height} of the screen in use and of the other one, in the stream's orientation, from the
     * {width, height} of every mode of the built-in displays; null unless there are exactly two for certain.
     */
    public static int[] screens(int[][] modes, Sample now, boolean landscape) {
        int[] sizes = new int[modes.length * 2];
        for (int i = 0; i < modes.length; i++) {
            sizes[i * 2] = modes[i][0];
            sizes[i * 2 + 1] = modes[i][1];
        }
        int[] pair = NightjarPolicyJni.screenPair(sizes, now.boundsWidth, now.boundsHeight,
                now.modeWidth, now.modeHeight, landscape);
        return pair != null && pair.length == 4 ? pair : null;
    }

    /** The display changed, or {@link #waitMs} has passed. */
    public Action[] sample(long now, Sample s) {
        return actions(NightjarPolicyJni.screenFollowSample(handle, now, s.boundsWidth, s.boundsHeight,
                s.modeWidth, s.modeHeight, s.inFront));
    }

    /** A frame of this size was shown. */
    public Action[] shown(long now, Sample s, int width, int height) {
        return actions(NightjarPolicyJni.screenFollowShown(handle, now, s.boundsWidth, s.boundsHeight,
                s.modeWidth, s.modeHeight, s.inFront, width, height));
    }

    /** The PC's answer, as {@code NvConnectionListener.screenChange} has it. */
    public Action[] result(int sequence, int reason, int panel) {
        return actions(NightjarPolicyJni.screenFollowResult(handle, sequence, reason, panel));
    }

    /** A message could not be sent. */
    public Action[] notSent() {
        return actions(NightjarPolicyJni.screenFollowNotSent(handle));
    }

    /** How long a picture request that follows the screen must still wait, 0 for not at all. */
    public long heldMs(long now) {
        return NightjarPolicyJni.screenFollowHeldMs(handle, now);
    }

    /** When to call {@link #sample} without a display change, -1 for not at all. */
    public long waitMs(long now) {
        return NightjarPolicyJni.screenFollowWaitMs(handle, now);
    }

    @Override public void close() {
        reaper.close();
    }

    private static Action[] actions(int[] values) {
        if (values == null || values.length == 0) return NOTHING;
        Action[] actions = new Action[values.length / NightjarPolicyJni.SCREEN_ACTION_VALUES];
        for (int i = 0; i < actions.length; i++) {
            actions[i] = new Action(values, i * NightjarPolicyJni.SCREEN_ACTION_VALUES);
        }
        return actions;
    }
}
