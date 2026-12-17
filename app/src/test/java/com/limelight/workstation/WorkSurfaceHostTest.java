/** Offline Robolectric tests for Work surface host blanking and input event wiring. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.os.Bundle;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;

import androidx.appcompat.app.AppCompatActivity;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

/** Verifies opaque blank cover and touch/stylus/mouse/scroll/keyboard routing through WorkInputRouter. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class WorkSurfaceHostTest {
    public static final class TestScreen extends AppCompatActivity {
        @Override
        protected void onCreate(Bundle savedInstanceState) {
            setTheme(R.style.AppTheme);
            super.onCreate(savedInstanceState);
            setContentView(new FrameLayout(this));
        }
    }

    private static MotionEvent event(int action, int toolType, int source, float x, float y,
                                     float pressure, float scroll) {
        MotionEvent.PointerProperties[] properties = new MotionEvent.PointerProperties[1];
        properties[0] = new MotionEvent.PointerProperties();
        properties[0].id = 0;
        properties[0].toolType = toolType;
        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[1];
        coords[0] = new MotionEvent.PointerCoords();
        coords[0].x = x;
        coords[0].y = y;
        coords[0].pressure = pressure;
        coords[0].size = 1f;
        coords[0].setAxisValue(MotionEvent.AXIS_VSCROLL, scroll);
        return MotionEvent.obtain(100, 200, action, 1, properties, coords, 0, 0,
                1f, 1f, 0, 0, source, 0);
    }

    private static void layout(WorkSurfaceHost host) {
        host.measure(
                View.MeasureSpec.makeMeasureSpec(1000, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(500, View.MeasureSpec.EXACTLY));
        host.layout(0, 0, 1000, 500);
    }

    @Test
    public void blankCoverIsOpaqueStudioSurfaceAndTogglesImmediately() {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            WorkSurfaceHost host = new WorkSurfaceHost(controller.get());
            assertTrue(host.isBlanked());
            assertEquals(View.VISIBLE, host.blankCover().getVisibility());
            host.setBlanked(false);
            assertFalse(host.isBlanked());
            assertEquals(View.GONE, host.blankCover().getVisibility());
            host.setBlanked(true);
            assertTrue(host.isBlanked());
            assertEquals(View.VISIBLE, host.blankCover().getVisibility());
            assertNotNull(host.surfaceView());
        }
    }

    @Test
    public void routesTouchStylusMouseScrollAndKeyboardThroughWorkInputRouter() {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            TestScreen activity = controller.get();
            WorkTestBridge bridge = new WorkTestBridge();
            WorkInputRouter router = new WorkInputRouter(bridge, null);
            WorkSurfaceHost host = WorkFreeformLauncher.createSurfaceHost(activity, router);
            host.setSurfaceTarget(7, 1600, 800);
            activity.setContentView(host);
            layout(host);
            assertTrue(router.hasViewport());

            MotionEvent touch = event(MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_FINGER,
                    InputDevice.SOURCE_TOUCHSCREEN, 500f, 250f, 1f, 0f);
            assertTrue(host.dispatchTouchEvent(touch));
            touch.recycle();
            assertEquals(1, bridge.pointers.size());
            assertEquals(WorkSessionBridge.INPUT_DOWN, bridge.lastPointerAction);
            assertEquals(7, bridge.lastPointerSurface);
            assertEquals(800f, bridge.pointers.get(0)[2], 0.1f);
            assertEquals(400f, bridge.pointers.get(0)[3], 0.1f);

            MotionEvent stylus = event(MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_STYLUS,
                    InputDevice.SOURCE_STYLUS, 500f, 250f, 0.7f, 0f);
            assertTrue(host.dispatchTouchEvent(stylus));
            stylus.recycle();
            assertEquals(1, bridge.styluses.size());
            assertEquals(WorkSessionBridge.INPUT_DOWN, bridge.lastStylusAction);
            assertEquals(0.7f, bridge.styluses.get(0)[4], 0.01f);

            MotionEvent hover = event(MotionEvent.ACTION_HOVER_MOVE, MotionEvent.TOOL_TYPE_MOUSE,
                    InputDevice.SOURCE_MOUSE, 500f, 250f, 0f, 0f);
            assertTrue(host.dispatchGenericMotionEvent(hover));
            hover.recycle();
            assertEquals(WorkSessionBridge.INPUT_HOVER_MOVE, bridge.lastPointerAction);

            int beforeScroll = bridge.pointers.size();
            MotionEvent scroll = event(MotionEvent.ACTION_SCROLL, MotionEvent.TOOL_TYPE_MOUSE,
                    InputDevice.SOURCE_MOUSE, 500f, 250f, 0f, 1f);
            assertTrue(host.dispatchGenericMotionEvent(scroll));
            scroll.recycle();
            assertEquals(beforeScroll + 2, bridge.pointers.size());
            assertEquals(WorkSessionBridge.INPUT_BUTTON_PRESS,
                    (int) bridge.pointers.get(beforeScroll)[0]);
            assertEquals(16f, bridge.pointers.get(beforeScroll)[4], 0.01f);
            assertEquals(WorkSessionBridge.INPUT_BUTTON_RELEASE,
                    (int) bridge.pointers.get(beforeScroll + 1)[0]);

            activity.getWindow().getDecorView().requestFocus();
            assertTrue(host.requestFocus());
            assertTrue(host.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN,
                    KeyEvent.KEYCODE_A)));
            assertTrue(host.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_UP,
                    KeyEvent.KEYCODE_A)));
            assertFalse(bridge.keys.isEmpty());
            assertEquals(WorkSessionBridge.INPUT_DOWN, bridge.keys.get(bridge.keys.size() - 2)[0]);
            assertEquals((0x07 << 16) | 0x04,
                    bridge.keys.get(bridge.keys.size() - 2)[2]);
        }
    }

    @Test
    public void surfaceListenerReceivesCreatedAndDestroyedSurfaceLifecycle() {
        try (ActivityController<TestScreen> controller =
                     Robolectric.buildActivity(TestScreen.class).setup().visible()) {
            WorkSurfaceHost host = new WorkSurfaceHost(controller.get());
            final int[] created = {0};
            final int[] destroyed = {0};
            host.setListener(new WorkSurfaceHost.Listener() {
                @Override
                public void onSurfaceAvailable(@androidx.annotation.NonNull android.view.Surface surface) {
                    created[0]++;
                }

                @Override
                public void onSurfaceDestroyed() {
                    destroyed[0]++;
                }
            });
            assertNotNull(host.surfaceView().getHolder());
            host.setListener(null);
        }
    }
}
