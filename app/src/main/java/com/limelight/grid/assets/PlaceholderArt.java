package com.limelight.grid.assets;

import com.limelight.console.GameInfoModel;

import java.io.DataInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Map;
import java.util.Set;

/**
 * The pictures PCs bring themselves: a grey box, a desktop, Steam's mark. Hosts answer {@code /appasset} with one of them
 * for a game nobody gave a cover, rather than a 404, so the file is recognised by its bytes, and the title's own tile stands
 * in for it as for a game with no art at all. Which files these are says nightjar-policy ({@code game_info::built_in}),
 * for desktop Nightjar and this app alike.
 */
public final class PlaceholderArt {
    /** Their SHA-256 by their length, so a real cover is never hashed. */
    private static volatile Map<Long, Set<String>> known;

    private PlaceholderArt() {
    }

    /** True when {@code file} is a cover of the game's own: on disk and not one of the host's stand-ins. */
    public static boolean isCover(File file) {
        return file != null && file.isFile() && !matches(file);
    }

    public static boolean matches(File file) {
        long length = file.length();
        Set<String> digests = known().get(length);
        if (digests == null) return false;
        byte[] data = new byte[(int) length];
        try (DataInputStream in = new DataInputStream(new FileInputStream(file))) {
            in.readFully(data);
            return digests.contains(sha256(data));
        } catch (IOException e) {
            // An unreadable file decodes to no cover anyway.
            return false;
        }
    }

    private static Map<Long, Set<String>> known() {
        Map<Long, Set<String>> list = known;
        if (list == null) known = list = GameInfoModel.builtInPictures();
        return list;
    }

    static String sha256(byte[] data) {
        try {
            StringBuilder hex = new StringBuilder();
            for (byte b : MessageDigest.getInstance("SHA-256").digest(data)) {
                hex.append(String.format((java.util.Locale) null, "%02x", b));
            }
            return hex.toString();
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }
}
