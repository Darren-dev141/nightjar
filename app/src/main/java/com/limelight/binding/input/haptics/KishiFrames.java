package com.limelight.binding.input.haptics;

/**
 * The vibration frames of Razer's "Razer HD Haptics Specifications" USB interface, as output report 2.
 *
 * <p>Twenty bytes: {@code 02}, the length of what follows, {@code 00 01}, the command {@code 0E} and a frame of 117 bits,
 * highest bit first. The frame is its own duration in ms (7 bits), then for the left and the right grip a 1, four pairs of
 * strength (6 bits) and frequency (7 bits), and two zeros: no second band, no short hits. The controller answers every
 * frame it takes with input report 1 and the same command.
 *
 * <p>Written for Nightjar from what others found out and published, no code was copied: the bytes and the answer come from
 * {@code Mokomis/rumblebridge} (MIT, Kishi V3 Pro), and that a Kishi Ultra wants these 20 bytes and drops a report filled up
 * to 64 from {@code peterHPY} in {@code AlkaidLab/moonlight-harmony} issue 181. NOTICE names both.
 */
final class KishiFrames {
    static final int REPORT_BYTES = 20;
    static final int MAX_STRENGTH = 63;
    static final int PAIRS = 4;
    private static final int HEADER_BYTES = 5;
    private static final byte OUTPUT_REPORT = 0x02;
    private static final byte INPUT_REPORT = 0x01;
    private static final byte COMMAND_FRAME = 0x0E;

    private KishiFrames() {}

    /** Both grips for {@code durationMs} (1 to 127), strengths 0 to 63, at frequency number {@code frequency} (0 to 127). */
    static byte[] report(int durationMs, int left, int right, int frequency) {
        return report(durationMs, new int[]{left, left, left, left}, frequency, new int[]{right, right, right, right}, frequency);
    }

    /** As above, with each grip's frequency and its strength in each quarter of the duration. */
    static byte[] report(int durationMs, int[] left, int leftFrequency, int[] right, int rightFrequency) {
        byte[] report = new byte[REPORT_BYTES];
        report[0] = OUTPUT_REPORT;
        report[1] = REPORT_BYTES - 1;
        report[3] = 1;
        report[4] = COMMAND_FRAME;
        int bit = put(report, HEADER_BYTES * 8, durationMs, 7);
        bit = grip(report, bit, left, leftFrequency);
        grip(report, bit, right, rightFrequency);
        return report;
    }

    /** Whether the controller's first {@code length} bytes are its answer to a frame. */
    static boolean isAnswer(byte[] input, int length) {
        return length >= HEADER_BYTES && input[0] == INPUT_REPORT && input[4] == COMMAND_FRAME;
    }

    private static int grip(byte[] out, int bit, int[] strength, int frequency) {
        bit = put(out, bit, 1, 1);
        for (int i = 0; i < PAIRS; i++) {
            bit = put(out, bit, strength[i], 6);
            bit = put(out, bit, frequency, 7);
        }
        return put(out, bit, 0, 2);
    }

    private static int put(byte[] out, int bit, int value, int count) {
        for (int i = count - 1; i >= 0; i--, bit++) {
            if ((value >> i & 1) != 0) {
                out[bit / 8] |= (byte) (1 << (7 - bit % 8));
            }
        }
        return bit;
    }
}
