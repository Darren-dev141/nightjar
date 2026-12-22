package com.limelight.preferences;

import android.app.Application;
import android.preference.PreferenceManager;
import android.view.View;
import android.widget.ListView;
import android.widget.TextView;

import com.google.android.material.button.MaterialButton;
import com.limelight.R;
import com.limelight.binding.input.StartRadialWheelState;
import com.limelight.binding.input.WheelSlots;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

/** The page for the wheel's places: a row per place, a list per row, and no way to lose the last way out. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class RadialWheelActivityTest {
    private static final int TOP = 0, TOP_LEFT = 7;
    private ActivityController<RadialWheelActivity> controller;

    @Before public void page() {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        controller = Robolectric.buildActivity(RadialWheelActivity.class).setup();
    }

    @After public void close() {
        controller.close();
    }

    private String row(int place) {
        MaterialButton[] rows = ReflectionHelpers.getField(controller.get(), "rows");
        return rows[place].getText().toString();
    }

    private void press(int place) {
        MaterialButton[] rows = ReflectionHelpers.getField(controller.get(), "rows");
        rows[place].performClick();
    }

    private void pick(int text) {
        String wanted = controller.get().getString(text);
        ListView list = controller.get().dialog().getListView();
        for (int i = 0; i < list.getAdapter().getCount(); i++) {
            if (!wanted.contentEquals(list.getAdapter().getItem(i).toString())) continue;
            shadowOf(list).performItemClick(i);
            shadowOf(android.os.Looper.getMainLooper()).idle();
            return;
        }
        throw new AssertionError("no entry " + wanted);
    }

    @Test public void aPlaceTakesABuiltInShortcut() {
        press(TOP);
        pick(R.string.wheel_places_built_in);
        pick(R.string.keyboard_switch_window);
        assertTrue(row(TOP), row(TOP).endsWith(controller.get().getString(R.string.keyboard_switch_window)));
        assertFalse(WheelSlots.saved(controller.get()).isEmpty());
    }

    @Test public void theLastWayOutOffersOnlyWaysOut() {
        press(TOP_LEFT);
        pick(R.string.controller_mapping_disabled);
        TextView note = ReflectionHelpers.getField(controller.get(), "lastWayOut");
        assertEquals(View.VISIBLE, note.getVisibility());
        press(TOP);
        assertEquals(2, controller.get().dialog().getListView().getAdapter().getCount());
    }

    @Test public void resetBringsTheUsualEightBack() {
        String[] usual = new String[StartRadialWheelState.SECTOR_COUNT];
        for (int i = 0; i < usual.length; i++) usual[i] = row(i);
        MaterialButton reset = ReflectionHelpers.getField(controller.get(), "reset");
        assertFalse(reset.isEnabled());
        press(TOP);
        pick(R.string.controller_mapping_disabled);
        assertTrue(reset.isEnabled());
        reset.performClick();
        for (int i = 0; i < usual.length; i++) assertEquals(usual[i], row(i));
        assertFalse(reset.isEnabled());
    }
}
