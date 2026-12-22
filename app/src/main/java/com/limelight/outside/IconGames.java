/**
 * The games played last under the app's icon, as dynamic shortcuts: a launcher shows them on a long press, and
 * many find them in their search. Each opens {@link com.limelight.ShortcutTrampoline}, like every shortcut.
 */
package com.limelight.outside;

import android.content.Context;
import android.content.pm.ShortcutInfo;
import android.content.pm.ShortcutManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.graphics.drawable.Icon;
import android.os.Build;

import com.limelight.R;
import com.limelight.console.KnownGames;
import com.limelight.grid.assets.DiskAssetLoader;
import com.limelight.grid.assets.PlaceholderArt;
import com.limelight.nvstream.http.NvApp;
import com.limelight.utils.ServerHelper;
import com.limelight.utils.ShortcutHelper;

import java.io.File;
import java.util.ArrayList;
import java.util.List;

final class IconGames {
    static final String PREFIX = "recent:";
    /** An adaptive icon is 108 dp wide, which is 432 px on the sharpest screens. */
    private static final int ICON_PX = 432;

    /** What this process put there last: the system counts the calls of an app in the background. */
    private static String shown;

    private IconGames() {
    }

    /**
     * Puts {@code games} there, the first on top, in place of those of before; null takes them all away. One the
     * player dragged to the home screen is theirs and stays.
     */
    static synchronized void show(Context context, List<KnownGames.Game> games) {
        ShortcutManager manager = context.getSystemService(ShortcutManager.class);
        if (manager == null) return;
        List<String> stale = new ArrayList<>();
        int others = 0;
        for (ShortcutInfo info : manager.getDynamicShortcuts()) {
            if (info.getId().startsWith(PREFIX)) stale.add(info.getId());
            else if (!info.getId().endsWith(ShortcutHelper.CONTINUE_SUFFIX)) others++;
        }
        int room = games == null ? 0
                : Math.max(0, Math.min(games.size(), manager.getMaxShortcutCountPerActivity() - others));
        // The first of them is the last game, which needs no Continue beside it.
        ShortcutHelper.tidyContinue(context, manager, room > 0);

        List<String> ids = new ArrayList<>();
        List<File> covers = new ArrayList<>();
        StringBuilder state = new StringBuilder();
        for (int rank = 0; rank < room; rank++) {
            KnownGames.Game game = games.get(rank);
            String id = PREFIX + ShortcutHelper.getShortcutIdForGame(game.pc, game.forShortcut(context));
            File cover = new DiskAssetLoader(context).getFile(game.pc.uuid, game.artKey(context));
            ids.add(id);
            covers.add(cover);
            state.append(id).append('\n').append(game.title()).append('\n').append(game.pc.displayName()).append('\n')
                    .append(cover.getPath()).append(cover.lastModified()).append('\n');
        }
        boolean complete = stale.containsAll(ids);
        stale.removeAll(ids);
        if (!stale.isEmpty()) manager.removeDynamicShortcuts(stale);
        if (complete && state.toString().equals(shown)) return;

        List<ShortcutInfo> wanted = new ArrayList<>();
        for (int rank = 0; rank < room; rank++) {
            KnownGames.Game game = games.get(rank);
            NvApp app = game.forShortcut(context);
            wanted.add(new ShortcutInfo.Builder(context, ids.get(rank))
                    .setIntent(ServerHelper.createAppShortcutIntent(context, game.pc, app, game.artKey(context)))
                    .setShortLabel(game.title())
                    .setLongLabel(game.title())
                    .setIcon(icon(context, covers.get(rank)))
                    .setRank(rank)
                    .build());
        }
        if (!wanted.isEmpty()) {
            // Removing a PC disabled them; it is back.
            manager.enableShortcuts(ids);
            if (!manager.addDynamicShortcuts(wanted)) return;
        }
        shown = state.toString();
    }

    /** The middle of the cover, which is taller than an icon; the app's PC icon without one. */
    private static Icon icon(Context context, File file) {
        Bitmap cover = PlaceholderArt.isCover(file) ? BitmapFactory.decodeFile(file.getPath()) : null;
        if (cover == null) return Icon.createWithResource(context, R.mipmap.ic_pc_scut);
        int side = Math.min(cover.getWidth(), cover.getHeight());
        int left = (cover.getWidth() - side) / 2;
        int top = (cover.getHeight() - side) / 2;
        Bitmap square = Bitmap.createBitmap(ICON_PX, ICON_PX, Bitmap.Config.ARGB_8888);
        new Canvas(square).drawBitmap(cover, new Rect(left, top, left + side, top + side),
                new Rect(0, 0, ICON_PX, ICON_PX), new Paint(Paint.FILTER_BITMAP_FLAG));
        cover.recycle();
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.O ? Icon.createWithAdaptiveBitmap(square)
                : Icon.createWithBitmap(square);
    }
}
