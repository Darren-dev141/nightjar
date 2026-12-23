package com.limelight.binding.input.haptics;

import java.util.function.Consumer;

/** An output-only waveform sink on a USB interface of its own, which {@link UsbWaveformCompanion} opens, watches and closes. */
public interface UsbWaveformSink extends WaveformHapticsSink {
    /** Called when the test pulse starts or finishes. */
    void setOnTestStateChanged(Consumer<Boolean> listener);

    /** Called when the output fails for good while running. */
    void setOnFailure(Runnable listener);

    /** Ends the output and gives the interface back, without waiting for either. */
    void stopAsync();

    /** Waits until {@link #stopAsync} is through, and says whether it is. */
    boolean awaitShutdown(long timeoutMs);
}
