package com.limelight.binding.video;

import com.limelight.nvstream.jni.MoonBridge;

/**
 * The magnifier's way to whichever presenter shows the stream (docs/designs/38-magnifier.md): keeps the
 * lens the player has open and gives it to each new presenter, and says whether the one in use can draw it.
 */
public final class StreamMagnifier {
    /** Whether the stream's pictures can be drawn a second time, and if not, why. */
    public enum Support {
        AVAILABLE,
        /** No presenter yet: the stream is still starting or being set up again. */
        STARTING,
        /** The decoder draws into the screen's surface itself, and no texture ever holds the picture. */
        DIRECT,
        /** The screen reads the image while it is drawn, so a second draw would tear. */
        FRONT_BUFFER
    }

    /**
     * Told, on the thread that changed the presenter, that nothing draws the open lens now. A decoder set up again
     * takes its presenter down first and builds the next one after, so {@link #support()} decides a moment later.
     */
    public interface LostListener {
        void onMagnifierLost();
    }

    private final MediaCodecDecoderRenderer r;
    private final Object lock = new Object();
    private MagnifierLens lens = MagnifierLens.CLOSED;
    private volatile LostListener lostListener;

    StreamMagnifier(MediaCodecDecoderRenderer renderer) {
        this.r = renderer;
    }

    public void setLostListener(LostListener listener) {
        lostListener = listener;
    }

    public Support support() {
        boolean pyroWave = (r.videoFormat & MoonBridge.VIDEO_FORMAT_MASK_PYROWAVE) != 0;
        VulkanRendererBridge vulkan = r.vulkanRenderer;
        PyroWaveDecoderRenderer pyro = pyroWave ? r.pyroWaveRenderer : null;
        boolean frontBuffer = vulkan != null ? vulkan.isFrontBufferActive() : pyro != null && pyro.isFrontBufferActive();
        return support(r.videoFormat != 0 && !r.stopping, vulkan != null || pyro != null || r.upscaler != null,
                r.wantVulkan, frontBuffer);
    }

    /**
     * @param set       the stream's format is known
     * @param presenter a renderer of Nightjar's own shows the pictures
     * @param coming    one was chosen and is not there yet
     */
    static Support support(boolean set, boolean presenter, boolean coming, boolean frontBuffer) {
        if (!set) return Support.STARTING;
        if (!presenter) return coming ? Support.STARTING : Support.DIRECT;
        return frontBuffer ? Support.FRONT_BUFFER : Support.AVAILABLE;
    }

    /** Shows {@code lens} from the next picture on, or no lens with {@link MagnifierLens#CLOSED}. */
    public void set(MagnifierLens lens) {
        synchronized (lock) {
            this.lens = lens;
            apply();
        }
    }

    /** A new presenter shows the stream: an open lens goes to it, and a closed one costs it nothing. */
    void onPresenterReady() {
        synchronized (lock) {
            if (lens.open()) apply();
        }
    }

    /** The decoder draws into the screen's surface itself from now on. */
    void onPresenterHandedBackToDirect() {
        synchronized (lock) {
            if (!lens.open()) return;
        }
        LostListener listener = lostListener;
        if (listener != null && !r.stopping) listener.onMagnifierLost();
    }

    private void apply() {
        VulkanRendererBridge vulkan = r.vulkanRenderer;
        GlesUpscaler gles = r.upscaler;
        if (vulkan != null) vulkan.setLens(lens);
        else if ((r.videoFormat & MoonBridge.VIDEO_FORMAT_MASK_PYROWAVE) != 0) {
            if (r.pyroWaveRenderer != null) r.pyroWaveRenderer.setLens(lens);
        } else if (gles != null) gles.setLens(lens);
    }
}
