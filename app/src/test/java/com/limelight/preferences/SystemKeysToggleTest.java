/** "System keys here or on the PC": the stream's choice over "Send system keys". */
package com.limelight.preferences;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

public class SystemKeysToggleTest {
    @Test
    public void theToggledChoiceHoldsInFullScreenAndInAWindow() {
        PreferenceConfiguration config = new PreferenceConfiguration();
        for (boolean setting : new boolean[] { false, true }) {
            for (boolean fullScreenOnly : new boolean[] { false, true }) {
                config.captureSystemKeys = setting;
                config.systemKeysFullscreenOnly = fullScreenOnly;
                for (boolean inWindow : new boolean[] { false, true }) {
                    assertEquals(config.sendsSystemKeys(inWindow), config.sendsSystemKeys(inWindow, null));
                    assertEquals(true, config.sendsSystemKeys(inWindow, Boolean.TRUE));
                    assertEquals(false, config.sendsSystemKeys(inWindow, Boolean.FALSE));
                }
            }
        }
    }
}
