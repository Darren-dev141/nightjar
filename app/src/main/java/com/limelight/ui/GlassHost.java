package com.limelight.ui;

import android.content.Context;
import android.util.AttributeSet;
import android.widget.FrameLayout;

/**
 * The root of a screen that lays out edge to edge. Its first child is the content, which the later children stand over. It tells the
 * screen the window's safe area.
 */
public class GlassHost extends FrameLayout {
    public GlassHost(Context context) {
        this(context, null);
    }

    public GlassHost(Context context, AttributeSet attrs) {
        super(context, attrs);
        setClipChildren(false);
    }

    /** Told the window's safe area: a screen lays out edge to edge and keeps its controls and text inside it. */
    public interface SafeAreaListener {
        void onSafeArea(int left, int top, int right, int bottom);
    }

    private SafeAreaListener safeAreaListener;
    private final int[] safeArea = new int[4];

    public void setSafeAreaListener(SafeAreaListener listener) {
        safeAreaListener = listener;
        listener.onSafeArea(safeArea[0], safeArea[1], safeArea[2], safeArea[3]);
    }

    void setSafeArea(int left, int top, int right, int bottom) {
        safeArea[0] = left;
        safeArea[1] = top;
        safeArea[2] = right;
        safeArea[3] = bottom;
        if (safeAreaListener != null) safeAreaListener.onSafeArea(left, top, right, bottom);
    }
}
