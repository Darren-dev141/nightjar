package com.limelight.nvstream;

import com.limelight.nvstream.av.video.VideoDecoderRenderer;
import com.limelight.nvstream.http.LimelightCryptoProvider;

import org.robolectric.util.ReflectionHelpers;

import java.security.PrivateKey;
import java.security.cert.X509Certificate;

// Waits for a test connection's startup thread. Nothing in it sleeps or polls, so it only fails to
// finish when it hangs; the bound turns a hang into a failure and is not a speed check, which a
// loaded test machine (Robolectric under a parallel build) would miss now and then.
public final class ConnectionStartup {
    public static final long HANG_GUARD_MS = 60_000;

    private ConnectionStartup() {}

    public static Thread await(NvConnection connection) throws InterruptedException {
        Thread worker = ReflectionHelpers.getField(connection, "connectionThread");
        worker.join(HANG_GUARD_MS);
        return worker;
    }

    /** An identity without certificate or key, for connections that never reach TLS. */
    public static LimelightCryptoProvider crypto() {
        return new LimelightCryptoProvider() {
            @Override public X509Certificate getClientCertificate() { return null; }
            @Override public PrivateKey getClientPrivateKey() { return null; }
            @Override public byte[] getPemEncodedClientCertificate() { return new byte[0]; }
            @Override public String encodeBase64String(byte[] data) { return ""; }
        };
    }

    /** A video renderer whose setup fails. */
    public static VideoDecoderRenderer refusingRenderer() {
        return new VideoDecoderRenderer() {
            @Override public int setup(int format, int width, int height, int rate) { return -1; }
            @Override public void start() {}
            @Override public void stop() {}
            @Override public void cleanup() {}
            @Override public int getCapabilities() { return 0; }
            @Override public void setHdrMode(boolean enabled, byte[] metadata) {}
            @Override public int submitDecodeUnit(byte[] data, int length, int type, int frame, int frameType,
                    char latency, long received, long queued, long receivedNs, long presentationUs) { return 0; }
        };
    }
}
