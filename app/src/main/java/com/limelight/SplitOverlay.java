package com.limelight;

import android.app.Activity;
import android.os.Build;
import android.os.Bundle;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.WindowManager;

import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.core.view.WindowInsetsControllerCompat;

/**
 * A see-through screen over both split screen sides (see {@link SplitScreen}). Android keeps every window of a side's
 * activity inside that side's half, so the Control Center and the screen selector stand on this one instead, over the
 * whole screen, while both games play on under it. It has nothing of its own: {@link SplitStage} opens it for a side,
 * in that side's process, and closes it with the last dialog on it.
 */
public abstract class SplitOverlay extends Activity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        still();
        WindowCompat.setDecorFitsSystemWindows(getWindow(), false);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowManager.LayoutParams params = getWindow().getAttributes();
            params.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
            getWindow().setAttributes(params);
        }
        WindowInsetsControllerCompat bars = WindowCompat.getInsetsController(getWindow(), getWindow().getDecorView());
        bars.setSystemBarsBehavior(WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
        bars.hide(WindowInsetsCompat.Type.systemBars());
        // A process made again for this screen alone has no stream to stand over.
        if (SplitStage.current() == null) finish();
    }

    @Override
    public void onAttachedToWindow() {
        super.onAttachedToWindow();
        SplitStage stage = SplitStage.current();
        if (stage != null && !isFinishing()) stage.opened(this);
    }

    @Override
    protected void onStop() {
        super.onStop();
        // Home, or the screen going off: the sides stop with it, and what stood here goes.
        if (!isFinishing()) finish();
    }

    @Override
    protected void onDestroy() {
        SplitStage stage = SplitStage.current();
        if (stage != null) stage.closed(this);
        super.onDestroy();
    }

    @Override
    public void finish() {
        super.finish();
        still();
    }

    // It comes and goes with what stands on it, which has its own entrance.
    @SuppressWarnings("deprecation")
    private void still() {
        overridePendingTransition(0, 0);
    }

    // Until its first dialog has the focus, a key or stick is the side's as before.
    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        SplitStage stage = SplitStage.current();
        return stage != null && stage.game().dispatchKeyEvent(event) || super.dispatchKeyEvent(event);
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent event) {
        SplitStage stage = SplitStage.current();
        return stage != null && stage.game().dispatchGenericMotionEvent(event) || super.dispatchGenericMotionEvent(event);
    }
}
