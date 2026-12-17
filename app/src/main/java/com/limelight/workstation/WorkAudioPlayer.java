/** Low-latency AudioTrack playback of drained Workstation playback blocks. */
package com.limelight.workstation;

import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioTrack;
import android.os.Build;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Plays authenticated 5 ms stereo 48 kHz Workstation playback blocks through a low-latency
 * {@link AudioTrack}. Playback is only active while the session's playback grant is live:
 * revoking the grant, detaching, handing off, losing the session or pausing immediately calls
 * {@code pause()}, {@code flush()} and {@code release()} on the underlying track and drops all
 * local references to queued samples.
 *
 * <p>{@link AudioSink} and {@link SinkFactory} provide a deterministic seam for JVM tests.
 */
public final class WorkAudioPlayer {
    public static final int SAMPLE_RATE_HZ = 48_000;
    public static final int CHANNEL_COUNT = 2;
    public static final int MAX_BLOCK_SAMPLES = 480;
    private static final int MIN_BUFFER_BLOCKS = 4;

    /** Testable audio output seam. All calls are made under the player's lock. */
    public interface AudioSink {
        /** Creates/prepares and starts the output stream. */
        void start();

        /** Writes interleaved 16-bit stereo PCM samples. Throws on a hard write failure. */
        void write(@NonNull short[] samples, int offset, int count);

        /** Immediately pauses and flushes buffered audio without releasing the stream. */
        void pauseAndFlush();

        /** Releases the output stream. Must be idempotent. */
        void release();
    }

    /** Creates one {@link AudioSink}. */
    public interface SinkFactory {
        @NonNull
        AudioSink create();
    }

    private final SinkFactory factory;
    @Nullable private AudioSink sink;
    private boolean enabled;

    /** Uses the platform low-latency {@link AudioTrack} sink. */
    public WorkAudioPlayer() {
        this(new AudioTrackFactory());
    }

    /** Test/preview constructor with an injectable sink factory. */
    public WorkAudioPlayer(@NonNull SinkFactory factory) {
        if (factory == null) throw new IllegalArgumentException("factory");
        this.factory = factory;
    }

    /** Enables playback or immediately pauses, flushes and releases the track when revoked. */
    public synchronized void setPlaybackEnabled(boolean enabled) {
        if (this.enabled == enabled) return;
        this.enabled = enabled;
        if (!enabled) stopLocked();
    }

    /** Immediately stops, flushes and releases playback and clears the local grant. */
    public synchronized void clear() {
        enabled = false;
        stopLocked();
    }

    /** Alias for {@link #clear()} used on detach, handoff, revocation or isolation loss. */
    public synchronized void release() {
        clear();
    }

    /** Plays one drained PCM block when playback is granted; ignores it otherwise. */
    public synchronized void playBlock(@Nullable short[] samples, int offset, int count) {
        if (samples == null || count <= 0 || offset < 0 || offset > samples.length - count) return;
        if (!enabled) return;
        if (sink == null) {
            AudioSink created = factory.create();
            try {
                created.start();
            } catch (RuntimeException failure) {
                try {
                    created.pauseAndFlush();
                } catch (RuntimeException ignored) {
                }
                try {
                    created.release();
                } catch (RuntimeException ignored) {
                }
                return;
            }
            sink = created;
        }
        try {
            sink.write(samples, offset, count);
        } catch (RuntimeException failure) {
            stopLocked();
        }
    }

    /** Plays one drained block spanning the whole array. */
    public synchronized void playBlock(@Nullable short[] samples) {
        if (samples == null) return;
        playBlock(samples, 0, samples.length);
    }

    public synchronized boolean isEnabled() {
        return enabled;
    }

    public synchronized boolean isPlaying() {
        return sink != null;
    }

    private void stopLocked() {
        AudioSink old = sink;
        sink = null;
        if (old == null) return;
        try {
            old.pauseAndFlush();
        } catch (RuntimeException ignored) {
        }
        try {
            old.release();
        } catch (RuntimeException ignored) {
        }
    }

    /** Platform low-latency AudioTrack sink. */
    static final class AudioTrackFactory implements SinkFactory {
        @NonNull
        @Override
        public AudioSink create() {
            return new AudioTrackSink();
        }
    }

    private static final class AudioTrackSink implements AudioSink {
        @Nullable private AudioTrack track;

        @Override
        public void start() {
            if (track != null && track.getState() == AudioTrack.STATE_INITIALIZED) {
                if (track.getPlayState() != AudioTrack.PLAYSTATE_PLAYING) track.play();
                return;
            }
            release();
            int frameBytes = MAX_BLOCK_SAMPLES * 2 * 2;
            int minBuffer = AudioTrack.getMinBufferSize(SAMPLE_RATE_HZ,
                    AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT);
            if (minBuffer <= 0) minBuffer = frameBytes * MIN_BUFFER_BLOCKS;
            int bufferBytes = Math.max(minBuffer, frameBytes * MIN_BUFFER_BLOCKS);
            AudioFormat format = new AudioFormat.Builder()
                    .setSampleRate(SAMPLE_RATE_HZ)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                    .build();
            AudioAttributes attributes = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build();
            AudioTrack.Builder builder = new AudioTrack.Builder()
                    .setAudioAttributes(attributes)
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(bufferBytes)
                    .setTransferMode(AudioTrack.MODE_STREAM);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                builder.setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY);
            }
            AudioTrack created = builder.build();
            if (created.getState() != AudioTrack.STATE_INITIALIZED) {
                try {
                    created.release();
                } catch (RuntimeException ignored) {
                }
                throw new IllegalStateException("AudioTrack could not be initialized");
            }
            created.play();
            track = created;
        }

        @Override
        public void write(@NonNull short[] samples, int offset, int count) {
            AudioTrack active = track;
            if (active == null) throw new IllegalStateException("AudioTrack is not started");
            int written = active.write(samples, offset, count, AudioTrack.WRITE_NON_BLOCKING);
            if (written < 0) {
                throw new IllegalStateException("AudioTrack write failed: " + written);
            }
        }

        @Override
        public void pauseAndFlush() {
            AudioTrack active = track;
            if (active == null) return;
            try {
                if (active.getPlayState() != AudioTrack.PLAYSTATE_STOPPED) active.pause();
                active.flush();
            } catch (RuntimeException ignored) {
            }
        }

        @Override
        public void release() {
            AudioTrack active = track;
            track = null;
            if (active == null) return;
            try {
                active.release();
            } catch (RuntimeException ignored) {
            }
        }
    }
}
