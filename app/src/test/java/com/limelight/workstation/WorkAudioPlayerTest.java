/** Offline tests for Work AudioTrack playback grants and immediate teardown ordering. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import androidx.annotation.NonNull;

import org.junit.Test;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Verifies playback gating, low-latency writes and pause/flush/release on revocation. */
public class WorkAudioPlayerTest {
    private static final class FakeSink implements WorkAudioPlayer.AudioSink {
        final List<String> events = new ArrayList<>();
        final List<short[]> writes = new ArrayList<>();
        boolean writeFails;
        boolean startFails;

        @Override
        public void start() {
            events.add("start");
            if (startFails) throw new IllegalStateException("no audio device");
        }

        @Override
        public void write(@NonNull short[] samples, int offset, int count) {
            events.add("write:" + count);
            if (writeFails) throw new IllegalStateException("write failed");
            writes.add(Arrays.copyOfRange(samples, offset, offset + count));
        }

        @Override
        public void pauseAndFlush() {
            events.add("pause+flush");
        }

        @Override
        public void release() {
            events.add("release");
        }
    }

    private static final class FakeFactory implements WorkAudioPlayer.SinkFactory {
        final List<FakeSink> sinks = new ArrayList<>();
        boolean startFails;
        boolean writeFails;

        @NonNull
        @Override
        public WorkAudioPlayer.AudioSink create() {
            FakeSink sink = new FakeSink();
            sink.startFails = startFails;
            sink.writeFails = writeFails;
            sinks.add(sink);
            return sink;
        }
    }

    @Test
    public void disabledPlayerIgnoresBlocksAndOnlyStartsOnGrantedPlayback() {
        FakeFactory factory = new FakeFactory();
        WorkAudioPlayer player = new WorkAudioPlayer(factory);
        player.playBlock(new short[]{1, 2});
        assertTrue(factory.sinks.isEmpty());
        assertFalse(player.isPlaying());
        assertFalse(player.isEnabled());

        player.setPlaybackEnabled(true);
        assertTrue(player.isEnabled());
        assertFalse("Lazy start until first block arrives", player.isPlaying());
        player.playBlock(new short[]{10, 20, 30, 40});
        assertEquals(1, factory.sinks.size());
        FakeSink sink = factory.sinks.get(0);
        assertEquals(Arrays.asList("start", "write:4"), sink.events);
        assertEquals(4, sink.writes.get(0).length);
        assertTrue(player.isPlaying());
    }

    @Test
    public void revokingGrantPausesFlushesThenReleasesImmediatelyAndIgnoresLaterBlocks() {
        FakeFactory factory = new FakeFactory();
        WorkAudioPlayer player = new WorkAudioPlayer(factory);
        player.setPlaybackEnabled(true);
        player.playBlock(new short[]{1, 2});
        FakeSink sink = factory.sinks.get(0);

        player.setPlaybackEnabled(false);
        assertEquals(Arrays.asList("start", "write:2", "pause+flush", "release"), sink.events);
        assertFalse(player.isPlaying());
        assertFalse(player.isEnabled());

        player.playBlock(new short[]{3, 4});
        assertEquals(1, factory.sinks.size());
        assertEquals(1, sink.writes.size());
    }

    @Test
    public void clearAndReleaseAlsoCallPauseFlushAndRelease() {
        FakeFactory factory = new FakeFactory();
        WorkAudioPlayer player = new WorkAudioPlayer(factory);
        player.setPlaybackEnabled(true);
        player.playBlock(new short[]{5, 6});
        FakeSink sink = factory.sinks.get(0);
        player.clear();
        assertEquals(Arrays.asList("start", "write:2", "pause+flush", "release"), sink.events);
        assertFalse(player.isEnabled());
        assertFalse(player.isPlaying());
        player.clear();
        assertEquals("Idempotent clear never double-releases", 4, sink.events.size());

        player.setPlaybackEnabled(true);
        player.playBlock(new short[]{7, 8});
        assertEquals(2, factory.sinks.size());
        FakeSink second = factory.sinks.get(1);
        player.release();
        assertEquals(Arrays.asList("start", "write:2", "pause+flush", "release"), second.events);
    }

    @Test
    public void writeAndStartFailuresReleaseTheBrokenSinkWithoutCrashing() {
        FakeFactory factory = new FakeFactory();
        factory.writeFails = true;
        WorkAudioPlayer player = new WorkAudioPlayer(factory);
        player.setPlaybackEnabled(true);
        player.playBlock(new short[]{1, 2});
        FakeSink first = factory.sinks.get(0);
        assertEquals(Arrays.asList("start", "write:2", "pause+flush", "release"), first.events);
        assertFalse(player.isPlaying());
        assertTrue(player.isEnabled());

        // Next block creates a fresh sink and succeeds once writes work again.
        factory.writeFails = false;
        player.playBlock(new short[]{3, 4});
        assertEquals(2, factory.sinks.size());
        assertEquals(Arrays.asList("start", "write:2"), factory.sinks.get(1).events);

        factory.startFails = true;
        WorkAudioPlayer failingStart = new WorkAudioPlayer(factory);
        failingStart.setPlaybackEnabled(true);
        failingStart.playBlock(new short[]{5, 6});
        FakeSink failed = factory.sinks.get(factory.sinks.size() - 1);
        assertEquals(Arrays.asList("start", "pause+flush", "release"), failed.events);
        assertFalse(failingStart.isPlaying());
    }
}
