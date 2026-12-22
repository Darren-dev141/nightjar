package com.limelight.binding.input.keyboard;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * The keys of the on-screen PC keyboard, row by row. Every layout shares the physical key positions
 * and their codes, so a press always sends what a US keyboard sends from that spot; the layout
 * changes only the legends, so the key shows what a host set to the same layout types. German adds
 * the ISO key between Shift and Y, swaps Z and Y, and gives AltGr to the right Alt key. French adds
 * the ISO key between Shift and W, swaps A and Q and Z and W, moves M beside L, and gives AltGr to
 * the right Alt key.
 *
 * <p>{@link PcKeyGroups} says which groups of keys are shown. The letters keep their places in every
 * combination; what is left fills the width and the height the full keyboard would take.
 */
public final class PcKeyboardLayout {
    public static final String AUTO = "auto";
    public static final String US = "us";
    public static final String DE = "de";
    public static final String FR = "fr";
    public static final String[] IDS = {US, DE, FR};

    /** Rows of the keyboard with every group shown. */
    public static final int FULL_ROWS = 6;
    /** Width of the main block, and of it plus the navigation block, in key units. */
    private static final float MAIN_WIDTH = 15;
    private static final float WIDTH = 18.5f;
    private static final float NAV_X = 15.5f;

    /** Built once each, on the main thread or a test's, so a layout can be compared by identity. */
    private static final Map<String, PcKeyboardLayout> BUILT = new HashMap<>();

    public final String id;
    public final PcKeyGroups groups;
    private final List<List<PcKey>> rows;

    private PcKeyboardLayout(String id, PcKeyGroups groups, List<List<PcKey>> rows) {
        this.id = id;
        this.groups = groups;
        this.rows = rows;
    }

    private static synchronized PcKeyboardLayout of(String id, PcKeyGroups groups) {
        String name = id + groups.hashCode();
        PcKeyboardLayout layout = BUILT.get(name);
        if (layout == null) {
            layout = build(id, groups);
            BUILT.put(name, layout);
        }
        return layout;
    }

    /** The same layout showing the given groups of keys. */
    public PcKeyboardLayout with(PcKeyGroups groups) {
        return of(id, groups);
    }

    public List<List<PcKey>> rows() {
        return rows;
    }

    public int rowCount() {
        return rows.size();
    }

    public float widthUnits() {
        return groups.navigation ? WIDTH : MAIN_WIDTH;
    }

    /** The key with the given id, or null. Ids name the US key at that position, such as "Y" or "Backquote". */
    public PcKey key(String keyId) {
        for (List<PcKey> row : rows) {
            for (PcKey key : row) {
                if (key.id.equals(keyId)) return key;
            }
        }
        return null;
    }

    /** The layout with every group of keys. */
    public static PcKeyboardLayout byId(String id) {
        return of(FR.equals(id) || DE.equals(id) ? id : US, PcKeyGroups.ALL);
    }

    /** The layout for the preference value ("auto", "us", "de" or "fr"); auto follows the system language. */
    public static PcKeyboardLayout resolve(String preference, Locale locale) {
        if (FR.equals(preference) || DE.equals(preference) || US.equals(preference)) return byId(preference);
        if (usesGermanKeys(locale)) return byId(DE);
        return byId(usesFrenchKeys(locale) ? FR : US);
    }

    /** QWERTZ is the norm in Germany, Austria, Luxembourg and Liechtenstein; Swiss and other German speakers differ. */
    private static boolean usesGermanKeys(Locale locale) {
        if (locale == null || !"de".equals(locale.getLanguage())) return false;
        String country = locale.getCountry();
        return country.isEmpty() || "DE".equals(country) || "AT".equals(country)
                || "LU".equals(country) || "LI".equals(country);
    }

    /** AZERTY is the norm in France and Monaco; Belgian, Canadian and Swiss French use other layouts. */
    private static boolean usesFrenchKeys(Locale locale) {
        if (locale == null || !"fr".equals(locale.getLanguage())) return false;
        String country = locale.getCountry();
        return country.isEmpty() || "FR".equals(country) || "MC".equals(country);
    }

