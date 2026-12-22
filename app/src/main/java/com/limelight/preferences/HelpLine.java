package com.limelight.preferences;

import android.content.Context;

import java.text.BreakIterator;
import java.util.Locale;

/** The one muted line under a setting's name: the first sentence of its explanation, which says what the setting does. */
final class HelpLine {
    /** A sentence this short is an abbreviation the break rules stopped at ("z. B."), not a line. */
    private static final int LEAST = 12;

    private HelpLine() { }

    static CharSequence of(Context context, CharSequence explanation) {
        return of(context.getResources().getConfiguration().getLocales().get(0), explanation);
    }

    static CharSequence of(Locale locale, CharSequence explanation) {
        String text = explanation.toString().trim();
        BreakIterator sentences = BreakIterator.getSentenceInstance(locale);
        sentences.setText(text);
        int end = text.length();
        for (int at = sentences.next(); at != BreakIterator.DONE; at = sentences.next()) {
            if (endsSentence(text.substring(0, at).trim())) {
                end = at;
                break;
            }
        }
        return unstopped(text.substring(0, end).trim());
    }

    /** Whether the explanation has more to say than the line a row shows. */
    static boolean leavesOut(CharSequence line, CharSequence explanation) {
        return !unstopped(explanation.toString().trim()).equals(unstopped(line.toString().trim()));
    }

    /** A line under a name is no sentence in a text: it ends without a full stop. */
    private static String unstopped(String line) {
        return line.endsWith(".") && !line.endsWith("..") || line.endsWith("。") ? line.substring(0, line.length() - 1) : line;
    }

    /** Not after an abbreviation: a single letter before the stop, or a bracket still open. */
    private static boolean endsSentence(String line) {
        if (line.length() < LEAST) return false;
        if (count(line, '(') > count(line, ')')) return false;
        if (!line.endsWith(".")) return true;
        int start = line.length() - 1;
        while (start > 0 && Character.isLetter(line.charAt(start - 1))) start--;
        int letters = line.length() - 1 - start;
        return letters != 1;
    }

    private static int count(String text, char wanted) {
        int count = 0;
        for (int i = 0; i < text.length(); i++) if (text.charAt(i) == wanted) count++;
        return count;
    }
}
