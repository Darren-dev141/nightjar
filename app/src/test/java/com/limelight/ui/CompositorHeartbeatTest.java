package com.limelight.ui;

import android.app.Application;
import android.graphics.Rect;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.os.Looper;
import android.view.SurfaceControl;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.widget.FrameLayout;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.lang.reflect.Proxy;
import java.util.concurrent.TimeUnit;

import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

/**
 * Ported from the derflacco fork's CompositorHeartbeatTest (branch Artemide_Experimental_Async, GPL-3.0, commit
 * 784b4eca), on the looper's clock; the dot is added on start and removed on stop here.
 */
@Config(sdk = 33, application = Application.class)
@RunWith(RobolectricTestRunner.class)
public class CompositorHeartbeatTest {
    private static int color(View view) {
        return ((ColorDrawable) view.getBackground()).getColor();
    }

    private static void idle(long ms) {
        shadowOf(Looper.getMainLooper()).idleFor(ms, TimeUnit.MILLISECONDS);
    }

    @Test
    public void startAndStopAddAlternateAndRemoveTheDot() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        CompositorHeartbeat heartbeat = new CompositorHeartbeat(window);
        View dot = heartbeat.dot();
        assertNull("nothing before start", dot.getParent());

        heartbeat.start();
        shadowOf(Looper.getMainLooper()).idle();
        assertSame(window, dot.getParent());
        assertEquals(View.VISIBLE, dot.getVisibility());
        assertEquals(CompositorHeartbeat.COLOR_PHASE_ONE, color(dot));
        Drawable drawable = dot.getBackground();

        idle(CompositorHeartbeat.INTERVAL_MS);
        assertEquals(CompositorHeartbeat.COLOR_PHASE_TWO, color(dot));
        idle(CompositorHeartbeat.INTERVAL_MS);
        assertEquals(CompositorHeartbeat.COLOR_PHASE_ONE, color(dot));
        assertSame("a tick changes the colour of the one drawable", drawable, dot.getBackground());