    private static PcKeyboardLayout build(String id, PcKeyGroups groups) {
        boolean de = DE.equals(id);
        boolean fr = FR.equals(id);
        String esc = fr ? "Échap" : "Esc";
        String prtSc = de ? "Druck" : fr ? "Impr. écran" : "PrtSc";
        String scrLk = de ? "Rollen" : fr ? "Défil" : "ScrLk";
        String ins = de ? "Einfg" : fr ? "Inser" : "Ins";
        String home = de ? "Pos1" : fr ? "Origine" : "Home";
        String pgUp = de ? "Bild↑" : fr ? "Page préc." : "PgUp";
        String del = de ? "Entf" : fr ? "Suppr" : "Del";
        String end = de ? "Ende" : fr ? "Fin" : "End";
        String pgDn = de ? "Bild↓" : fr ? "Page suiv." : "PgDn";
        String caps = de ? "⇪" : fr ? "Verr. maj" : "Caps";
        String ctrl = de ? "Strg" : "Ctrl";
        List<List<PcKey>> rows = new ArrayList<>();
        Row r;

        // Function row. PrtSc, ScrLk and Pause go with it or with the navigation keys below them.
        if (groups.function) {
            r = new Row(rows);
            r.add("Esc", 0x1B, esc, 1, false);
            r.gap(1);
            for (int i = 0; i < 12; i++) {
                if (i == 4 || i == 8) r.gap(0.5f);
                r.add("F" + (i + 1), 0x70 + i, "F" + (i + 1), 1, true);
            }
            if (groups.navigation) {
                r.at(NAV_X);
                r.add("PrtSc", 0x2C, prtSc, 1, false);
                r.add("ScrLk", 0x91, scrLk, 1, false);
                r.add("Pause", 0x13, "Pause", 1, false);
            }
        }

        // Number row.
        if (groups.numbers) {
            r = new Row(rows);
            // Without the function row Esc sits where a compact keyboard has it; Backspace gives up the room.
            if (!groups.function) r.add("Esc", 0x1B, esc, 1, false);
            if (de) {
                r.add("Backquote", 0xC0, "^", "°", null, 1);
                r.add("1", 0x31, "1", "!", null, 1);
                r.add("2", 0x32, "2", "\"", "²", 1);
                r.add("3", 0x33, "3", "§", "³", 1);
                r.add("4", 0x34, "4", "$", null, 1);
                r.add("5", 0x35, "5", "%", null, 1);
                r.add("6", 0x36, "6", "&", null, 1);
                r.add("7", 0x37, "7", "/", "{", 1);
                r.add("8", 0x38, "8", "(", "[", 1);
                r.add("9", 0x39, "9", ")", "]", 1);
                r.add("0", 0x30, "0", "=", "}", 1);
                r.add("Minus", 0xBD, "ß", "?", "\\", 1);
                r.add("Equal", 0xBB, "´", "`", null, 1);
            } else if (fr) {
                r.add("Backquote", 0xC0, "²", null, null, 1);
                r.add("1", 0x31, "&", "1", null, 1);
                r.add("2", 0x32, "é", "2", "~", 1);
                r.add("3", 0x33, "\"", "3", "#", 1);
                r.add("4", 0x34, "'", "4", "{", 1);
                r.add("5", 0x35, "(", "5", "[", 1);
                r.add("6", 0x36, "-", "6", "|", 1);
                r.add("7", 0x37, "è", "7", "`", 1);
                r.add("8", 0x38, "_", "8", "\\", 1);
                r.add("9", 0x39, "ç", "9", "^", 1);
                r.add("0", 0x30, "à", "0", "@", 1);
                r.add("Minus", 0xBD, ")", "°", "]", 1);
                r.add("Equal", 0xBB, "=", "+", "}", 1);
            } else {
                r.add("Backquote", 0xC0, "`", "~", null, 1);
                String shifted = "!@#$%^&*()";
                for (int i = 1; i <= 10; i++) {
                    String digit = String.valueOf(i % 10);
                    r.add(digit, 0x30 + i % 10, digit, String.valueOf(shifted.charAt(i - 1)), null, 1);
                }
                r.add("Minus", 0xBD, "-", "_", null, 1);
                r.add("Equal", 0xBB, "=", "+", null, 1);
            }
            r.add("Backspace", 0x08, "⌫", groups.function ? 2 : 1, true);
            if (groups.navigation) insertRow(r, ins, home, pgUp);
        }

        // Top letter row.
        r = new Row(rows);
        r.add("Tab", 0x09, "Tab", 1.5f, true);
        String top = "QWERTYUIOP";
        String topFr = "AZERTYUIOP";
        for (int i = 0; i < top.length(); i++) {
            char c = top.charAt(i);
            // German swaps Z and Y; the key at the US Q position carries the French A.
            String legend = de ? (c == 'Y' ? "Z" : String.valueOf(c))
                    : fr ? String.valueOf(topFr.charAt(i)) : String.valueOf(c);
            String altGr = de ? (c == 'Q' ? "@" : c == 'E' ? "€" : null)
                    : fr && c == 'E' ? "€" : null;
            r.add(String.valueOf(c), c, legend, null, altGr, 1);
        }
        if (de) {
            r.add("BracketLeft", 0xDB, "Ü", null, null, 1);
            r.add("BracketRight", 0xDD, "+", "*", "~", 1);
            r.add("Enter", 0x0D, "↵", 1.5f, true);
        } else if (fr) {
            r.add("BracketLeft", 0xDB, "^", "¨", null, 1);
            r.add("BracketRight", 0xDD, "$", "£", "¤", 1);
            r.add("Enter", 0x0D, "↵", 1.5f, true);
        } else {
            r.add("BracketLeft", 0xDB, "[", "{", null, 1);
            r.add("BracketRight", 0xDD, "]", "}", null, 1);
            r.add("Backslash", 0xDC, "\\", "|", null, 1.5f);
        }
        // Without the number row the two navigation rows move down one, into the gap beside the home row.
        if (groups.navigation) {
            if (groups.numbers) deleteRow(r, del, end, pgDn);
            else insertRow(r, ins, home, pgUp);
        }

        // Home row.
        r = new Row(rows);
        r.add("Caps", 0x14, caps, de || fr ? 2.25f : 1.75f, false);
        String homeRow = "ASDFGHJKL";
        String homeRowFr = "QSDFGHJKL";
        for (int i = 0; i < homeRow.length(); i++) {
            char c = homeRow.charAt(i);
            r.add(String.valueOf(c), c, fr ? String.valueOf(homeRowFr.charAt(i)) : String.valueOf(c), null, null, 1);
        }
        if (de) {
            r.add("Semicolon", 0xBA, "Ö", null, null, 1);
            r.add("Quote", 0xDE, "Ä", null, null, 1);
            r.add("Backslash", 0xDC, "#", "'", null, 1.75f);
        } else if (fr) {
            r.add("Semicolon", 0xBA, "M", null, null, 1);
            r.add("Quote", 0xDE, "ù", "%", null, 1);
            r.add("Backslash", 0xDC, "*", "µ", null, 1.75f);
        } else {
            r.add("Semicolon", 0xBA, ";", ":", null, 1);
            r.add("Quote", 0xDE, "'", "\"", null, 1);
            r.add("Enter", 0x0D, "↵", 2.25f, true);
        }

        if (groups.navigation && !groups.numbers) deleteRow(r, del, end, pgDn);

        // Bottom letter row.
        r = new Row(rows);
        r.modifier("ShiftL", PcModifier.SHIFT, de ? "⇧" : fr ? "Maj" : "Shift", de || fr ? 1.25f : 2.25f);
        if (de) r.add("IntlBackslash", 0xE2, "<", ">", "|", 1);
        else if (fr) r.add("IntlBackslash", 0xE2, "<", ">", null, 1);
        if (fr) {
            String bottomFr = "WXCVBN";
            String idsFr = "ZXCVBN";
            for (int i = 0; i < bottomFr.length(); i++) {
                char idChar = idsFr.charAt(i);
                r.add(String.valueOf(idChar), idChar, String.valueOf(bottomFr.charAt(i)), null, null, 1);
            }
            // M moved beside L, so its US position carries the comma and the rest shift along.
            r.add("M", 0x4D, ",", "?", null, 1);
            r.add("Comma", 0xBC, ";", ".", null, 1);
            r.add("Period", 0xBE, ":", "/", null, 1);
            r.add("Slash", 0xBF, "!", "§", null, 1);
        } else {
            String bottom = "ZXCVBNM";
            for (int i = 0; i < bottom.length(); i++) {
                char c = bottom.charAt(i);
                char legend = de && c == 'Z' ? 'Y' : c;
                r.add(String.valueOf(c), c, String.valueOf(legend), null, de && c == 'M' ? "µ" : null, 1);
            }
            if (de) {
                r.add("Comma", 0xBC, ",", ";", null, 1);
                r.add("Period", 0xBE, ".", ":", null, 1);
                r.add("Slash", 0xBF, "-", "_", null, 1);
            } else {
                r.add("Comma", 0xBC, ",", "<", null, 1);
                r.add("Period", 0xBE, ".", ">", null, 1);
                r.add("Slash", 0xBF, "/", "?", null, 1);
            }
        }
        r.modifier("ShiftR", PcModifier.SHIFT, de ? "⇧" : fr ? "Maj" : "Shift", groups.numbers ? 2.75f : 1.25f);
        // Without the number row Backspace sits where phone keyboards have it; Shift gives up the room.
        if (!groups.numbers) r.add("Backspace", 0x08, "⌫", 1.5f, true);
        if (groups.navigation) {
            r.at(NAV_X + 1);
            r.add("Up", 0x26, "↑", 1, true);
        }

        // Space row. With neither row above the letters Esc comes here, and Space gives up the room.
        r = new Row(rows);
        boolean escHere = !groups.function && !groups.numbers;
        if (escHere) r.add("Esc", 0x1B, esc, 1.25f, false);
        r.modifier("CtrlL", PcModifier.CTRL, ctrl, 1.25f);
        r.modifier("WinL", PcModifier.WIN, "Win", 1.25f);
        r.modifier("AltL", PcModifier.ALT, "Alt", 1.25f);
        r.add("Space", 0x20, " ", escHere ? 5 : 6.25f, true);
        if (de || fr) r.modifier("AltGr", PcModifier.ALTGR, "AltGr", 1.25f);
        else r.modifier("AltR", PcModifier.ALT, "Alt", 1.25f);
        r.modifier("WinR", PcModifier.WIN, "Win", 1.25f);
        r.add("Menu", 0x5D, "Menu", 1.25f, false);
        r.modifier("CtrlR", PcModifier.CTRL, ctrl, 1.25f);
        if (groups.navigation) {
            r.at(NAV_X);
            r.add("Left", 0x25, "←", 1, true);
            r.add("Down", 0x28, "↓", 1, true);
            r.add("Right", 0x27, "→", 1, true);
        }

        List<List<PcKey>> frozen = new ArrayList<>();
        for (List<PcKey> row : rows) frozen.add(Collections.unmodifiableList(row));
        return new PcKeyboardLayout(id, groups, Collections.unmodifiableList(frozen));
    }

