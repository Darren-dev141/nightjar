/** Copy link: puts a link to a game's page on the clipboard. */
package com.limelight.utils;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.os.Build;
import android.widget.Toast;

import com.limelight.LimeLog;
import com.limelight.R;
import com.limelight.nativeapi.CachedAppListSource;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.PlayLink;
import com.limelight.ui.GlassForm;

public final class PlayLinks {
    private PlayLinks() { }

    /** Whether Copy link is offered for a game of this PC: a TV has no clipboard to copy it to. */
    public static boolean offered(Context context, ComputerDetails pc) {
        return pc != null && pc.uuid != null && pc.serverCert != null && GlassForm.of(context) != GlassForm.TELEVISION;
    }

    /** What the PC's app list calls the game. Its number where the PC gives its apps no UUIDs. */
    public static String appKey(Context context, ComputerDetails pc, ConsoleSnapshot.Source source, int appId) {
        String uuid = "";
        if (source != null) {
            uuid = new CachedAppListSource(context.getCacheDir()).uuidOf(pc, source.installId, appId);
            if (uuid.isEmpty() && source.appUuid != null) uuid = source.appUuid;
        }
        return uuid.isEmpty() ? Integer.toString(appId) : uuid;
    }

    public static void copy(Context context, ComputerDetails pc, ConsoleSnapshot.Source source, int appId, String title) {
        copy(context, pc, appKey(context, pc, source, appId), title);
    }

    public static void copy(Context context, ComputerDetails pc, String app, String title) {
        String link = PlayLink.make(pc.uuid, app, title == null ? "" : title);
        if (link == null || !toClipboard(context, link)) {
            Toast.makeText(context, R.string.play_link_copy_failed, Toast.LENGTH_LONG).show();
        } else if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            // Later versions show what was copied themselves.
            Toast.makeText(context, R.string.play_link_copied, Toast.LENGTH_SHORT).show();
        }
    }

    private static boolean toClipboard(Context context, String link) {
        ClipboardManager clipboard = context.getSystemService(ClipboardManager.class);
        if (clipboard == null) return false;
        try {
            clipboard.setPrimaryClip(ClipData.newPlainText(context.getString(R.string.play_link_copy), link));
            return true;
        } catch (RuntimeException denied) {
            LimeLog.warning("Copy link: the clipboard refused: " + denied.getClass().getSimpleName());
            return false;
        }
    }
}
