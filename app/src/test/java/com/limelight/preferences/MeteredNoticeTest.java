package com.limelight.preferences;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.SystemClock;
import android.text.format.DateUtils;

import com.limelight.R;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;

/** The mobile data notice at a stream's start: once a day, naming the setting where it helps. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class MeteredNoticeTest {
    private Application app;
    private PreferenceConfiguration config;

    @Before
    public void setUp() {
        app = RuntimeEnvironment.getApplication();
        // Robolectric's clock starts in 1970, where "never told" would be today.
        SystemClock.setCurrentTimeMillis(java.time.Instant.now().toEpochMilli());
        Shadows.shadowOf(app.getPackageManager()).setSystemFeature(PackageManager.FEATURE_TELEPHONY, true);
        config = new PreferenceConfiguration();
        config.layers = new StreamLayers.Result();
        config.layers.network = StreamLayers.Network.MOBILE;
    }

    private void toldAt(long at) {
        app.getSharedPreferences("stream_hints", Context.MODE_PRIVATE).edit().putLong("metered_told_at", at).commit();
    }

    @Test
    public void itIsToldOnceADayAndNamesTheCap() {
        String told = MeteredNotice.take(app, config, true);
        assertTrue(told, told.contains(app.getString(R.string.title_mobile_bitrate)));
        assertNull("not at the next start", MeteredNotice.take(app, config, true));
        toldAt(System.currentTimeMillis() - 2 * DateUtils.DAY_IN_MILLIS);
        assertNotNull("another day", MeteredNotice.take(app, config, true));
    }

    /** On by default, that switch hid the notice from everybody. */
    @Test
    public void hidingConnectionWarningsDoesNotHideIt() {
        assertTrue("the default", config.disableWarnings);
        assertNotNull(MeteredNotice.take(app, config, true));
    }

    @Test
    public void homeNetworksAreNotToldOfAndDoNotCount() {
        assertNull(MeteredNotice.take(app, config, false));
        assertNotNull(MeteredNotice.take(app, config, true));
    }

    @Test
    public void theCapIsNotNamedWhereItIsSetOrDoesNotAct() {
        config.mobileBitrateLimit = 10_000;
        assertEquals(app.getString(R.string.conn_metered), MeteredNotice.take(app, config, true));
        toldAt(0);
        config.mobileBitrateLimit = 0;
        config.layers.network = StreamLayers.Network.OTHER;
        assertEquals("a metered cable", app.getString(R.string.conn_metered), MeteredNotice.take(app, config, true));
    }

    @Test
    public void aLowerBitrateIsSaidWithTheSettingThatChangesIt() {
        config.layers.bitrateLowered = true;
        assertEquals(app.getString(R.string.conn_metered) + " " + app.getString(R.string.conn_metered_bitrate,
                app.getString(R.string.title_seekbar_bitrate)), MeteredNotice.take(app, config, true));
        assertNull("once a day", MeteredNotice.take(app, config, true));
    }
}
