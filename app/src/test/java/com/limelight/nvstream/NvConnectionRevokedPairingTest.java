package com.limelight.nvstream;

import android.app.Application;

import com.limelight.R;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.av.video.VideoDecoderRenderer;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.http.TestHttpServer;
import com.limelight.nvstream.jni.MoonBridge;
import com.limelight.nvstream.jni.NightjarPolicyJni;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.lang.reflect.Proxy;
import java.security.cert.X509Certificate;
import java.util.ArrayList;
import java.util.List;

import static org.junit.Assert.*;

/** A start against a real loopback PC whose HTTPS service refuses this device or is another PC's. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class NvConnectionRevokedPairingTest {
    private static final int HTTP_PORTS = MoonBridge.ML_PORT_FLAG_TCP_47984 | MoonBridge.ML_PORT_FLAG_TCP_47989;
    /** Over plain HTTP nothing a PC says about the pairing counts, so this one claims it still stands. */
    private static final String SERVER_INFO = "<root status_code=\"200\"><appversion>7.1.431.0</appversion>"
            + "<uniqueid>pc</uniqueid><state>SUNSHINE_SERVER_BUSY</state><currentgame>73</currentgame>"
            + "<PairStatus>1</PairStatus></root>";
    private static final String REFUSAL = "<root status_code=\"401\" query=\"/serverinfo\" "
            + "status_message=\"The client is not authorized. Certificate verification failed.\"/>";

    private final List<Integer> failurePorts = new ArrayList<>();
    private final List<Integer> failures = new ArrayList<>();
    private final List<String> stages = new ArrayList<>();

    @Test public void aPcThatForgotThisDeviceSaysToPairAndIsNotRetried() throws Exception {
        for (int status : new int[] {200, 401}) {
            assertEquals(R.string.startup_not_paired, start(status, TestHttpServer.hostCert()));
            assertEquals(List.of(0), failures);
            assertEquals("not a blocked port", List.of(0), failurePorts);
            assertFalse("a recovery must not reconnect", NightjarPolicyJni.recoveryTransientStartup(
                    stages.get(0), failurePorts.get(0), failures.get(0)));
        }
    }

    @Test public void anotherPcAtTheAddressDoesNotSpeakForThePairing() throws Exception {
        assertEquals("it may be a stranger, so never lead to pairing with it",
                R.string.pc_another_answers, start(200, TestHttpServer.otherCert()));
        assertEquals(List.of(HTTP_PORTS), failurePorts);
        assertTrue("a recovery keeps looking for its PC", NightjarPolicyJni.recoveryTransientStartup(
                stages.get(0), failurePorts.get(0), failures.get(0)));
    }

    /** Sunshine's web UI has the PC's certificate and answers this to everybody. */
    @Test public void theWebUisRefusalDoesNotSpeakForThePairing() throws Exception {
        assertEquals(R.string.startup_connection_failed, start(TestHttpServer.Response.json(401,
                "{\"status_code\":401,\"status\":false,\"error\":\"Unauthorized\"}"), TestHttpServer.hostCert()));
        assertEquals(List.of(HTTP_PORTS), failurePorts);
    }

    private int start(int refusalStatus, X509Certificate pinned) throws Exception {
        return start(TestHttpServer.Response.xml(refusalStatus, REFUSAL), pinned);
    }

    private int start(TestHttpServer.Response refusal, X509Certificate pinned) throws Exception {
        failurePorts.clear();
        failures.clear();
        stages.clear();
        try (TestHttpServer server = new TestHttpServer(req -> "https".equals(req.scheme)
                ? refusal : TestHttpServer.Response.xml(200, SERVER_INFO))) {
            NvApp app = new NvApp("Game", 73, false);
            NvConnection connection = new NvConnection(RuntimeEnvironment.getApplication(),
                    new ComputerDetails.AddressTuple("127.0.0.1", server.httpPort()), server.httpsPort(), "device",
                    new StreamConfiguration.Builder().setApp(app).setHostIdentity("pc", "pc").setResumeOnly(true)
                            .setResolution(1280, 720).setRefreshRate(60)
                            .setSupportedVideoFormats(MoonBridge.VIDEO_FORMAT_H264).build(),
                    NativeApiFixtures.crypto(), pinned);
            connection.start(null, new NoVideo(), (NvConnectionListener) Proxy.newProxyInstance(
                    NvConnectionListener.class.getClassLoader(), new Class<?>[] {NvConnectionListener.class},
                    (proxy, method, args) -> {
                        if (method.getName().equals("stageFailed")) {
                            stages.add((String) args[0]);
                            failurePorts.add((Integer) args[1]);
                            failures.add((Integer) args[2]);
                        }
                        return null;
                    }));
            assertFalse("Connection startup did not finish", ConnectionStartup.await(connection).isAlive());
            assertTrue("nothing past serverinfo was asked", server.requests().stream()
                    .allMatch(req -> "/serverinfo".equals(req.path)));
            return connection.getStartupFailureMessage();
        }
    }

    private static final class NoVideo extends VideoDecoderRenderer {
        @Override public int setup(int format, int width, int height, int rate) {
            throw new AssertionError("A refused start opened video");
        }
        @Override public void start() { fail("A refused start showed video"); }
        @Override public void stop() {}
        @Override public void cleanup() {}
        @Override public int getCapabilities() { return 0; }
        @Override public void setHdrMode(boolean enabled, byte[] metadata) {}
        @Override public int submitDecodeUnit(byte[] data, int length, int type, int frame, int frameType,
                char latency, long received, long queued, long receivedNs, long presentationUs) { return 0; }
    }
}
