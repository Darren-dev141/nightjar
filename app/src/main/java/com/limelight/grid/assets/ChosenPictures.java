package com.limelight.grid.assets;

import android.content.Context;

import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.jni.NightjarConsoleJni;

import java.io.File;

/**
 * The pictures people chose for their PCs' apps, over the PC's own cover and the one looked up by itself (kept by
 * Rust's {@code nightjar_core::console::pictures}). Whatever shows a game's cover names it by {@link #artKey}: the key
 * of what was chosen, else {@link NvApp#getAssetCacheKey()}, the PC's. So a choice has its own place in every cache,
 * and a card, shortcut or tile that keeps a key keeps the picture.
 */
public final class ChosenPictures {
    /** The name for Nightjar's own tile, which no picture has: a key with it stands for "no picture, and none looked for". */
    private static final String OWN_TILE = "00000000-0000-8000-8000-000000000000";
    /** Where a picture's name, a UUID, says its version: 8 for a chosen one, 3 in the key of a PC's cover. */
    private static final int NAME_LENGTH = OWN_TILE.length(), VERSION_AT = 14;

    private ChosenPictures() {
    }

    /** The key of the picture {@code app} of this PC shows. */
    public static String artKey(Context context, String hostUuid, NvApp app) {
        return artKey(context.getFilesDir(), hostUuid, app);
    }

    static String artKey(File filesDir, String hostUuid, NvApp app) {
        String name = filesDir == null || hostUuid == null || app.showsAutomaticPicture() ? null
                : NightjarConsoleJni.pictureOf(filesDir.getAbsolutePath(), hostUuid, app.getStableId(), app.getAppUuid(),
                app.getAppId(), app.getAppName());
        return name == null ? app.getAssetCacheKey() : app.getAppId() + "-" + (name.isEmpty() ? OWN_TILE : name);
    }

    /** True for the key of something chosen: the PC and the lookup have no say in it. */
    public static boolean isChosen(String key) {
        int name = key == null ? 0 : key.length() - NAME_LENGTH;
        return name > 1 && key.charAt(name - 1) == '-' && key.charAt(name + VERSION_AT) == '8';
    }

    /** True for the key of Nightjar's own tile, chosen in place of a picture. */
    public static boolean isOwnTile(String key) {
        return isChosen(key) && key.endsWith(OWN_TILE);
    }

    /** The file of a chosen picture's key; there is none for Nightjar's own tile. */
    static File file(File filesDir, String key) {
        return new File(filesDir, "console/pictures/" + key.substring(key.length() - NAME_LENGTH));
    }

    /** Shows {@code picture}, an image file's bytes, for the app from now on, or Nightjar's own tile for null. */
    public static boolean choose(Context context, String hostUuid, NvApp app, byte[] picture) {
        return NightjarConsoleJni.pictureChoose(context.getFilesDir().getAbsolutePath(), hostUuid, app.getStableId(),
                app.getAppUuid(), app.getAppId(), app.getAppName(), picture) != null;
    }

    /** Leaves the app's picture to the PC and the lookup again. */
    public static boolean automatic(Context context, String hostUuid, NvApp app) {
        return NightjarConsoleJni.pictureAutomatic(context.getFilesDir().getAbsolutePath(), hostUuid, app.getStableId(),
                app.getAppUuid(), app.getAppId(), app.getAppName());
    }
}
