/** How much further a faster turn of the device aims, for one modern Look zone's gyro. */
package com.limelight.binding.input.pad;

/**
 * In the order the editor shows them. Every curve leaves the slowest turn as it is and rises evenly up to
 * {@link #FULL_SPEED}, so nothing jumps where it starts and a small correction stays as precise as without one.
 */
enum PadGyroCurve {
    /** The same for every speed, and what a layout has until the player picks another. */
    LINEAR('0', 0f),
    GENTLE('2', 0.5f),
    /** What the switch this choice replaced did when it was on. */
    MEDIUM('1', 1f),
    STRONG('3', 2f);

    /** Radians per second (about 115 degrees) from which a turn gains no more. */
    static final float FULL_SPEED = 2f;

    /** Saved in a layout. 0 and 1 are the old switch's off and on, so the rest follow in the order they came. */
    final char code;
    private final float rise;

    PadGyroCurve(char code, float rise) {
        this.code = code;
        this.rise = rise;
    }

    /** The factor on a turn of this many radians per second. */
    float gain(float speed) {
        return 1 + rise * Math.min(speed, FULL_SPEED) / FULL_SPEED;
    }

    /** The curve a layout names, or null for a value this version does not know. */
    static PadGyroCurve of(String code) {
        for (PadGyroCurve curve : values()) {
            if (code.length() == 1 && code.charAt(0) == curve.code) return curve;
        }
        return null;
    }
}
