package com.limelight.binding.input;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

@RunWith(RobolectricTestRunner.class)
public class InputArrivalTest {
    private static byte motion(int source, int action, int tool) {
        MotionEvent.PointerProperties pointer = new MotionEvent.PointerProperties();
        pointer.toolType = tool;
        MotionEvent event = MotionEvent.obtain(1000, 1000, action, 1,
                new MotionEvent.PointerProperties[] { pointer },
                new MotionEvent.PointerCoords[] { new MotionEvent.PointerCoords() },
                0, 0, 1f, 1f, 1, 0, source, 0);
        try {
            return InputArrival.kind(event);
        } finally {
            event.recycle();
        }
    }

    @Test
    public void onlyInputThatWaitedLongEnoughToFeelIsLate() {
        assertFalse(InputArrival.late(0));
        assertFalse("two pictures at 60 Hz", InputArrival.late(33));
        assertTrue(InputArrival.late(50));
        assertFalse("an event without a real time", InputArrival.late(3_600_000));
    }

    @Test
    public void eachDeviceHasItsKind() {
        assertEquals(InputArrival.CONTROLLER, InputArrival.kind(new KeyEvent(1000, 1000, KeyEvent.ACTION_DOWN,
                KeyEvent.KEYCODE_BUTTON_A, 0, 0, 1, 0, 0, InputDevice.SOURCE_GAMEPAD)));
        assertEquals(InputArrival.KEY, InputArrival.kind(new KeyEvent(1000, 1000, KeyEvent.ACTION_DOWN,
                KeyEvent.KEYCODE_A, 0, 0, 1, 0, 0, InputDevice.SOURCE_KEYBOARD)));
        assertEquals(InputArrival.CONTROLLER, motion(InputDevice.SOURCE_JOYSTICK,
                MotionEvent.ACTION_MOVE, MotionEvent.TOOL_TYPE_UNKNOWN));
        assertEquals(InputArrival.TOUCH, motion(InputDevice.SOURCE_TOUCHSCREEN,
                MotionEvent.ACTION_DOWN, MotionEvent.TOOL_TYPE_FINGER));
        assertEquals(InputArrival.MOUSE_BUTTON, motion(InputDevice.SOURCE_MOUSE,
                MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.TOOL_TYPE_MOUSE));
        assertEquals(InputArrival.MOUSE_MOVE, motion(InputDevice.SOURCE_MOUSE,
                MotionEvent.ACTION_HOVER_MOVE, MotionEvent.TOOL_TYPE_MOUSE));
        assertEquals(InputArrival.WHEEL, motion(InputDevice.SOURCE_MOUSE,
                MotionEvent.ACTION_SCROLL, MotionEvent.TOOL_TYPE_MOUSE));
    }
}
