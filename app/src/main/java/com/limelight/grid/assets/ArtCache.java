package com.limelight.grid.assets;

import android.graphics.Bitmap;
import android.util.LruCache;

import java.lang.ref.ReferenceQueue;
import java.lang.ref.WeakReference;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Decoded artwork up to a number of bytes that {@link ArtMemory} chooses for this device. A picture that had to leave is still
 * found while a view shows it, so a screen that binds its cards again after memory was released neither decodes nor
 * fades in what it has on it already. Nothing else keeps it: since Android 8 a bitmap's pixels are outside the Java heap, and
 * softly held ones would stay until the app is killed.
 */
public final class ArtCache extends LruCache<String, Bitmap> {
    private static final class Shown extends WeakReference<Bitmap> {
        final String key;

        Shown(String key, Bitmap art, ReferenceQueue<Bitmap> gone) {
            super(art, gone);
            this.key = key;
        }
    }

    private final ConcurrentHashMap<String, Shown> shown = new ConcurrentHashMap<>();
    private final ReferenceQueue<Bitmap> gone = new ReferenceQueue<>();

    public ArtCache(ArtMemory.Kind kind) {
        super(ArtMemory.bytesFor(kind));
        ArtMemory.add(kind, this);
    }

    @Override
    protected int sizeOf(String key, Bitmap art) {
        return Math.max(1, art.getAllocationByteCount());
    }

    @Override
    protected void entryRemoved(boolean evicted, String key, Bitmap old, Bitmap next) {
        forgetGone();
        if (evicted) shown.put(key, new Shown(key, old, gone));
        else shown.remove(key);
    }

    /** The decoded picture, or null when it has to be decoded again. Call this and not {@link #get}. */
    public Bitmap find(String key) {
        Bitmap art = get(key);
        if (art == null) {
            Shown held = shown.get(key);
            art = held == null ? null : held.get();
            if (art != null) {
                shown.remove(key, held);
                if (!art.isRecycled()) put(key, art);
            }
        }
        return art == null || art.isRecycled() ? null : art;
    }

    /** Lets go of everything down to {@code bytes}; what a view shows is still found. */
    void release(int bytes) {
        if (bytes <= 0) evictAll();
        else trimToSize(bytes);
    }

    /** Forgets every picture, also those on the screen: for a cache that is started over. */
    public void clear() {
        evictAll();
        shown.clear();
    }

    private void forgetGone() {
        for (Object art = gone.poll(); art != null; art = gone.poll()) {
            shown.remove(((Shown) art).key, art);
        }
    }
}
