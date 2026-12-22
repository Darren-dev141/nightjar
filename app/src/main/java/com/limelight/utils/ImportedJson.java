/**
 * JSON from a file the user picked or from a PC. {@code org.json} reads nested values by recursion without a
 * limit, so a text of opening brackets overflows the stack, and that error ends the app instead of being reported.
 */
package com.limelight.utils;

import org.json.JSONException;
import org.json.JSONObject;

public final class ImportedJson {
    /** Far deeper than any file Nightjar or Artemis writes. */
    static final int MAX_DEPTH = 128;
    /** What ends an unquoted word in {@code org.json.JSONTokener}. */
    private static final String WORD_END = "{}[]/\\:,=;# \t\f";

    private ImportedJson() {}

    public static JSONObject object(String text) throws JSONException {
        return new JSONObject(checked(text));
    }

    /** Returns {@code text} when {@code org.json} can read it without running out of stack. */
    public static String checked(String text) throws JSONException {
        if (nestsTooDeep(text)) throw new JSONException("Nested deeper than " + MAX_DEPTH + " levels");
        return text;
    }

    /** Splits the text as {@code org.json} does, whose quotes, comments and separators are laxer than JSON's. */
    private static boolean nestsTooDeep(String text) {
        int depth = 0;
        int length = text.length();
        for (int i = 0; i < length; ) {
            char c = text.charAt(i++);
            switch (c) {
                case '{':
                case '[':
                    if (++depth > MAX_DEPTH) return true;
                    break;
                case '}':
                case ']':
                    depth--;
                    break;
                case '"':
                case '\'':
                    while (i < length && text.charAt(i) != c) i += text.charAt(i) == '\\' ? 2 : 1;
                    i++;
                    break;
                case '#':
                    i = lineEnd(text, i);
                    break;
                case '/':
                    if (text.startsWith("/", i)) {
                        i = lineEnd(text, i);
                    } else if (text.startsWith("*", i)) {
                        int end = text.indexOf("*/", i + 1);
                        i = end < 0 ? length : end + 2;
                    }
                    break;
                case ':':
                case '=':
                    if (text.startsWith(">", i)) i++;
                    break;
                case ' ':
                case '\t':
                case '\r':
                case '\n':
                case ',':
                case ';':
                    break;
                default:
                    while (i < length && WORD_END.indexOf(text.charAt(i)) < 0) i++;
            }
        }
        return false;
    }

    private static int lineEnd(String text, int from) {
        int i = from;
        while (i < text.length() && text.charAt(i) != '\n' && text.charAt(i) != '\r') i++;
        return i;
    }
}
