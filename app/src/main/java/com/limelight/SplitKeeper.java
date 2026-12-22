package com.limelight;

import android.app.Service;
import android.content.Intent;
import android.os.Binder;
import android.os.IBinder;

/**
 * Keeps the first split screen side's process while the second side plays. That process put the two sides together
 * (activity embedding), and Android takes the second side off the screen when it goes: with the first side's game quit,
 * the second would end moments after it took the whole screen. The second side binds it for as long as it is there.
 */
public class SplitKeeper extends Service {
    private static boolean bound;

    /** The second side still needs this process. */
    static boolean holds() {
        return bound;
    }

    @Override
    public IBinder onBind(Intent intent) {
        bound = true;
        return new Binder();
    }

    @Override
    public boolean onUnbind(Intent intent) {
        bound = false;
        GameSplitSide.endUnusedProcess(null);
        return false;
    }
}
