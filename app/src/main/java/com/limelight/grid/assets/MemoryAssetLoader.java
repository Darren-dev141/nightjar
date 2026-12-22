package com.limelight.grid.assets;

import android.graphics.Bitmap;

/**
 * The library's decoded covers, shared by every screen ({@link ArtCache}): a page opens on the cover the one before it decoded.
 */
public class MemoryAssetLoader {
    private static final ArtCache COVERS = new ArtCache(ArtMemory.Kind.COVERS);

    private static String constructKey(CachedAppAssetLoader.LoaderTuple tuple) {
        return tuple.computer.uuid+"-"+tuple.cacheKey;
    }

    public ScaledBitmap loadBitmapFromCache(CachedAppAssetLoader.LoaderTuple tuple) {
        // No log here: this runs for every card on every key repeat.
        Bitmap art = COVERS.find(constructKey(tuple));
        return art == null ? null : new ScaledBitmap(art.getWidth(), art.getHeight(), art);
    }

    public void populateCache(CachedAppAssetLoader.LoaderTuple tuple, ScaledBitmap bitmap) {
        COVERS.put(constructKey(tuple), bitmap.bitmap);
    }

    public void clearCache() {
        COVERS.clear();
    }
}
