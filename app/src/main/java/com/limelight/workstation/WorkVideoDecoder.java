/** Live Android MediaCodec Surface decoder for Nightjar Workstation video access units. */
package com.limelight.workstation;

import android.media.MediaCodec;
import android.media.MediaFormat;
import android.view.Surface;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Decodes authenticated H.264, HEVC and AV1 Work access units directly onto one or more live
 * {@link Surface}s. One {@link MediaCodec} is active at a time; switching codec, resolution or
 * surface releases the old codec, blanks the output and requests a fresh IDR from the Work
 * session. Decode failures drop the codec immediately, request an IDR and refuse deltas until
 * the next independent picture arrives. {@link #clear()} releases the codec and blanks output
 * synchronously on detach, handoff, revocation, isolation loss or Activity pause.
 *
 * <p>{@link CodecFactory} and {@link CodecSink} are injectable so Robolectric JVM tests cover
 * dispatch, reconfiguration, IDR retry and immediate clear without hardware {@code MediaCodec}.
 */
public final class WorkVideoDecoder {
    public static final String MIME_H264 = "video/avc";
    public static final String MIME_HEVC = "video/hevc";
    public static final String MIME_AV1 = "video/av01";

    /** Maximum single access unit the native bridge can hand to Java. */
    public static final int MAX_FRAME_BYTES = 8 * 1024 * 1024;

    /** Requests a fresh independent picture from the Work session. */
    public interface KeyframeRequester {
        void requestKeyframe();
    }

    /** Notified whenever the decoder starts or stops producing visible frames. */
    public interface BlankListener {
        void onBlankChanged(boolean blanked);
    }

    /** Testable hardware seam around one platform decoder instance. */
    public interface CodecSink {
        /**
         * Configures and starts the decoder for {@code mime} at {@code width x height}. The
         * first IDR access unit is supplied so Annex-B parameter sets can populate codec CSD.
         */
        void configure(@NonNull String mime, int width, int height, @NonNull Surface surface,
                       @NonNull byte[] accessUnit, int offset, int length) throws IOException;

        /** Queues one complete access unit. Returns false on any decode/queue failure. */
        boolean queueAccessUnit(@NonNull byte[] data, int offset, int length,
                                long presentationTimeUs, boolean keyFrame);

        /** Stops and releases the decoder immediately. Must be idempotent. */
        void release();
    }

    /** Creates one {@link CodecSink} for a configuration. */
    public interface CodecFactory {
        @NonNull CodecSink create();
    }

    /** One encoded access unit drained from the Rust Work session queue. */
    public static final class Frame {
        public final long window;
        public final long incarnation;
        @NonNull public final String codec;
        public final int width;
        public final int height;
        public final long timestampUs;
        public final boolean idr;
        public final long revision;
        public final int frameNumber;
        private final byte[] data;
        private final int offset;
        private final int length;

        public Frame(long window, long incarnation, @NonNull String codec, int width, int height,
                     long timestampUs, boolean idr, long revision, int frameNumber,
                     @NonNull byte[] data, int offset, int length) {
            if (codec == null) throw new IllegalArgumentException("codec");
            if (data == null) throw new IllegalArgumentException("data");
            if (offset < 0 || length < 0 || offset > data.length - length) {
                throw new IllegalArgumentException("range");
            }
            this.window = window;
            this.incarnation = incarnation;
            this.codec = codec;
            this.width = width;
            this.height = height;
            this.timestampUs = timestampUs;
            this.idr = idr;
            this.revision = revision;
            this.frameNumber = frameNumber;
            this.data = data;
            this.offset = offset;
            this.length = length;
        }

        public int length() {
            return length;
        }

        /** Returns a detached copy of the encoded bytes for offline inspection. */
        @NonNull
        public byte[] copyBytes() {
            return Arrays.copyOfRange(data, offset, offset + length);
        }

        /** Zeroes the encoded payload; called as soon as the frame is consumed or dropped. */
        public void wipe() {
            Arrays.fill(data, offset, offset + length, (byte) 0);
        }

        @Override
        public String toString() {
            return "WorkVideoDecoder.Frame{window=" + window + ",codec=" + codec
                    + ",width=" + width + ",height=" + height + ",idr=" + idr
                    + ",revision=" + revision + ",length=" + length + "}";
        }
    }

    private final CodecFactory factory;
    @Nullable private final KeyframeRequester keyframeRequester;
    @Nullable private final BlankListener blankListener;
    private final Map<Long, Surface> surfaces = new HashMap<>();

    @Nullable private CodecSink sink;
    @Nullable private String activeMime;
    private int activeWidth;
    private int activeHeight;
    private long activeSurfaceId = Long.MIN_VALUE;
    private boolean awaitingKeyframe = true;
    private boolean keyframeRequested;
    private boolean blanked = true;

    /** Uses the platform {@code MediaCodec} factory. */
    public WorkVideoDecoder(@NonNull KeyframeRequester keyframeRequester) {
        this(new MediaCodecFactory(), keyframeRequester, null);
    }

    /** Test/preview constructor with an injectable codec seam. */
    public WorkVideoDecoder(@NonNull CodecFactory factory,
                            @Nullable KeyframeRequester keyframeRequester) {
        this(factory, keyframeRequester, null);
    }

    /** Test/preview constructor with injectable codec and blanking seams. */
    public WorkVideoDecoder(@NonNull CodecFactory factory,
                            @Nullable KeyframeRequester keyframeRequester,
                            @Nullable BlankListener blankListener) {
        if (factory == null) throw new IllegalArgumentException("factory");
        this.factory = factory;
        this.keyframeRequester = keyframeRequester;
        this.blankListener = blankListener;
    }

    /** Registers or replaces the live surface for a Work surface/window id. */
    public synchronized void setSurface(long surfaceId, @NonNull Surface surface) {
        if (surface == null) throw new IllegalArgumentException("surface");
        Surface previous = surfaces.put(surfaceId, surface);
        if (previous == surface) return;
        if (activeSurfaceId == surfaceId || previous != null) {
            resetForSurfaceChangeLocked(true);
        } else if (sink == null) {
            // A fresh surface after dropped frames needs an independent picture.
            awaitingKeyframe = true;
            requestKeyframeLocked();
        }
    }

    /** Removes a surface and immediately drops the codec if it was rendering there. */
    public synchronized void removeSurface(long surfaceId) {
        Surface removed = surfaces.remove(surfaceId);
        if (removed == null) return;
        if (activeSurfaceId == surfaceId) {
            activeSurfaceId = Long.MIN_VALUE;
            resetForSurfaceChangeLocked(false);
        }
    }

    /** Drops the active codec, blanks output and requests an IDR after a surface change. */
    public synchronized void onSurfaceChanged(long surfaceId, @NonNull Surface surface) {
        if (surface == null) throw new IllegalArgumentException("surface");
        surfaces.put(surfaceId, surface);
        if (activeSurfaceId == surfaceId || sink != null) {
            resetForSurfaceChangeLocked(true);
        } else {
            awaitingKeyframe = true;
            requestKeyframeLocked();
        }
    }

    /** Decodes one access unit; drops deltas until a fresh IDR after any error or reconfig. */
    public synchronized void decode(@NonNull Frame frame) {
        if (frame == null) return;
        try {
            if (frame.length() <= 0 || frame.length() > MAX_FRAME_BYTES) return;
            String mime = mimeForCodec(frame.codec);
            if (mime == null) {
                requestKeyframeLocked();
                return;
            }
            long surfaceKey = resolveSurfaceKeyLocked(frame.window);
            if (surfaceKey == Long.MIN_VALUE) return;
            Surface surface = surfaces.get(surfaceKey);
            if (surface == null || !surface.isValid()) {
                if (activeSurfaceId == surfaceKey) {
                    activeSurfaceId = Long.MIN_VALUE;
                    resetForSurfaceChangeLocked(false);
                }
                return;
            }
            boolean needsConfig = sink == null || !mime.equals(activeMime)
                    || frame.width != activeWidth || frame.height != activeHeight
                    || surfaceKey != activeSurfaceId;
            if (needsConfig) {
                if (!frame.idr) {
                    if (sink != null) {
                        releaseCodecLocked();
                        setBlankedLocked(true);
                    }
                    awaitingKeyframe = true;
                    requestKeyframeLocked();
                    return;
                }
                releaseCodecLocked();
                CodecSink created = null;
                try {
                    created = factory.create();
                    created.configure(mime, frame.width, frame.height, surface,
                            frame.data, frame.offset, frame.length);
                    sink = created;
                    activeMime = mime;
                    activeWidth = frame.width;
                    activeHeight = frame.height;
                    activeSurfaceId = surfaceKey;
                    awaitingKeyframe = true;
                    keyframeRequested = false;
                } catch (IOException | RuntimeException failure) {
                    if (created != null) {
                        try {
                            created.release();
                        } catch (RuntimeException ignored) {
                        }
                    }
                    releaseCodecLocked();
                    activeSurfaceId = Long.MIN_VALUE;
                    awaitingKeyframe = true;
                    setBlankedLocked(true);
                    requestKeyframeLocked();
                    return;
                }
            }
            if (!frame.idr && awaitingKeyframe) {
                requestKeyframeLocked();
                return;
            }
            boolean queued;
            try {
                queued = sink.queueAccessUnit(frame.data, frame.offset, frame.length,
                        frame.timestampUs, frame.idr);
            } catch (RuntimeException failure) {
                queued = false;
            }
            if (!queued) {
                releaseCodecLocked();
                awaitingKeyframe = true;
                keyframeRequested = false;
                setBlankedLocked(true);
                requestKeyframeLocked();
                return;
            }
            awaitingKeyframe = false;
            keyframeRequested = false;
            setBlankedLocked(false);
        } finally {
            frame.wipe();
        }
    }

    /** Immediately stops/releases the codec, blanks every surface and discards pending state. */
    public synchronized void clear() {
        releaseCodecLocked();
        activeMime = null;
        activeWidth = 0;
        activeHeight = 0;
        activeSurfaceId = Long.MIN_VALUE;
        awaitingKeyframe = true;
        keyframeRequested = false;
        setBlankedLocked(true);
    }

    /** Releases the codec and forgets every registered surface. */
    public synchronized void release() {
        clear();
        surfaces.clear();
    }

    /** Forces a fresh IDR request (for example after transport loss or a decoder error). */
    public synchronized void requestKeyframe() {
        awaitingKeyframe = true;
        keyframeRequested = false;
        requestKeyframeLocked();
    }

    public synchronized boolean isBlanked() {
        return blanked;
    }

    public synchronized boolean hasCodec() {
        return sink != null;
    }

    @Nullable
    public synchronized String activeCodec() {
        return activeMime;
    }

    public synchronized int activeWidth() {
        return activeWidth;
    }

    public synchronized int activeHeight() {
        return activeHeight;
    }

    public synchronized int surfaceCount() {
        return surfaces.size();
    }

    @Nullable
    public static String mimeForCodec(@Nullable String codec) {
        if (codec == null) return null;
        String normalized = codec.trim().toLowerCase(java.util.Locale.ROOT);
        switch (normalized) {
            case "h264":
            case "avc":
            case "avc1":
            case "video/avc":
                return MIME_H264;
            case "hevc":
            case "h265":
            case "hvc1":
            case "hev1":
            case "video/hevc":
                return MIME_HEVC;
            case "av1":
            case "av01":
            case "video/av01":
                return MIME_AV1;
            default:
                return null;
        }
    }

    private long resolveSurfaceKeyLocked(long window) {
        if (surfaces.containsKey(window)) return window;
        if (surfaces.containsKey(0L)) return 0L;
        return Long.MIN_VALUE;
    }

    private void resetForSurfaceChangeLocked(boolean requestKeyframe) {
        releaseCodecLocked();
        activeMime = null;
        activeWidth = 0;
        activeHeight = 0;
        activeSurfaceId = Long.MIN_VALUE;
        awaitingKeyframe = true;
        keyframeRequested = false;
        setBlankedLocked(true);
        if (requestKeyframe) requestKeyframeLocked();
    }

    private void releaseCodecLocked() {
        CodecSink old = sink;
        sink = null;
        activeMime = null;
        activeWidth = 0;
        activeHeight = 0;
        activeSurfaceId = Long.MIN_VALUE;
        if (old != null) {
            try {
                old.release();
            } catch (RuntimeException ignored) {
                // Hardware decoders may already be dead; local state is dropped regardless.
            }
        }
    }

    private void requestKeyframeLocked() {
        if (keyframeRequested) return;
        keyframeRequested = true;
        if (keyframeRequester != null) keyframeRequester.requestKeyframe();
    }

    private void setBlankedLocked(boolean next) {
        if (blanked == next) return;
        blanked = next;
        if (blankListener != null) blankListener.onBlankChanged(blanked);
    }

    /** Platform {@code MediaCodec} decoder sink; uses a Surface output and Annex-B CSD. */
    static final class MediaCodecFactory implements CodecFactory {
        @NonNull
        @Override
        public CodecSink create() {
            return new MediaCodecSink();
        }
    }

    private static final class MediaCodecSink implements CodecSink {
        @Nullable private MediaCodec codec;
        private final MediaCodec.BufferInfo bufferInfo = new MediaCodec.BufferInfo();

        @Override
        public void configure(@NonNull String mime, int width, int height,
                              @NonNull Surface surface, @NonNull byte[] accessUnit,
                              int offset, int length) throws IOException {
            release();
            if (!surface.isValid()) throw new IOException("surface is not valid");
            MediaFormat format = MediaFormat.createVideoFormat(mime, width, height);
            addCodecSpecificData(format, mime, accessUnit, offset, length);
            MediaCodec created = MediaCodec.createDecoderByType(mime);
            try {
                created.configure(format, surface, null, 0);
                created.start();
            } catch (RuntimeException failure) {
                try {
                    created.release();
                } catch (RuntimeException ignored) {
                }
                throw new IOException("MediaCodec configure failed for " + mime, failure);
            }
            codec = created;
        }

        @Override
        public boolean queueAccessUnit(@NonNull byte[] data, int offset, int length,
                                       long presentationTimeUs, boolean keyFrame) {
            MediaCodec active = codec;
            if (active == null) return false;
            int inputIndex = -1;
            for (int attempt = 0; attempt < 3 && inputIndex < 0; attempt++) {
                try {
                    inputIndex = active.dequeueInputBuffer(attempt == 0 ? 0 : 2_000);
                } catch (RuntimeException failure) {
                    return false;
                }
            }
            if (inputIndex < 0) return false;
            try {
                ByteBuffer input = active.getInputBuffer(inputIndex);
                if (input == null) return false;
                input.clear();
                if (length > input.capacity()) return false;
                input.put(data, offset, length);
                int flags = keyFrame ? MediaCodec.BUFFER_FLAG_KEY_FRAME : 0;
                active.queueInputBuffer(inputIndex, 0, length, presentationTimeUs, flags);
            } catch (RuntimeException failure) {
                return false;
            }
            for (int i = 0; i < 16; i++) {
                int outputIndex;
                try {
                    outputIndex = active.dequeueOutputBuffer(bufferInfo, 0);
                } catch (RuntimeException failure) {
                    return false;
                }
                if (outputIndex >= 0) {
                    try {
                        active.releaseOutputBuffer(outputIndex, true);
                    } catch (RuntimeException failure) {
                        return false;
                    }
                    continue;
                }
                if (outputIndex == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED
                        || outputIndex == MediaCodec.INFO_OUTPUT_BUFFERS_CHANGED) {
                    continue;
                }
                break;
            }
            return true;
        }

        @Override
        public void release() {
            MediaCodec active = codec;
            codec = null;
            if (active == null) return;
            try {
                active.stop();
            } catch (RuntimeException ignored) {
            }
            try {
                active.release();
            } catch (RuntimeException ignored) {
            }
        }

        private static void addCodecSpecificData(@NonNull MediaFormat format, @NonNull String mime,
                                                 @NonNull byte[] data, int offset, int length) {
            if (MIME_H264.equals(mime)) {
                byte[] sps = null;
                byte[] pps = null;
                for (byte[] unit : annexBUnits(data, offset, length)) {
                    int header = nalHeaderOffset(unit);
                    if (header < 0 || header >= unit.length) continue;
                    int type = unit[header] & 0x1F;
                    if (type == 7) sps = unit;
                    else if (type == 8) pps = unit;
                }
                if (sps != null) format.setByteBuffer("csd-0", ByteBuffer.wrap(sps));
                if (pps != null) format.setByteBuffer("csd-1", ByteBuffer.wrap(pps));
            } else if (MIME_HEVC.equals(mime)) {
                ByteArrayOutputStream combined = new ByteArrayOutputStream();
                for (byte[] unit : annexBUnits(data, offset, length)) {
                    int header = nalHeaderOffset(unit);
                    if (header < 0 || header >= unit.length) continue;
                    int type = (unit[header] & 0xFF) >> 1;
                    if (type == 32 || type == 33 || type == 34) {
                        combined.write(unit, 0, unit.length);
                    }
                }
                if (combined.size() > 0) {
                    format.setByteBuffer("csd-0", ByteBuffer.wrap(combined.toByteArray()));
                }
            }
        }

        private static List<byte[]> annexBUnits(byte[] data, int offset, int length) {
            List<byte[]> units = new ArrayList<>();
            int end = offset + length;
            int start = -1;
            int i = offset;
            while (i + 2 < end) {
                boolean three = data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1;
                boolean four = i + 3 < end && data[i] == 0 && data[i + 1] == 0
                        && data[i + 2] == 0 && data[i + 3] == 1;
                if (three || four) {
                    int startCode = four ? 4 : 3;
                    if (start >= 0 && i > start) {
                        units.add(Arrays.copyOfRange(data, start, i));
                    }
                    start = i;
                    i += startCode;
                } else {
                    i++;
                }
            }
            if (start >= 0 && start < end) {
                units.add(Arrays.copyOfRange(data, start, end));
            }
            return units;
        }

        private static int nalHeaderOffset(byte[] unit) {
            if (unit.length >= 4 && unit[0] == 0 && unit[1] == 0 && unit[2] == 0
                    && unit[3] == 1) {
                return 4;
            }
            if (unit.length >= 3 && unit[0] == 0 && unit[1] == 0 && unit[2] == 1) {
                return 3;
            }
            return -1;
        }
    }
}
