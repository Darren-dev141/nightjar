package com.limelight.preferences;

import android.text.TextUtils;

/**
 * A row's summary in two parts: the value, which stands on the row's control, and what is worth knowing about it ("Not used with
 * HDR"), which is the row's muted line. Summaries join them with a line break or the app's middle dot (settings_joined).
 */
final class SettingNote {
    private static final String DOT = " · ";

    private SettingNote() { }

    private static int split(CharSequence summary) {
        int line = TextUtils.indexOf(summary, '\n'), dot = TextUtils.indexOf(summary, DOT);
        return line < 0 ? dot : dot < 0 ? line : Math.min(line, dot);
    }

    static CharSequence value(CharSequence summary) {
        int at = TextUtils.isEmpty(summary) ? -1 : split(summary);
        return at < 0 ? summary : summary.subSequence(0, at);
    }

    /** What follows the value, or null. */
    static CharSequence after(CharSequence summary) {
        int at = TextUtils.isEmpty(summary) ? -1 : split(summary);
        if (at < 0) return null;
        CharSequence rest = summary.subSequence(at + (summary.charAt(at) == '\n' ? 1 : DOT.length()), summary.length());
        return TextUtils.getTrimmedLength(rest) == 0 ? null : rest;
    }
}
