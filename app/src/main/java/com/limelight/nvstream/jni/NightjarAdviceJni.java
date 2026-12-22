/**
 * Pure-JDK JNI declarations for the stream tips' shared book and meter, {@code nightjar_policy::advice}
 * ({@code protocol/android/src/advice.rs}). Imports only {@code java.*} so Robolectric loads it without
 * Android shadow acquisition. Loads {@code nightjar_core} via {@link NightjarJni#ensureLibraryLoaded()}.
 */
package com.limelight.nvstream.jni;

public final class NightjarAdviceJni {
    static {
        NightjarJni.ensureLibraryLoaded();
    }

    private NightjarAdviceJni() {
    }

    /** One call on the book: JSON in, JSON out (see {@code com.limelight.tips.TipCalls}). */
    public static native String adviceCall(String request);

    /** A short stable mark for a JSON list of texts, so the book holds no names or addresses. */
    public static native String adviceMark(String parts);

    public static native long meterCreate();
    public static native void meterDestroy(long handle);
    /** One second of a stream, as JSON. */
    public static native void meterTick(long handle, String tick);
    /** The stream's record as JSON, or null when it was too short. The meter starts over. */
    public static native String meterFinish(long handle);
}
