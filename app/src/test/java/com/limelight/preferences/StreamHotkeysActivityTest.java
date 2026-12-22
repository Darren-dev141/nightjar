package com.limelight.preferences;

import android.app.Application;
import android.content.SharedPreferences;
import android.preference.PreferenceManager;
import android.view.KeyEvent;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.appcompat.app.AlertDialog;

import com.limelight.R;
import com.limelight.binding.input.StreamHotkeys;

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

/** The stream hotkeys page: which buttons a row offers, and what the record dialog saves from the keys pressed. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class,
        instrumentedPackages = "com.limelight.nvstream.jni")
public class StreamHotkeysActivityTest {
    private SharedPreferences prefs;
    private ActivityController<StreamHotkeysActivity> controller;

    @Before
    public void page() {
        prefs = PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication());
        prefs.edit().clear().commit();
        controller = Robolectric.buildActivity(StreamHotkeysActivity.class).setup();
    }

    @After
    public void close() {
        controller.close();
    }

    private android.view.View row(int title) {
        LinearLayout content = ReflectionHelpers.getField(controller.get(), "content");
        String text = controller.get().getString(title);
        android.view.ViewGroup rows = (android.view.ViewGroup) content.getChildAt(0);
        for (int i = 0; i < rows.getChildCount(); i++) {
            if (text.contentEquals(((TextView) rows.getChildAt(i).findViewById(android.R.id.title)).getText())) return rows.getChildAt(i);
        }
        throw new AssertionError("no row " + text);
    }

    /** What stands on the row's control. */
    private String chord(int title) {
        return ((TextView) row(title).findViewById(android.R.id.summary)).getText().toString();
    }

    /** What the row's choice offers, by label. */
    private java.util.Map<Integer, Runnable> actions(int title) {
        try {
            for (com.limelight.ui.StreamMenuModel.Hotkey hotkey : StreamHotkeys.load(prefs)) {
                if (hotkey.id.equals(row(title).getTag())) return controller.get().actions(hotkey);
            }
        } catch (com.limelight.ui.StreamMenuModel.Refused e) {
            throw new AssertionError(e);
        }
        throw new AssertionError("no hotkey");
    }

    private void choose(int title, int action) {
        Runnable run = actions(title).get(action);
        assertNotNull("the row offers it", run);
        run.run();
    }

    private static final int CHANGE = R.string.stream_hotkey_change, OFF = R.string.stream_hotkey_off, RESET = R.string.stream_hotkey_reset;
    private static final int CURSOR = R.string.stream_hotkey_action_cursor;

    private AlertDialog record(int... keys) {
        choose(CURSOR, CHANGE);
        AlertDialog dialog = controller.get().recordDialog();
        assertNotNull(dialog);
        for (int key : keys) {
            int action = key < 0 ? KeyEvent.ACTION_UP : KeyEvent.ACTION_DOWN;
            dialog.dispatchKeyEvent(new KeyEvent(action, Math.abs(key)));
        }
        return dialog;
    }

    private String saved() {
        return prefs.getString(StreamHotkeys.PREFIX + StreamHotkeys.CURSOR, null);
    }

    @Test
    public void offIsOfferedWhileAChordIsSetAndResetOnceChanged() {
        assertEquals("Ctrl + Alt + Shift + P", chord(CURSOR));
        assertTrue(actions(CURSOR).containsKey(OFF));
        assertFalse(actions(CURSOR).containsKey(RESET));
        choose(CURSOR, OFF);
        assertEquals(controller.get().getString(R.string.stream_hotkey_off), chord(CURSOR));
        assertFalse(actions(CURSOR).containsKey(OFF));
        assertTrue(actions(CURSOR).containsKey(RESET));
        choose(CURSOR, RESET);
        assertEquals("Ctrl + Alt + Shift + P", chord(CURSOR));
        assertFalse(actions(CURSOR).containsKey(RESET));
    }

    @Test
    public void theModifiersHeldAndTheKeyAreSaved() {
        AlertDialog dialog = record(KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.KEYCODE_F2);
        assertFalse(dialog.isShowing());
        assertEquals("CTRL+F2", saved());
        assertEquals("Ctrl + F2", chord(CURSOR));
    }

    @Test
    public void aKeyAloneGetsCtrlAltShift() {
        record(KeyEvent.KEYCODE_F6);
        assertEquals("CTRL+ALT+SHIFT+F6", saved());
    }

    /** Both Shifts down and one up: Shift is still held. */
    @Test
    public void oneOfTwoShiftsUpStillHoldsShift() {
        record(KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT, -KeyEvent.KEYCODE_SHIFT_RIGHT, KeyEvent.KEYCODE_F3);
        assertEquals("SHIFT+F3", saved());
    }

    /** Back and the D-pad alone still move in the dialog, so a remote reaches Cancel. */
    @Test
    public void theKeysThatMoveInTheDialogAreNotRecordedAlone() {
        AlertDialog dialog = record(KeyEvent.KEYCODE_DPAD_DOWN, -KeyEvent.KEYCODE_DPAD_DOWN);
        assertTrue(dialog.isShowing());
        assertNull(saved());
        // The record listener leaves them to the dialog: it neither takes nor records them.
        android.content.DialogInterface.OnKeyListener listener = ReflectionHelpers.getField(dialog, "mOnKeyListener");
        for (int key : new int[] {KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_BUTTON_A}) {
            assertFalse(KeyEvent.keyCodeToString(key), listener.onKey(dialog, key, new KeyEvent(KeyEvent.ACTION_DOWN, key)));
        }
        assertTrue(dialog.isShowing());
        assertNull(saved());
    }

    @Test
    public void aTypingChordIsRefusedAndTheDialogStays() {
        AlertDialog dialog = record(KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_A);
        assertTrue(dialog.isShowing());
        assertNull(saved());
        String typing = controller.get().getString(R.string.stream_hotkey_typing);
        boolean said = false;
        for (TextView view : texts(dialog.getWindow().getDecorView())) said |= view.getText().toString().contains(typing);
        assertTrue("the refusal is shown", said);
    }

    private static java.util.List<TextView> texts(android.view.View view) {
        java.util.List<TextView> found = new java.util.ArrayList<>();
        if (view instanceof TextView) found.add((TextView) view);
        if (view instanceof android.view.ViewGroup) {
            android.view.ViewGroup group = (android.view.ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) found.addAll(texts(group.getChildAt(i)));
        }
        return found;
    }

    @Test
    public void aResetToATakenDefaultIsRefusedAndNothingChanges() throws Exception {
        StreamHotkeys.turnOff(prefs, StreamHotkeys.CURSOR);
        StreamHotkeys.record(prefs, StreamHotkeys.QUIT, new String[] {"CTRL", "ALT", "SHIFT", "P"});
        controller.recreate();
        choose(CURSOR, RESET);
        assertEquals(controller.get().getString(R.string.stream_hotkey_taken,
                controller.get().getString(R.string.stream_hotkey_action_quit)),
                org.robolectric.shadows.ShadowToast.getTextOfLatestToast());
        assertEquals("off", saved());
    }
}
