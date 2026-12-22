package com.limelight.binding.audio;

import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.http.TestHosts;
import com.limelight.nvstream.jni.MoonBridge;

import java.util.function.IntSupplier;

/** A stream's spatial sound on an output of the test's choosing, planned with a Rubylight 3.0 PC. */
public final class SpatialSoundFakes {
    private SpatialSoundFakes() {
    }

    /** Rubylight 3.0 whose native listing offers headphone surround. */
    static HostCapabilities rubylight() {
        try {
            return TestHosts.fixture("rubylight-30-serverinfo.xml").withNativeCapabilities("{\"api_version\":1,"
                    + "\"host\":{\"name\":\"RL\",\"version\":\"7.0.0\",\"unique_id\":\"rl\"},"
                    + "\"features\":[\"audio.headphone_surround\"],"
                    + "\"permissions\":{\"list\":true,\"view\":false,\"launch\":true,\"host_control\":false}}");
        } catch (org.json.JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    public static SpatialSound on(IntSupplier output) {
        SpatialSound sound = new SpatialSound(output);
        sound.plan(new MoonBridge.AudioConfiguration(2, 0x3), rubylight());
        return sound;
    }
}
