package com.limelight;

import android.app.Application;
import android.content.Context;

import com.limelight.binding.video.StreamMagnifier.Support;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.util.concurrent.atomic.AtomicInteger;

import static org.junit.Assert.*;

/** What the magnifier's tile does where the stream cannot show it, and what a closed lens costs. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, qualifiers = "en", application = Application.class,
        shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class GameMagnifierTest {
    private final Context context = RuntimeEnvironment.getApplication();

    @Test
    public void theTileNamesTheSettingToChange() {
        String vulkan = context.getString(R.string.title_vulkan_render), front = context.getString(R.string.title_vulkan_front_buffer);
        assertTrue(GameMagnifier.explanation(context, Support.DIRECT, true).contains(vulkan));
        String unavailable = GameMagnifier.explanation(context, Support.DIRECT, false);
        assertFalse("not one that is on already, or that this device lacks", unavailable.contains(vulkan));
        assertTrue(GameMagnifier.explanation(context, Support.FRONT_BUFFER, true).contains(front));
        assertEquals(context.getString(R.string.stream_magnifier_starting), GameMagnifier.explanation(context, Support.STARTING, true));
    }

    @Test
    public void withoutALensNothingIsHeldBackAndAScreenshotDoesNotWait() {
        Game game = Robolectric.buildActivity(Game.class).get();
        assertFalse(game.magnifier.isOpen());
        assertFalse(game.magnifier.ownsMouse());
        AtomicInteger captures = new AtomicInteger();
        game.magnifier.withoutLens(restore -> {
            captures.incrementAndGet();
            restore.run();
        });
        assertEquals(1, captures.get());
        game.magnifier.raise();
        game.magnifier.onOverlaysHidden();
        game.setIntent(new android.content.Intent());
        game.magnifier.onStreamReady();
        assertFalse("it never opens by itself", game.magnifier.isOpen());
    }
}
