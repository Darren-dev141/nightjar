/** Marks what a stream put on this device's clipboard for a PC, so that split screen does not pass it to the other PC. */
package com.limelight.utils;

import android.content.ClipData;
import android.content.ClipDescription;
import android.os.PersistableBundle;

import androidx.annotation.Nullable;

/**
 * A copy that came from a PC. Each split screen side runs in a process of its own with its own clipboard sync, so
 * the echo rules of one side do not know what the other wrote: without the mark, a password copied on one PC would
 * reach the other. Only a split screen side asks for the mark; a stream alone treats the clip as any other.
 */
public final class PcClips {
    private static final String FROM_PC_KEY = "com.limelight.clipboard.FROM_PC";

    private PcClips() {}

    /** Marks {@code clip} as a PC's copy, and as sensitive, so that Android shows no preview of it. */
    public static void mark(ClipData clip) {
        PersistableBundle extras = new PersistableBundle();
        extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
        extras.putBoolean(FROM_PC_KEY, true);
        clip.getDescription().setExtras(extras);
    }

    /** Whether the clip is a PC's copy. */
    public static boolean isFromPc(@Nullable ClipDescription description) {
        PersistableBundle extras = description == null ? null : description.getExtras();
        return extras != null && extras.getBoolean(FROM_PC_KEY, false);
    }
}
