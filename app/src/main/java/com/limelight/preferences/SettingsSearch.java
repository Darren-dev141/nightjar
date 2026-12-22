package com.limelight.preferences;

import java.text.Normalizer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.regex.Pattern;

/**
 * How a settings search finds and orders rows, by the words people know as well as by ours. The rule of
 * {@code nightjar_policy::settings_search} and the PC console's {@code search.ts}; all three answer the questions in
 * {@code protocol/policy/search-questions.json}.
 */
final class SettingsSearch {
    /** How many ranks {@link #rank} gives, 0 to RANKS - 1. */
    static final int RANKS = 4;
    static final int NOT_FOUND = -1;
    private static final Pattern COMBINING_MARKS = Pattern.compile("\\p{M}+");
    /** Marks people leave out: V-Sync, Wi-Fi, 4:4:4. */
    private static final Pattern MARKS = Pattern.compile("[-\u2010-\u2013:'\u2019]");
    private static final Pattern WHITESPACE = Pattern.compile("\\s+");
    private static final Set<String> FILLER = new HashSet<>(Arrays.asList(SettingsCatalogGen.SEARCH_FILLER));

    private SettingsSearch() { }

    /** A search as typed: all of it, and the words a row must have. */
    static final class Query {
        final String whole;
        final List<String> words = new ArrayList<>();

        Query(String typed) {
            List<String> all = split(plain(typed));
            // Only marks that plain drops: they are what was asked for, and nothing has them.
            if (all.isEmpty()) all = split(typed.toLowerCase(Locale.ROOT));
            whole = String.join(" ", all);
            for (String word : all) if (!FILLER.contains(word)) words.add(singular(word));
            if (words.isEmpty()) for (String word : all) words.add(singular(word));
        }
    }

    static boolean matches(String query, CharSequence title, CharSequence summary, CharSequence category) {
        return rank(new Query(query), title, text(summary) + "\n" + text(category), Collections.emptyList()) != NOT_FOUND;
    }

    /**
     * How well a row answers the search. 0: its name, or a phrase people use for it. 1: every word is in its name.
     * 2: in its name or those phrases. 3: anywhere.
     */
    static int rank(Query query, CharSequence title, String text, List<String> phrases) {
        String name = plain(text(title));
        if (name.equals(query.whole) || phrases.contains(query.whole)) return 0;
        String ours = plain(text);
        int rank = 1;
        for (String word : query.words) {
            if (name.contains(word)) continue;
            if (saying(phrases, word) != null) rank = Math.max(rank, 2);
            else if (ours.contains(word)) rank = 3;
            else return NOT_FOUND;
        }
        return rank;
    }

    /** The phrase that found a row where our own texts lack a word, or null: shown, so people learn our name. */
    static String also(Query query, CharSequence title, String text, List<String> phrases) {
        String ours = plain(text(title) + "\n" + text);
        for (String word : query.words) {
            if (!ours.contains(word)) return phrases.contains(query.whole) ? query.whole : saying(phrases, word);
        }
        return null;
    }

    /** What people type for a setting. */
    static List<String> phrases(String key) {
        for (String[] entry : SettingsCatalogGen.SEARCH_WORDS) {
            if (entry[0].equals(key)) return Arrays.asList(entry).subList(1, entry.length);
        }
        return Collections.emptyList();
    }

    /** The phrase with a part that starts with the word: "lag" is not in "flag". */
    private static String saying(List<String> phrases, String word) {
        for (String phrase : phrases) {
            for (String part : phrase.split(" ")) if (part.startsWith(word)) return phrase;
        }
        return null;
    }

    private static List<String> split(String text) {
        String trimmed = text.trim();
        return trimmed.isEmpty() ? new ArrayList<>() : Arrays.asList(WHITESPACE.split(trimmed));
    }

    /** "monitors" also finds "monitor". */
    private static String singular(String word) {
        return word.length() > 3 && word.endsWith("s") && !word.endsWith("ss") ? word.substring(0, word.length() - 1) : word;
    }

    private static String text(CharSequence value) {
        return value == null ? "" : value.toString();
    }

    private static String plain(String value) {
        String letters = COMBINING_MARKS.matcher(Normalizer.normalize(value, Normalizer.Form.NFKD)
                .toLowerCase(Locale.ROOT)).replaceAll("");
        return MARKS.matcher(letters).replaceAll("");
    }
}
