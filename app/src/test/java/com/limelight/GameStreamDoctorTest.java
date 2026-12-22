package com.limelight;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

/** What this device itself knows is wrong with the stream, for the Control Center's first page. */
public class GameStreamDoctorTest {
    @Test
    public void aSilentStreamNamesWhatIsOffOnThisDevice() {
        assertEquals(0, GameStreamDoctor.soundProblem(false, false, false));
        assertEquals(R.string.stream_problem_device_volume, GameStreamDoctor.soundProblem(false, false, true));
        assertEquals(R.string.stream_problem_sound_off, GameStreamDoctor.soundProblem(false, true, false));
        assertEquals("the stream's own switch first: the volume alone would not bring it back",
                R.string.stream_problem_sound_off, GameStreamDoctor.soundProblem(false, true, true));
    }

    @Test
    public void aCallThatPausesTheSoundIsTheOnlyReasonNamed() {
        for (boolean offHere : new boolean[] {false, true}) {
            for (boolean deviceSilent : new boolean[] {false, true}) {
                assertEquals(0, GameStreamDoctor.soundProblem(true, offHere, deviceSilent));
            }
        }
    }
}
