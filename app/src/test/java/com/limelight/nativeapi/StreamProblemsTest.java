package com.limelight.nativeapi;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;

import java.util.List;

/** The PC's problems as the shared policy answers them, in this app's words. */
@RunWith(RobolectricTestRunner.class)
public class StreamProblemsTest {
    @Test
    public void eachProblemIsAParagraphInThePcsOrderAndAnUnknownOneIsLeftOut() {
        android.content.res.Resources resources = RuntimeEnvironment.getApplication().getResources();
        StreamProblems two = StreamProblems.parse(
                "{\"problems\":[\"sound_stopped\",\"fan_noise\",\"controller_driver\"],\"reconnect\":true}");
        assertEquals(List.of("sound_stopped", "controller_driver"), two.names);
        assertTrue(two.reconnect);
        assertEquals(resources.getString(R.string.pc_problem_sound_stopped) + "\n\n"
                + resources.getString(R.string.pc_problem_controller_driver), two.text(resources));
        assertEquals("the next equal answer changes nothing", two, StreamProblems.parse(
                "{\"problems\":[\"sound_stopped\",\"controller_driver\"],\"reconnect\":true}"));
    }

    @Test
    public void nothingWrongSaysNothing() {
        for (String answer : new String[] {null, "{\"problems\":[],\"reconnect\":false}",
                "{\"problems\":[\"fan_noise\"],\"reconnect\":true}"}) {
            StreamProblems none = StreamProblems.parse(answer);
            assertSame(StreamProblems.NONE, none);
            assertNull(none.text(RuntimeEnvironment.getApplication().getResources()));
            assertFalse(none.reconnect);
        }
    }
}
