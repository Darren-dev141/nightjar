package com.limelight;

import android.content.Intent;
import android.content.ServiceConnection;
import android.os.Bundle;
import android.view.View;
import android.widget.TextView;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.PairingManager;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import static org.junit.Assert.*;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 28, application = android.app.Application.class,
        shadows = PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class RemoteSetupActivityTest {
    @Test public void onlyMarkedSiblingsUseAnotherIdForRemoteVerification() {
        ComputerDetails saved = new ComputerDetails();
        saved.uuid = "pc#48989";
        ComputerDetails candidate = new ComputerDetails();
        candidate.uuid = "pc";
        candidate.pairState = PairingManager.PairState.PAIRED;
        assertEquals(R.string.remote_failed, RemoteSetupActivity.verificationProblem(saved, candidate));
        saved.serverId = "pc";
        assertEquals(0, RemoteSetupActivity.verificationProblem(new ComputerDetails(saved), candidate));
        candidate.uuid = saved.uuid;
        assertEquals(R.string.remote_failed, RemoteSetupActivity.verificationProblem(saved, candidate));
    }

    @Test public void sameCertificateAndUuidDoNotBypassRevokedPairingOrViewingRights() {
        com.limelight.nvstream.http.ComputerDetails expected = new com.limelight.nvstream.http.ComputerDetails();
        expected.uuid = "paired-pc";
        com.limelight.nvstream.http.ComputerDetails candidate = new com.limelight.nvstream.http.ComputerDetails(expected);
        assertEquals(R.string.remote_pair_revoked, RemoteSetupActivity.verificationProblem(expected, candidate));
        candidate.pairState = com.limelight.nvstream.http.PairingManager.PairState.PAIRED;
        candidate.permission = 0;
        assertEquals(R.string.remote_permission_denied, RemoteSetupActivity.verificationProblem(expected, candidate));
        candidate.permission = com.limelight.nvstream.http.ComputerDetails.PERMISSION_LAUNCH;
        assertEquals(0, RemoteSetupActivity.verificationProblem(expected, candidate));
        candidate.permission = -1; // Sunshine does not advertise the permissions extension.
        assertEquals(0, RemoteSetupActivity.verificationProblem(expected, candidate));
        candidate.uuid = "another-pc";
        assertEquals(R.string.remote_failed, RemoteSetupActivity.verificationProblem(expected, candidate));
    }
    /** The text of {@code id} for {@code locale} on a phone or on a TV. */
    private static String text(int id, String locale, boolean television) {
        android.content.res.Configuration config = new android.content.res.Configuration(
                org.robolectric.RuntimeEnvironment.getApplication().getResources().getConfiguration());
        config.setLocale(java.util.Locale.forLanguageTag(locale));
        config.uiMode = (config.uiMode & ~android.content.res.Configuration.UI_MODE_TYPE_MASK) |
                (television ? android.content.res.Configuration.UI_MODE_TYPE_TELEVISION : android.content.res.Configuration.UI_MODE_TYPE_NORMAL);
        return org.robolectric.RuntimeEnvironment.getApplication().createConfigurationContext(config).getString(id);
    }

    /**
     * TV run on a TCL C6K (German): step 1 said "Das Telefon allein…". On a TV, Prepare and Connect speak of this
     * device in every language the guide has, and phones keep their text.
     */
    @Test public void onATvTheGuideSpeaksOfThisDeviceNotAPhone() {
        java.io.File[] dirs = new java.io.File("src/main/res").listFiles((dir, name) ->
                name.matches("values(-[a-z]{2}(-r[A-Z]{2})?)?") && new java.io.File(dir, name + "/strings_remote_setup.xml").exists());
        assertNotNull(dirs);
        assertEquals("the guide's languages", 15, dirs.length);
        for (java.io.File dir : dirs) {
            String qualifier = dir.getName().equals("values") ? "" : dir.getName().substring("values-".length());
            assertTrue(qualifier + " has a TV override",
                    new java.io.File(dir.getParentFile(), dir.getName() + "-television/strings_remote_setup.xml").exists());
            String locale = qualifier.isEmpty() ? "en" : qualifier.replace("-r", "-");
            for (int id : new int[] {R.string.remote_prepare, R.string.remote_vpn}) {
                assertNotEquals(locale + " TV text differs from the phone's", text(id, locale, false), text(id, locale, true));
            }
        }
        assertFalse(text(R.string.remote_prepare, "en", true).toLowerCase(java.util.Locale.ROOT).contains("phone"));
        assertFalse(text(R.string.remote_vpn, "en", true).toLowerCase(java.util.Locale.ROOT).contains("phone"));
        assertFalse(text(R.string.remote_prepare, "de", true).contains("Smartphone"));
        assertFalse(text(R.string.remote_vpn, "de", true).contains("Smartphone"));
        assertTrue("phones keep their text", text(R.string.remote_prepare, "de", false).contains("Das Smartphone allein"));
    }

    /**
     * TV run follow-up: step 3 told a TV to "use mobile data". On a TV, Verify asks to move this device to another
     * network in every language the guide has, and phones keep their mobile data hint.
     */
    @Test public void onATvVerifyNamesNoMobileData() {
        java.io.File[] dirs = new java.io.File("src/main/res").listFiles((dir, name) ->
                name.matches("values(-[a-z]{2}(-r[A-Z]{2})?)?") && new java.io.File(dir, name + "/strings_remote_setup.xml").exists());
        assertNotNull(dirs);
        assertEquals("the guide's languages", 15, dirs.length);
        for (java.io.File dir : dirs) {
            String qualifier = dir.getName().equals("values") ? "" : dir.getName().substring("values-".length());
            String locale = qualifier.isEmpty() ? "en" : qualifier.replace("-r", "-");
            assertNotEquals(locale + " TV text differs from the phone's",
                    text(R.string.remote_verify, locale, false), text(R.string.remote_verify, locale, true));
        }
        assertFalse(text(R.string.remote_verify, "en", true).contains("mobile data"));
        assertTrue(text(R.string.remote_verify, "en", true).contains("Disconnect this device"));
        assertFalse(text(R.string.remote_verify, "de", true).contains("mobile Daten"));
        assertTrue("phones keep their text", text(R.string.remote_verify, "de", false).contains("nutze mobile Daten"));
        assertTrue("phones keep their text", text(R.string.remote_verify, "en", false).contains("use mobile data"));
    }

    public static class OfflineActivity extends RemoteSetupActivity {
        @Override public boolean bindService(Intent intent, ServiceConnection connection, int flags) { return false; }
    }
    @Test public void guideNavigatesAndPreservesStepWithoutAnyServiceOrNetwork() {
        try (ActivityController<OfflineActivity> controller = Robolectric.buildActivity(OfflineActivity.class).setup()) {
            OfflineActivity activity = controller.get();
            assertFalse(activity.findViewById(R.id.remote_previous).isEnabled());
            activity.findViewById(R.id.remote_next).performClick();
            assertEquals(View.VISIBLE, activity.findViewById(R.id.remote_link).getVisibility());
            activity.findViewById(R.id.remote_next).performClick();
            assertEquals(View.GONE, activity.findViewById(R.id.remote_next).getVisibility());
            assertFalse(activity.findViewById(R.id.remote_test).isEnabled());
            assertTrue(((TextView) activity.findViewById(R.id.remote_description)).getText().toString().contains("another network"));
            Bundle saved = new Bundle();
            controller.saveInstanceState(saved);
            assertEquals(2, saved.getInt("step"));
            activity.findViewById(R.id.remote_previous).performClick();
            assertEquals(View.VISIBLE, activity.findViewById(R.id.remote_next).getVisibility());
        }
    }

    /** A PC that Play over the internet reaches needs no VPN: the guide says so and goes on to the test. */
    @Test
    public void aPcThatIsReadyForPlayingAwaySkipsTheVpnStep() throws Exception {
        ComputerDetails pc = new ComputerDetails();
        pc.uuid = "test-pc";
        pc.serverCert = com.limelight.nativeapi.NativeApiFixtures.certificate();
        pc.pairState = PairingManager.PairState.PAIRED;
        pc.internetKey = true;
        com.limelight.computers.ComputerManagerService.ComputerManagerBinder binder =
                new com.limelight.computers.ComputerManagerService().new ComputerManagerBinder() {
                    @Override public ComputerDetails getComputer(String uuid) { return pc; }
                };
        Intent intent = new Intent(org.robolectric.RuntimeEnvironment.getApplication(), OfflineActivity.class)
                .putExtra(RemoteSetupActivity.EXTRA_PC_UUID, "test-pc");
        try (ActivityController<OfflineActivity> controller = Robolectric.buildActivity(OfflineActivity.class, intent)
                .create().start().resume().visible()) {
            OfflineActivity activity = controller.get();
            TextView heading = activity.findViewById(R.id.remote_heading);
            TextView description = activity.findViewById(R.id.remote_description);
            assertEquals(activity.getString(R.string.remote_step, 1, 3), heading.getText().toString());
            ServiceConnection conn = org.robolectric.util.ReflectionHelpers.getField(activity, "service");
            conn.onServiceConnected(null, binder);
            String ready = activity.getString(R.string.away_ready);
            long until = System.currentTimeMillis() + 5000;
            while (!description.getText().toString().startsWith(ready) && System.currentTimeMillis() < until) {
                org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle();
                Thread.sleep(10);
            }
            assertTrue(description.getText().toString().startsWith(ready));
            assertEquals(activity.getString(R.string.remote_step, 1, 2), heading.getText().toString());

            activity.findViewById(R.id.remote_next).performClick();
            assertEquals(activity.getString(R.string.remote_step, 2, 2), heading.getText().toString());
            assertEquals(activity.getString(R.string.remote_verify_ready), description.getText().toString());
            assertEquals("no VPN step", View.GONE, activity.findViewById(R.id.remote_link).getVisibility());
            assertTrue(activity.findViewById(R.id.remote_test).isEnabled());

            activity.findViewById(R.id.remote_previous).performClick();
            assertEquals(activity.getString(R.string.remote_step, 1, 2), heading.getText().toString());
        }
    }

    @Test
    public void startTestDefersComputerLookupOffUiThreadWhileHostManagerInitializes() throws Exception {
        java.util.concurrent.CountDownLatch lookupEntered = new java.util.concurrent.CountDownLatch(1);
        java.util.concurrent.CountDownLatch releaseLookup = new java.util.concurrent.CountDownLatch(1);
        java.util.concurrent.atomic.AtomicBoolean lookupReturned = new java.util.concurrent.atomic.AtomicBoolean();
        com.limelight.computers.ComputerManagerService serviceInstance = new com.limelight.computers.ComputerManagerService();
        com.limelight.computers.ComputerManagerService.ComputerManagerBinder blockingBinder =
                serviceInstance.new ComputerManagerBinder() {
                    @Override public com.limelight.nvstream.http.ComputerDetails getComputer(String uuid) {
                        lookupEntered.countDown();
                        try {
                            releaseLookup.await(30, java.util.concurrent.TimeUnit.SECONDS);
                        } catch (InterruptedException e) {
                            Thread.currentThread().interrupt();
                        }
                        lookupReturned.set(true);
                        return null;
                    }

                    @Override public String getUniqueId() {
                        return "uid";
                    }
                };

        Intent intent = new Intent(org.robolectric.RuntimeEnvironment.getApplication(), OfflineActivity.class)
                .putExtra(RemoteSetupActivity.EXTRA_PC_UUID, "test-pc");
        try (ActivityController<OfflineActivity> controller = Robolectric.buildActivity(OfflineActivity.class, intent)
                .create().start().resume().visible()) {
            OfflineActivity activity = controller.get();
            ServiceConnection conn = org.robolectric.util.ReflectionHelpers.getField(activity, "service");
            conn.onServiceConnected(null, blockingBinder);

            // Step 0 -> Step 1 -> Step 2 (Test).
            activity.findViewById(R.id.remote_next).performClick();
            activity.findViewById(R.id.remote_next).performClick();
            View testButton = activity.findViewById(R.id.remote_test);
            assertTrue(testButton.isEnabled());

            testButton.performClick();
            // A click that looked the computer up itself would return only once the lookup gave up.
            assertFalse("startTest must not block UI thread", lookupReturned.get());
            assertEquals(activity.getString(R.string.remote_running),
                    ((TextView) activity.findViewById(R.id.remote_result)).getText().toString());
            assertTrue("worker entered background getComputer",
                    lookupEntered.await(2, java.util.concurrent.TimeUnit.SECONDS));

            releaseLookup.countDown();
            long until = System.currentTimeMillis() + 5000;
            String expected = activity.getString(R.string.remote_pair_first);
            while (System.currentTimeMillis() < until) {
                org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle();
                if (expected.equals(((TextView) activity.findViewById(R.id.remote_result)).getText().toString())) {
                    break;
                }
                Thread.sleep(10);
            }
            assertEquals(expected, ((TextView) activity.findViewById(R.id.remote_result)).getText().toString());
        }
    }
}
