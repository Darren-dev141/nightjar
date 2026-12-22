package com.limelight.nativeapi;

import android.content.Context;
import android.text.format.Formatter;

import com.limelight.R;
import com.limelight.nvstream.jni.Json;

/**
 * The update a game's store still has to finish on its PC, as the shared console rules decide it
 * ({@code nightjar_policy::console::UpdateLine}). They leave it out while the PC is away.
 */
public final class GameUpdate {
    public enum Kind { WAITING, UPDATING, PAUSED }

    public final Kind kind;
    /** What is still to download; null when the store does not say. */
    public final Long bytes;
    /** How far the download is; null when the store does not say. */
    public final Integer percent;

    GameUpdate(Kind kind, Long bytes, Integer percent) {
        this.kind = kind;
        this.bytes = bytes;
        this.percent = percent;
    }

    /** Null for a game with nothing to update, and for a kind this Nightjar does not know. */
    static GameUpdate parse(Json.Obj json) {
        if (json == null) return null;
        Kind kind;
        switch (json.optString("kind", "")) {
            case "waiting":
                kind = Kind.WAITING;
                break;
            case "updating":
                kind = Kind.UPDATING;
                break;
            case "paused":
                kind = Kind.PAUSED;
                break;
            default:
                return null;
        }
        return new GameUpdate(kind,
                json.has("bytes") && !json.isNull("bytes") ? json.optLong("bytes") : null,
                json.has("percent") && !json.isNull("percent") ? json.optInt("percent", 0) : null);
    }

    /** Whether Update now has something to ask the store for. */
    public boolean canStart() {
        return kind != Kind.UPDATING;
    }

    /** "Update waiting, 12 GB", "Updating, 40%", "Update paused, 40%"; without the number when it is unknown. */
    public String words(Context context) {
        switch (kind) {
            case WAITING:
                return bytes == null ? context.getString(R.string.game_update_waiting)
                        : context.getString(R.string.game_update_waiting_size, Formatter.formatShortFileSize(context, bytes));
            case UPDATING:
                return percent == null ? context.getString(R.string.game_update_running)
                        : context.getString(R.string.game_update_running_percent, percent);
            default:
                return percent == null ? context.getString(R.string.game_update_paused)
                        : context.getString(R.string.game_update_paused_percent, percent);
        }
    }
}
