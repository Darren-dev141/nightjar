package com.limelight.ui;

import android.app.Application;
import android.content.Context;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import static org.junit.Assert.*;

/** The Control Center's slider offers the settings' sizes, Automatic first, and says what each step is. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class, qualifiers = "en")
public class OverlaySizeSliderTest {
    private final Context context = RuntimeEnvironment.getApplication();

    @Test
    public void everyStepIsASizeOfTheSettings() {
        String[] names = context.getResources().getStringArray(R.array.overlay_size_names);
        int[] percents = {0, 75, 85, 100, 115, 130, 150};
        assertEquals(percents.length, names.length);
        for (int position = 0; position < percents.length; position++) {
            assertEquals(percents[position], OverlaySizeSlider.percent(context, position));
            assertEquals(position, OverlaySizeSlider.position(context, percents[position]));
            assertEquals(names[position], OverlaySizeSlider.text(context, position));
            if (position > 0) assertEquals(percents[position] + "%", names[position]);
        }
    }

    @Test
    public void aSizeThatIsNoStepShowsAsTheNearest() {
        assertEquals("a computer's 50%", 1, OverlaySizeSlider.position(context, 50));
        assertEquals(3, OverlaySizeSlider.position(context, 105));
        assertEquals(6, OverlaySizeSlider.position(context, 400));
    }
}