        heartbeat.stop();
        assertFalse(heartbeat.running());
        assertEquals(View.GONE, dot.getVisibility());
        shadowOf(Looper.getMainLooper()).idle();
        assertNull("gone when stopped", dot.getParent());
        int stopped = color(dot);
        idle(CompositorHeartbeat.INTERVAL_MS * 3);
        assertEquals("no tick after stop", stopped, color(dot));
    }

    @Test
    @Config(sdk = 29)
    public void theTransparentLayerSitsWhereTheVideoIsOnScreen() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        window.layout(0, 0, 1920, 1080);
        Rect frame = new Rect(0, 0, 1920, 1080);
        SurfaceView video = new SurfaceView(RuntimeEnvironment.getApplication()) {
            @Override public SurfaceHolder getHolder() {
                return (SurfaceHolder) Proxy.newProxyInstance(SurfaceHolder.class.getClassLoader(),
                        new Class<?>[] {SurfaceHolder.class},
                        (proxy, method, args) -> method.getName().equals("getSurfaceFrame") ? frame : null);
            }
        };
        window.addView(video);
        ReflectionHelpers.setField(SurfaceView.class, video, "mSurfaceControl",
                new SurfaceControl.Builder().setName("video").build());

        video.layout(0, 0, 1920, 1080);
        assertEquals("at its own corner", new Rect(0, 0, 1, 1), CompositorHeartbeat.visibleSpot(video, frame));
        // Fill with an ultrawide stream: the sides are cut off.
        video.layout(-320, 0, 2240, 1080);
        assertEquals("a surface of the view's size", new Rect(320, 0, 321, 1),
                CompositorHeartbeat.visibleSpot(video, new Rect(0, 0, 2560, 1080)));
        assertEquals("a surface of twice the view's size", new Rect(640, 0, 642, 2),
                CompositorHeartbeat.visibleSpot(video, new Rect(0, 0, 5120, 2160)));
        // A 1:1 picture larger than the screen, then a desktop zoom.
        video.layout(-960, -540, 2880, 1620);
        assertEquals(new Rect(960, 540, 961, 541), CompositorHeartbeat.visibleSpot(video, new Rect(0, 0, 3840, 2160)));
        video.layout(0, 0, 1920, 1080);
        video.setPivotX(0);
        video.setPivotY(0);
        video.setScaleX(2);
        video.setScaleY(2);
        video.setTranslationX(-500);
        assertEquals(new Rect(250, 0, 251, 1), CompositorHeartbeat.visibleSpot(video, frame));
        video.setTranslationX(-4000);
        assertNull("nothing of it on screen", CompositorHeartbeat.visibleSpot(video, frame));

        // The running layer follows, and only when there is something to follow.
        CompositorHeartbeat heartbeat = CompositorHeartbeat.forStream(window, video);
        heartbeat.keepOnScreen();
        heartbeat.start();
        assertTrue(heartbeat.usesSurfaceControl());
        heartbeat.keepOnScreen();
        assertEquals(new Rect(0, 0, 1, 1), ReflectionHelpers.getField(heartbeat, "placed"));
        video.setTranslationX(-500);
        heartbeat.keepOnScreen();
        assertEquals(new Rect(250, 0, 251, 1), ReflectionHelpers.getField(heartbeat, "placed"));
        video.setTranslationX(0);
        heartbeat.keepOnScreen();
        assertEquals(new Rect(0, 0, 1, 1), ReflectionHelpers.getField(heartbeat, "placed"));
        heartbeat.stop();
        heartbeat.keepOnScreen();
    }

    @Test
    public void restartingBeforeDeferredRemovalReusesTheDotWithoutDuplicateAdd() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        CompositorHeartbeat heartbeat = new CompositorHeartbeat(window);
        View dot = heartbeat.dot();

        heartbeat.start();
        heartbeat.stop();
        assertEquals(View.GONE, dot.getVisibility());
        heartbeat.start();
        shadowOf(Looper.getMainLooper()).idle();

        assertSame(window, dot.getParent());
        assertEquals(1, window.getChildCount());
        assertEquals(View.VISIBLE, dot.getVisibility());
        heartbeat.stop();
        shadowOf(Looper.getMainLooper()).idle();
    }

    @Test
    public void stoppingDuringDispatchWindowVisibilityChangedDoesNotCrash() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        CompositorHeartbeat heartbeat = new CompositorHeartbeat(window);
        View dot = heartbeat.dot();
        heartbeat.start();
        View sibling = new View(RuntimeEnvironment.getApplication()) {
            @Override
            protected void onWindowVisibilityChanged(int visibility) {
                super.onWindowVisibilityChanged(visibility);
                if (visibility == View.GONE) {
                    heartbeat.stop();
                }
            }
        };
        window.addView(sibling, 0);

        window.dispatchWindowVisibilityChanged(View.GONE);
        assertEquals(View.GONE, dot.getVisibility());
        shadowOf(Looper.getMainLooper()).idle();
        assertNull(dot.getParent());
        assertEquals(1, window.getChildCount());
    }

    @Test
    @Config(sdk = 35)
    public void setRequestedFrameRateTargetsTheDotOnApi35() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        CompositorHeartbeat heartbeat = new CompositorHeartbeat(window);
        heartbeat.setRequestedFrameRate(144f);
        assertEquals(144f, heartbeat.dot().getRequestedFrameRate(), 0f);
    }

    @Test
    @Config(sdk = 35)
    public void forRefreshRecoveryUsesChoreographerOnApi35AndStopsCleanly() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        CompositorHeartbeat heartbeat = CompositorHeartbeat.forRefreshRecovery(window);
        heartbeat.setRequestedFrameRate(120f);
        heartbeat.start();
        assertSame(window, heartbeat.dot().getParent());
        assertEquals(CompositorHeartbeat.COLOR_PHASE_ONE, color(heartbeat.dot()));

        shadowOf(Looper.getMainLooper()).runOneTask();
        assertEquals(CompositorHeartbeat.COLOR_PHASE_TWO, color(heartbeat.dot()));

        heartbeat.stop();
        assertFalse(heartbeat.running());
        shadowOf(Looper.getMainLooper()).idle();
        assertNull(heartbeat.dot().getParent());
        int stopped = color(heartbeat.dot());
        idle(50);
        assertEquals(stopped, color(heartbeat.dot()));
    }

    @Test
    public void theDotTakesNoFocusTouchOrAccessibility() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        CompositorHeartbeat heartbeat = new CompositorHeartbeat(window);
        heartbeat.start();
        View dot = heartbeat.dot();
        assertFalse(dot.isFocusable());
        assertFalse(dot.isFocusableInTouchMode());
        assertFalse(dot.isClickable());
        assertFalse(dot.isLongClickable());
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, dot.getImportantForAccessibility());
        assertFalse(dot.isImportantForAccessibility());
        heartbeat.stop();
    }

    @Test
    public void streamFallbackUsesNearZeroAlphaOnePixelAndOneSecondInterval() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        CompositorHeartbeat heartbeat = CompositorHeartbeat.forStream(window, null);
        assertFalse(heartbeat.usesSurfaceControl());
        assertTrue(heartbeat.matchesStreamTarget(window, null));
        assertFalse(heartbeat.matchesStreamTarget(new FrameLayout(RuntimeEnvironment.getApplication()), null));
        View dot = heartbeat.dot();
        assertNotNull(dot);

        heartbeat.start();
        shadowOf(Looper.getMainLooper()).idle();
        assertEquals(1, dot.getLayoutParams().width);
        assertEquals(1, dot.getLayoutParams().height);
        assertEquals(CompositorHeartbeat.FALLBACK_ALPHA_ONE, color(dot));

        idle(CompositorHeartbeat.STREAM_INTERVAL_MS - 100L);
        assertEquals("must not tick before 1000 ms", CompositorHeartbeat.FALLBACK_ALPHA_ONE, color(dot));
        idle(100L);
        assertEquals(CompositorHeartbeat.FALLBACK_ALPHA_TWO, color(dot));

        heartbeat.stop();
        assertFalse(heartbeat.matchesStreamTarget(window, null));
        shadowOf(Looper.getMainLooper()).idle();
        assertNull(dot.getParent());
    }

    @Test
    public void manualStreamUsesOpaqueOneDpViewBlackAt100Ms() {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        window.getResources().getDisplayMetrics().density = 2.0f;
        CompositorHeartbeat heartbeat = CompositorHeartbeat.forManualStream(window);
        assertFalse(heartbeat.usesSurfaceControl());
        assertTrue(heartbeat.matchesStreamTarget(window, null, true));
        assertFalse(heartbeat.matchesStreamTarget(window, null, false));
        View dot = heartbeat.dot();
        assertNotNull(dot);

        heartbeat.start();
        shadowOf(Looper.getMainLooper()).idle();
        assertEquals(2, dot.getLayoutParams().width);
        assertEquals(2, dot.getLayoutParams().height);
        assertEquals(CompositorHeartbeat.COLOR_PHASE_ONE, color(dot));

        idle(CompositorHeartbeat.INTERVAL_MS);
        assertEquals(CompositorHeartbeat.COLOR_PHASE_TWO, color(dot));
        idle(CompositorHeartbeat.INTERVAL_MS);
        assertEquals(CompositorHeartbeat.COLOR_PHASE_ONE, color(dot));

        heartbeat.stop();
        assertFalse(heartbeat.matchesStreamTarget(window, null, true));
        shadowOf(Looper.getMainLooper()).idle();
        assertNull(dot.getParent());
    }

    @Test
    public void fallbackToViewAlphaFreesSurfaceControlAndStartsDotWhenSurfaceControlInvalid() throws Exception {
        FrameLayout window = new FrameLayout(RuntimeEnvironment.getApplication());
        android.view.SurfaceView surfaceView = new android.view.SurfaceView(RuntimeEnvironment.getApplication());
        CompositorHeartbeat heartbeat = CompositorHeartbeat.forStream(window, surfaceView);
        android.os.HandlerThread fakeThread = new android.os.HandlerThread("fake-sc-heartbeat");
        fakeThread.start();
        try {
            Class<?> modeClass = Class.forName("com.limelight.ui.CompositorHeartbeat$Mode");
            Object scMode = org.robolectric.util.ReflectionHelpers.getStaticField(modeClass, "SURFACE_CONTROL_CLEAR");
            org.robolectric.util.ReflectionHelpers.setField(heartbeat, "mode", scMode);
            org.robolectric.util.ReflectionHelpers.setField(heartbeat, "running", true);
            org.robolectric.util.ReflectionHelpers.setField(heartbeat, "scThread", fakeThread);

            // SurfaceView is not attached, so hasValidSurfaceControl(surfaceView) is false.
            // Fallback must still stop/free the SurfaceControl thread and start the View alpha dot.
            org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                    heartbeat,
                    "fallbackToViewAlphaOnMainThread",
                    org.robolectric.util.ReflectionHelpers.ClassParameter.from(android.view.Surface.class, null));
            shadowOf(Looper.getMainLooper()).idle();

            assertFalse("switched away from SurfaceControl mode", heartbeat.usesSurfaceControl());
            assertNull("scThread was freed", org.robolectric.util.ReflectionHelpers.getField(heartbeat, "scThread"));
            assertNull("scSurface was freed", org.robolectric.util.ReflectionHelpers.getField(heartbeat, "scSurface"));
            assertNull("scLayer was freed", org.robolectric.util.ReflectionHelpers.getField(heartbeat, "scLayer"));
            View dot = heartbeat.dot();
            assertNotNull("fallback View alpha dot created", dot);
            assertSame("fallback dot attached to window", window, dot.getParent());
            assertEquals(View.VISIBLE, dot.getVisibility());
            assertEquals(CompositorHeartbeat.FALLBACK_ALPHA_ONE, color(dot));

            idle(CompositorHeartbeat.STREAM_INTERVAL_MS);
            assertEquals(CompositorHeartbeat.FALLBACK_ALPHA_TWO, color(dot));

            heartbeat.stop();
            shadowOf(Looper.getMainLooper()).idle();
            assertNull(dot.getParent());
        } finally {
            fakeThread.quit();
        }
    }
}
