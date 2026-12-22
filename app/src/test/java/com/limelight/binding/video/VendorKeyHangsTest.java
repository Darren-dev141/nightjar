package com.limelight.binding.video;

import android.app.Application;
import android.content.Context;
import android.content.SharedPreferences;
import android.os.Build;
import android.preference.PreferenceManager;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.util.Arrays;
import java.util.List;

import static org.junit.Assert.*;

/** The record of decoders that hung with their low-latency keys: per decoder and format, per system build. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class)
public class VendorKeyHangsTest {
    private static final List<String> KEYS = Arrays.asList("vendor.mtk.vdec.low-latency.mode=1", "operating-rate=32767");
    private final Context context = RuntimeEnvironment.getApplication();

    @After
    public void clear() {
        records().edit().clear().commit();
    }

    private SharedPreferences records() {
        return context.getSharedPreferences(VendorKeyHangs.PREFS, Context.MODE_PRIVATE);
    }

    @Test
    public void aRecordHoldsForItsDecoderAndFormatOnly() {
        VendorKeyHangs.record(context, VendorKeyHangs.key("c2.mtk.hevc.decoder", "video/hevc"), KEYS);
        assertEquals(KEYS, VendorKeyHangs.recorded(context, VendorKeyHangs.key("c2.mtk.hevc.decoder", "video/hevc")));
        assertNull(VendorKeyHangs.recorded(context, VendorKeyHangs.key("c2.mtk.hevc.decoder", "video/av01")));
        assertNull(VendorKeyHangs.recorded(context, VendorKeyHangs.key("c2.mtk.av1.decoder", "video/hevc")));
        // A file of its own: settings, presets and profiles never carry it.
        assertTrue(PreferenceManager.getDefaultSharedPreferences(context).getAll().isEmpty());
    }

    @Test
    public void aSystemUpdateDropsEveryRecord() {
        VendorKeyHangs.record(context, VendorKeyHangs.key("c2.mtk.hevc.decoder", "video/hevc"), KEYS);
        VendorKeyHangs.record(context, VendorKeyHangs.key("c2.mtk.av1.decoder", "video/av01"), KEYS);
        records().edit().putString(VendorKeyHangs.STAMP, "1|an older build").commit();

        assertNull(VendorKeyHangs.recorded(context, VendorKeyHangs.key("c2.mtk.hevc.decoder", "video/hevc")));
        assertNull(VendorKeyHangs.recorded(context, VendorKeyHangs.key("c2.mtk.av1.decoder", "video/av01")));
        assertEquals(1, records().getAll().size());
        assertEquals(VendorKeyHangs.stamp(), records().getString(VendorKeyHangs.STAMP, null));
    }

    // Up to 8.0.1 the stamp started with the app's version code, so every app update brought the hang back.
    @Test
    public void anAppUpdateKeepsTheRecordsAlsoThoseOfAnOlderVersion() {
        String key = VendorKeyHangs.key("c2.mtk.hevc.decoder", "video/hevc");
        records().edit().putString(key, String.join(", ", KEYS))
                .putString(VendorKeyHangs.STAMP, "801|" + Build.FINGERPRINT).commit();

        assertEquals(KEYS, VendorKeyHangs.recorded(context, key));
        assertEquals(Build.FINGERPRINT, records().getString(VendorKeyHangs.STAMP, null));
        assertEquals(KEYS, VendorKeyHangs.recorded(context, key));
    }

    @Test
    public void theRecordsHoldForThisSystemBuild() {
        assertEquals(Build.FINGERPRINT, VendorKeyHangs.stamp());
    }

    @Test
    public void hasRecordsRecordedDecodersAndClearKeepStamp() {
        assertFalse(VendorKeyHangs.hasRecords(context));
        assertTrue(VendorKeyHangs.recordedDecoders(context).isEmpty());

        String hevc = VendorKeyHangs.key("c2.mtk.hevc.decoder", "video/hevc");
        String avc = VendorKeyHangs.key("c2.mtk.avc.decoder", "video/avc");
        VendorKeyHangs.record(context, hevc, KEYS);
        VendorKeyHangs.record(context, avc, KEYS);

        assertTrue(VendorKeyHangs.hasRecords(context));
        assertEquals(Arrays.asList(avc, hevc), VendorKeyHangs.recordedDecoders(context));

        VendorKeyHangs.clear(context);
        assertFalse(VendorKeyHangs.hasRecords(context));
        assertTrue(VendorKeyHangs.recordedDecoders(context).isEmpty());
        assertEquals(VendorKeyHangs.stamp(), records().getString(VendorKeyHangs.STAMP, null));
    }
}
