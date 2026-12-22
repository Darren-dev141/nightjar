package com.limelight.utils;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.DialogInterface;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;

import androidx.appcompat.app.AlertDialog;
import androidx.test.platform.app.InstrumentationRegistry;

import com.limelight.nativeapi.StreamMoveFixtures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.ui.StageView;
import com.limelight.ui.ToolbarIconTintTest;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.Shadows;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

import java.time.Duration;

/** A pad's first A presses Continue here, however the player got to the prompt; on a TV the prompt stands on the sky. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class ContinueHerePromptTest {
    private static void assertContinueHereHasTheFocus(boolean touchMode) {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(touchMode);
        try (ActivityController<ToolbarIconTintTest.Screen> controller =
                     Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            AlertDialog dialog = ContinueHereGate.prompt(controller.get(), new ComputerDetails(), null,
                    StreamMoveFixtures.playing("Phone", 7), from -> { });
            dialog.show();
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            assertTrue(dialog.getButton(DialogInterface.BUTTON_POSITIVE).isFocused());
            dialog.dismiss();
        }
    }

    @Test
    public void afterATouch() {
        assertContinueHereHasTheFocus(true);
    }

    @Test
    public void afterAPadPress() {
        assertContinueHereHasTheFocus(false);
    }

    /**
     * On a Shield the prompt stood over the game's page with its buttons on the line of the page's Play, Favourite and Quit
     * game, and Quit game showed just past the panel's edge, as if the panel cut it. On a TV it stands on the sky, without a
     * dim, keeps Continue here focused, and gives the page back when it goes.
     */
    @Test
    @Config(qualifiers = "w960dp-h540dp-land-television-xhdpi")
    public void onATvThePromptStandsOnTheSkyNotOverThePagesButtons() {
        try (ActivityController<ToolbarIconTintTest.Screen> controller =
                     Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            ViewGroup content = controller.get().findViewById(android.R.id.content);
            View page = content.getChildAt(0);
            assertEquals(1, content.getChildCount());
            AlertDialog dialog = ContinueHereGate.prompt(controller.get(), new ComputerDetails(), null,
                    StreamMoveFixtures.playing("Phone", 7), from -> { });
            dialog.show();
            frame();
            assertEquals("the sky covers the page", 2, content.getChildCount());
            assertTrue(content.getChildAt(1) instanceof StageView);
            assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, page.getImportantForAccessibility());
            assertEquals("no dim over the sky", 0,
                    dialog.getWindow().getAttributes().flags & WindowManager.LayoutParams.FLAG_DIM_BEHIND);
            assertTrue(dialog.getButton(DialogInterface.BUTTON_POSITIVE).isFocused());
            dialog.dismiss();
            frame();
            assertEquals("the page is back", 1, content.getChildCount());
        }
    }

    /** A phone's prompt stays over its dimmed page, as every other dialog there. */
    @Test
    public void onAPhoneThePromptStaysOverItsPage() {
        try (ActivityController<ToolbarIconTintTest.Screen> controller =
                     Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            ViewGroup content = controller.get().findViewById(android.R.id.content);
            AlertDialog dialog = ContinueHereGate.prompt(controller.get(), new ComputerDetails(), null,
                    StreamMoveFixtures.playing("Phone", 7), from -> { });
            dialog.show();
            frame();
            assertEquals(1, content.getChildCount());
            assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO, content.getChildAt(0).getImportantForAccessibility());
            dialog.dismiss();
        }
    }

    /** A window's first traversal attaches its views; it waits for the next frame. */
    private static void frame() {
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100));
    }

    /** The prompt says who plays, and names each button with what it does to the stream there. */
    @Test
    public void thePromptSaysWhatEachButtonDoesToTheOtherDevice() {
        android.content.Context context = InstrumentationRegistry.getInstrumentation().getTargetContext();
        for (boolean guests : new boolean[]{false, true}) {
            String asked = ContinueHereGate.question(context, StreamMoveFixtures.playing("TV", 7), guests);
            assertTrue(asked, asked.startsWith("Game is playing on TV"));
            assertTrue(asked, asked.contains("ends the stream on TV"));
            assertTrue(asked, asked.contains(context.getString(com.limelight.R.string.continue_here_action)));
            assertTrue(asked, asked.contains(context.getString(ContinueHereGate.streamTooLabel(guests))));
        }
    }

    @Test
    public void streamHereTooNeutralButtonRequestsJoinRunningResume() {
        try (ActivityController<ToolbarIconTintTest.Screen> controller =
                     Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            boolean[] joined = {false};
            android.content.Context[] fromRef = {null};
            AlertDialog dialog = ContinueHereGate.prompt(controller.get(), new ComputerDetails(), null,
                    StreamMoveFixtures.playing("Phone", 7), (from, joinRunning) -> {
                        fromRef[0] = from;
                        joined[0] = joinRunning;
                    });
            dialog.show();
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            dialog.getButton(DialogInterface.BUTTON_NEUTRAL).performClick();
            Shadows.shadowOf(Looper.getMainLooper()).idle();
            assertEquals(controller.get(), fromRef[0]);
            assertTrue("Stream here too / Join must request /resume via joinRunning=true", joined[0]);
        }
    }

    @Test
    public void serverHelperStartStreamSetsExtraJoinRunningOnlyWhenJoining() {
        try (ActivityController<ToolbarIconTintTest.Screen> controller =
                     Robolectric.buildActivity(ToolbarIconTintTest.Screen.class).setup().visible()) {
            ComputerDetails pc = new ComputerDetails();
            pc.uuid = "pc-uuid-join";
            pc.name = "Desktop";
            pc.state = ComputerDetails.State.ONLINE;
            pc.activeAddress = new ComputerDetails.AddressTuple("127.0.0.1", 47989);
            com.limelight.nvstream.http.NvApp app = new com.limelight.nvstream.http.NvApp("Game", 7, false);
            com.limelight.computers.ComputerManagerService service = new com.limelight.computers.ComputerManagerService();
            com.limelight.computers.ComputerManagerService.ComputerManagerBinder binder =
                    service.new ComputerManagerBinder() {
                        @Override public String getUniqueId() { return "0123456789abcdef"; }
                    };

            ServerHelper.startStream(controller.get(), controller.get(), app, pc, binder,
                    false, true, null, LaunchSource.LIBRARY_TAP);
            android.content.Intent joinIntent = Shadows.shadowOf(controller.get()).getNextStartedActivity();
            assertTrue("Join start must set Game.EXTRA_JOIN_RUNNING",
                    joinIntent.getBooleanExtra(com.limelight.Game.EXTRA_JOIN_RUNNING, false));

            ServerHelper.startStream(controller.get(), controller.get(), app, pc, binder,
                    false, false, null, LaunchSource.LIBRARY_TAP);
            android.content.Intent normalIntent = Shadows.shadowOf(controller.get()).getNextStartedActivity();
            assertTrue("Normal start must not set Game.EXTRA_JOIN_RUNNING",
                    !normalIntent.getBooleanExtra(com.limelight.Game.EXTRA_JOIN_RUNNING, false));
        }
    }
}
