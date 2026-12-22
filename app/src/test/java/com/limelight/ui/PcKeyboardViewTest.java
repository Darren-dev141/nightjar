package com.limelight.ui;

import android.app.Activity;
import android.app.Application;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;

import com.limelight.R;
import com.limelight.binding.input.keyboard.PcKeyboardController;
import com.limelight.binding.input.keyboard.PcKeyboardEngine;
import com.limelight.binding.input.keyboard.PcKeyboardLayout;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

import static org.junit.Assert.*;

/** {@link PcKeyboardView} lets go of the keys it holds when its touches are cancelled or its window goes. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class PcKeyboardViewTest {
    @Test
    public void pcKeyboardViewReleasesAllTouchesOnCancelAndWindowDetach() {
        try (ActivityController<Activity> activity = Robolectric.buildActivity(Activity.class).setup()) {
            activity.get().setTheme(R.style.AppTheme);
            int[] downs = {0};
            int[] ups = {0};
            PcKeyboardEngine.Output out = (vk, down, modifiers) -> {
                if (down) downs[0]++;
                else ups[0]++;
            };
            PcKeyboardController pcController = new PcKeyboardController(
                    PcKeyboardLayout.byId(PcKeyboardLayout.US), out, new PcKeyboardController.Host() {
                @Override public void close() { }
                @Override public void changed() { }
            });
            PcKeyboardView view = new PcKeyboardView(activity.get(), pcController);
            FrameLayout root = new FrameLayout(activity.get());
            root.addView(view, new FrameLayout.LayoutParams(900, 400));
            activity.get().setContentView(root);
            view.measure(
                    View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY));
            view.layout(0, 0, 900, 400);

            MotionEvent down1 = MotionEvent.obtain(0, 10, MotionEvent.ACTION_DOWN, 25f, 25f, 0);
            view.onTouchEvent(down1);
            down1.recycle();
            assertEquals(1, downs[0]);
            assertEquals(0, ups[0]);

            MotionEvent cancel = MotionEvent.obtain(0, 20, MotionEvent.ACTION_CANCEL, 25f, 25f, 0);
            view.onTouchEvent(cancel);
            cancel.recycle();
            assertEquals("ACTION_CANCEL must release held touches", 1, ups[0]);

            MotionEvent down2 = MotionEvent.obtain(30, 30, MotionEvent.ACTION_DOWN, 25f, 25f, 0);
            view.onTouchEvent(down2);
            down2.recycle();
            assertEquals(2, downs[0]);

            root.removeView(view);
            assertEquals("detaching PcKeyboardView must release held touches", 2, ups[0]);
        }
    }
}
