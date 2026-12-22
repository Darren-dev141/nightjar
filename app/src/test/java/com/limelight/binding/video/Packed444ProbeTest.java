package com.limelight.binding.video;

import org.junit.Test;

import java.io.ByteArrayOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;

import static org.junit.Assert.*;

/**
 * The clips full chroma is checked with (nightjar#325). At 128x128 they were below the 144x144 an NVIDIA HEVC decoder
 * takes at least, so the check failed on a decoder that can do it.
 */
public class Packed444ProbeTest {
    private static final Path CLIPS = Path.of("src/main/assets/packed444");
    private static final Path DESKTOP_CLIPS = Path.of("../protocol/desktop-media/src/stream/packed444");
    private static final int NVIDIA_HEVC_MINIMUM = 144;

    @Test public void theHevcClipsAreLargeEnoughForNvidiasDecoder() throws Exception {
        for (String name : new String[] {"hevc-8.bin", "hevc-10.bin"}) {
            Sps sps = new Sps(Files.readAllBytes(CLIPS.resolve(name)));
            assertTrue(name + " is " + sps.width + "x" + sps.height,
                    sps.width >= NVIDIA_HEVC_MINIMUM && sps.height >= NVIDIA_HEVC_MINIMUM);
            assertEquals(name, Packed444.PROBE_SIZE, sps.width);
            assertEquals(name, Packed444.PROBE_SIZE, sps.height);
            // Level 8.5 (255) stands for "no limits", which a hardware decoder may refuse.
            assertTrue(name + " has level " + sps.level, sps.level > 0 && sps.level <= 63);
        }
    }

    /** The desktop's tests decode these files and compare every sample with the pattern the shader expects. */
    @Test public void theClipsAreTheOnesTheDesktopChecks() throws Exception {
        for (String name : new String[] {"hevc-8.bin", "hevc-10.bin", "av1-8.bin", "av1-10.bin"}) {
            assertArrayEquals(name, Files.readAllBytes(DESKTOP_CLIPS.resolve(name)), Files.readAllBytes(CLIPS.resolve(name)));
        }
        String shader = Files.readString(Path.of("src/main/assets/shaders/packed444_probe.frag"));
        assertTrue(shader.contains("pixel / " + Packed444.PROBE_SIZE + ".0;"));
        String desktop = Files.readString(DESKTOP_CLIPS.resolveSibling("packed444.rs"));
        assertTrue(desktop.contains("const FIXTURE_WIDTH: u32 = " + Packed444.PROBE_SIZE + ";"));
        assertTrue(desktop.contains("const FIXTURE_HEIGHT: u32 = " + Packed444.PROBE_SIZE + ";"));
    }

    /** The start of an HEVC sequence parameter set with one temporal layer. */
    private static final class Sps {
        final int level, width, height;
        private final byte[] data;
        private int bit;

        Sps(byte[] clip) {
            data = unescaped(clip);
            level = data[14] & 0xFF;
            bit = 15 * 8;
            exp(); // sps_seq_parameter_set_id
            assertEquals("4:2:0", 1, exp());
            width = exp();
            height = exp();
        }

        /** The set with its two header bytes, without start code and emulation prevention. */
        private static byte[] unescaped(byte[] clip) {
            for (int i = 0; i + 4 < clip.length; i++) {
                if (clip[i] != 0 || clip[i + 1] != 0 || clip[i + 2] != 1 || ((clip[i + 3] >> 1) & 0x3F) != 33) continue;
                ByteArrayOutputStream out = new ByteArrayOutputStream();
                int zeros = 0;
                for (int at = i + 3; at < clip.length; at++) {
                    if (zeros >= 2 && clip[at] == 3) {
                        zeros = 0;
                        continue;
                    }
                    if (zeros >= 2 && clip[at] == 1) break;
                    zeros = clip[at] == 0 ? zeros + 1 : 0;
                    out.write(clip[at]);
                }
                return out.toByteArray();
            }
            throw new AssertionError("no sequence parameter set");
        }

        private int next() {
            int value = (data[bit / 8] >> (7 - bit % 8)) & 1;
            bit++;
            return value;
        }

        private int exp() {
            int zeros = 0;
            while (next() == 0) zeros++;
            int value = 1;
            for (int i = 0; i < zeros; i++) value = value * 2 + next();
            return value - 1;
        }
    }
}