    private static void insertRow(Row r, String ins, String home, String pgUp) {
        r.at(NAV_X);
        r.add("Ins", 0x2D, ins, 1, true);
        r.add("Home", 0x24, home, 1, true);
        r.add("PgUp", 0x21, pgUp, 1, true);
    }

    private static void deleteRow(Row r, String del, String end, String pgDn) {
        r.at(NAV_X);
        r.add("Del", 0x2E, del, 1, true);
        r.add("End", 0x23, end, 1, true);
        r.add("PgDn", 0x22, pgDn, 1, true);
    }

    /** Appends keys left to right to the current row. */
    private static final class Row {
        private final List<PcKey> keys = new ArrayList<>();
        private float cursor;

        Row(List<List<PcKey>> rows) {
            rows.add(keys);
        }

        void gap(float width) {
            cursor += width;
        }

        void at(float x) {
            cursor = x;
        }

        void add(String id, int vk, String label, float width, boolean repeats) {
            keys.add(new PcKey(id, vk, label, null, null, null, cursor, width, repeats));
            cursor += width;
        }

        void add(String id, int vk, String label, String shiftLabel, String altGrLabel, float width) {
            keys.add(new PcKey(id, vk, label, shiftLabel, altGrLabel, null, cursor, width, true));
            cursor += width;
        }

        void modifier(String id, PcModifier modifier, String label, float width) {
            keys.add(new PcKey(id, modifier.vk, label, null, null, modifier, cursor, width, false));
            cursor += width;
        }
    }
}
