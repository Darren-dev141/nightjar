/**
 * Robolectric test verifying that AddComputerManually suppresses auto-opening the soft keyboard on Android TV
 * so the floating IME does not obscure the QR button and hint on launch (A-7).
 */
package com.limelight.preferences;

import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.view.WindowManager;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class, qualifiers = "w960dp-h540dp-land-television-xhdpi")
public class AddComputerManuallyTvImeTest {
    @Test
    public void televisionSuppressesSoftKeyboardOnLaunch() {
        try (ActivityController<AddComputerManually> controller = Robolectric.buildActivity(AddComputerManually.class).create()) {
            AddComputerManually screen = controller.get();
            int mode = screen.getWindow().getAttributes().softInputMode;
            int state = mode & WindowManager.LayoutParams.SOFT_INPUT_MASK_STATE;
            assertTrue("TV launch keeps IME hidden until the input is clicked (state=" + state + ")",
                    state == WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN
                            || state == WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN);
        }
    }

    /** Seen on a TV: Material's own, clear box came back behind the field with the first change of focus, and the fill and the ring were gone. */
    @Test
    public void theFieldKeepsItsFillAndRingWhenTheKeysComeAndGo() {
        androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().setInTouchMode(false);
        try (ActivityController<AddComputerManually> controller = Robolectric.buildActivity(AddComputerManually.class).setup().visible()) {
            AddComputerManually screen = controller.get();
            android.view.View field = screen.findViewById(com.limelight.R.id.hostTextView), add = screen.findViewById(com.limelight.R.id.addPcButton);
            android.graphics.drawable.Drawable fill = field.getBackground();
            for (android.view.View next : new android.view.View[] {add, field, add}) {
                assertTrue(next.requestFocus());
                org.robolectric.shadows.ShadowLooper.idleMainLooper(300, java.util.concurrent.TimeUnit.MILLISECONDS);
                org.junit.Assert.assertSame("the same fill", fill, field.getBackground());
                assertTrue("and not Material's", fill instanceof android.graphics.drawable.LayerDrawable && !(fill instanceof android.graphics.drawable.RippleDrawable));
            }
        } finally {
            androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().setInTouchMode(true);
        }
    }
}
