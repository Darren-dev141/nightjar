package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.view.ContextThemeWrapper;
import android.view.LayoutInflater;
import android.view.View;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/** The bar of a wide window gives up its name where the room is short. */
@RunWith(RobolectricTestRunner.class)
// Real text widths decide what has room.
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = 34, application = Application.class, qualifiers = "w960dp-h540dp-land-television-xhdpi")
public class ShellTopBarTest {
    private static void layOut(View bar, int width) {
        bar.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(144, View.MeasureSpec.EXACTLY));
        bar.layout(0, 0, width, 144);
    }

    @Test
    public void theNameLeavesNothingBehindWhenItsRoomIsGone() {
        View bar = LayoutInflater.from(new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme))
                .inflate(R.layout.view_shell_top, null);
        View name = bar.findViewById(R.id.shell_name);
        layOut(bar, 1920);
        assertTrue("a wide bar says the app's name", name.getWidth() > 0);
        layOut(bar, 500);
        assertEquals("a narrow one shows no piece of it", 0, name.getWidth());
    }
}
