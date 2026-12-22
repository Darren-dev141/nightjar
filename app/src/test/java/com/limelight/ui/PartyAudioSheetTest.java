package com.limelight.ui;

import android.app.Activity;
import android.media.AudioDeviceInfo;

import com.limelight.R;
import com.limelight.binding.audio.MicRoute;
import com.limelight.nativeapi.NativePartyAudio;
import com.limelight.nativeapi.NativePartyAudio.DuckingLevel;
import com.limelight.nativeapi.NativePartyAudio.HostOutput;
import com.limelight.nativeapi.NativePartyAudio.HostOutputMode;
import com.limelight.nativeapi.NativePartyAudio.OwnMix;
import com.limelight.nativeapi.NativePartyAudio.SlotMix;
import com.limelight.nativeapi.NativePartyAudio.State;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.HostCapabilities;
import com.limelight.nvstream.http.NvApp;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

import static org.junit.Assert.*;

/**
 * Unit and Robolectric tests for {@link PartyAudioSheet} and {@link NativePartyAudio}: capability
 * gating, owner vs guest PC speaker output enablement, self-slot exclusion, 5% D-pad stepping,
 * pan formatting, classic BT A2DP guard notice, binary 0x554C StateSync merge, and zero stream blur.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29)
public class PartyAudioSheetTest {

    private static State sampleState(boolean callerIsOwner, boolean configurable) {
        List<SlotMix> slots = Arrays.asList(
                new SlotMix(1, "Living Room Handheld", true, callerIsOwner, true, false, false, 100, 0),
                new SlotMix(2, "Guest Phone", false, !callerIsOwner, true, true, false, 110, -45));
        return new State(
                12,
                true,
                null,
                callerIsOwner ? 1 : 2,
                callerIsOwner,
                new HostOutput(HostOutputMode.REMOTE_ONLY, configurable, "Living Room TV", null, null),
                new OwnMix(85, 120, DuckingLevel.SUBTLE, false),
                slots);
    }

    @Test
    public void ownerAndGuestPermissionsFollowPolicy() {
        State owner = sampleState(true, true);
        assertTrue(PartyAudioSheet.canEditOwnMix(owner));
        assertTrue(PartyAudioSheet.canToggleHostOutput(owner));

        State ownerUnavailable = sampleState(true, false);
        assertTrue(PartyAudioSheet.canEditOwnMix(ownerUnavailable));
        assertFalse(PartyAudioSheet.canToggleHostOutput(ownerUnavailable));

        State guest = sampleState(false, true);
        assertTrue(PartyAudioSheet.canEditOwnMix(guest));
        assertFalse(PartyAudioSheet.canToggleHostOutput(guest));

        State idle = new State(1, false, "no_session", 0, false,
                new HostOutput(HostOutputMode.REMOTE_ONLY, false, null, null, null),
                new OwnMix(100, 100, DuckingLevel.OFF, false), Collections.emptyList());
        assertFalse(PartyAudioSheet.canEditOwnMix(idle));
        assertFalse(PartyAudioSheet.canToggleHostOutput(idle));
    }

    @Test
    public void selfSlotHidesMuteAndSpatialControls() {
        State owner = sampleState(true, true);
        assertFalse(PartyAudioSheet.slotControlsVisible(owner.slots.get(0)));
        assertTrue(PartyAudioSheet.slotControlsVisible(owner.slots.get(1)));
    }

    @Test
    public void slidersStepByFivePercentAndFormatPanBadges() {
        assertEquals(90, PartyAudioSheet.stepPercent(85, 1, 100));
        assertEquals(100, PartyAudioSheet.stepPercent(98, 1, 100));
        assertEquals(0, PartyAudioSheet.stepPercent(2, -1, 100));
        assertEquals(200, PartyAudioSheet.stepPercent(198, 1, 200));

        assertEquals(-50, PartyAudioSheet.stepPan(-45, -1));
        assertEquals(100, PartyAudioSheet.stepPan(98, 1));
        assertEquals(-100, PartyAudioSheet.stepPan(-98, -1));

        assertEquals("C", PartyAudioSheet.panLabel(0));
        assertEquals("L 45%", PartyAudioSheet.panLabel(-45));
        assertEquals("R 100%", PartyAudioSheet.panLabel(100));
    }

    @Test
    public void wireStateSyncMergesLiveValuesWhilePreservingNames() {
        State initial = sampleState(true, true);
        ByteBuffer buf = ByteBuffer.allocate(24 + 2 * 12).order(ByteOrder.LITTLE_ENDIAN);
        buf.put(0, (byte) 1); // version
        buf.put(1, (byte) 4); // StateSync
        buf.putShort(2, (short) ((1 << 1) | (1 << 2) | (1 << 3))); // ducking + couch_mirror + active
        buf.putInt(4, 15); // revision
        buf.putShort(8, (short) 24576); // 75% game gain
        buf.putShort(10, (short) 49152); // 150% voice gain
        buf.putShort(12, (short) 8231); // Clear (-12 dB)
        buf.put(20, (byte) 2); // 2 slots
        // Slot 1 (self, owner, mic active)
        buf.putInt(24, 1);
        buf.putShort(28, (short) ((1 << 2) | (1 << 3) | (1 << 4)));
        buf.putShort(30, (short) 32768);
        buf.putShort(32, (short) 0);
        // Slot 2 (guest, speaking, muted for me, panned right)
        buf.putInt(36, 2);
        buf.putShort(40, (short) ((1 << 0) | (1 << 1) | (1 << 4)));
        buf.putShort(42, (short) 39322); // ~120%
        buf.putShort(44, (short) 16384); // +50%

        State merged = NativePartyAudio.applyWireStateSync(initial, buf.array());
        assertNotNull(merged);
        assertEquals(15, merged.revision);
        assertTrue(merged.active);
        assertEquals(75, merged.ownMix.gameVolumePct);
        assertEquals(150, merged.ownMix.voiceVolumePct);
        assertEquals(DuckingLevel.CLEAR, merged.ownMix.ducking);
        assertEquals(HostOutputMode.COUCH_MIRROR, merged.hostOutput.mode);
        assertEquals("Living Room TV", merged.hostOutput.endpointName);
        assertEquals("Living Room Handheld", merged.slots.get(0).deviceName);
        assertEquals("Guest Phone", merged.slots.get(1).deviceName);
        assertTrue(merged.slots.get(1).mutedForMe);
        assertTrue(merged.slots.get(1).speaking);
        assertEquals(50, merged.slots.get(1).pan);
    }

    @Test
    public void sheetUsesZeroBackdropBlurAndHonorsClassicBtA2dpNotice() {
        Activity activity = Robolectric.buildActivity(Activity.class).create().get();
        activity.setTheme(R.style.AppTheme);
        boolean btGuard = MicRoute.isClassicA2dpVoiceGuardActive(
                new int[] {AudioDeviceInfo.TYPE_BLUETOOTH_A2DP},
                new int[] {AudioDeviceInfo.TYPE_BUILTIN_MIC, AudioDeviceInfo.TYPE_BLUETOOTH_SCO},
                false);
        assertTrue(btGuard);

        PartyAudioSheet sheet = new PartyAudioSheet(activity, null, btGuard);
        sheet.showState(sampleState(true, true));
        ActionSheet dialog = sheet.dialog();
        assertFalse("PartyAudioSheet must use a non-panel ActionSheet", dialog.isPanel());
    }

    @Test
    public void streamMenuOffersPartyMixOnlyWhenFlaggedOnStreamRole() {
        ComputerDetails host = new ComputerDetails();
        host.name = "Host PC";
        host.caps = HostCapabilities.UNKNOWN;
        StreamMenu.Options options = new StreamMenu.Options(NvApp.Role.STREAM, host);
        options.partyAudioOffered = false;
        assertFalse(StreamMenu.mainPage(options).stream().anyMatch(e -> e.item == StreamMenu.Item.PARTY_MIX));

        options.partyAudioOffered = true;
        assertTrue(StreamMenu.mainPage(options).stream().anyMatch(e -> e.item == StreamMenu.Item.PARTY_MIX));

        StreamMenu.Options monitor = new StreamMenu.Options(NvApp.Role.REMOTE_MONITOR, host);
        monitor.partyAudioOffered = true;
        assertFalse(StreamMenu.mainPage(monitor).stream().anyMatch(e -> e.item == StreamMenu.Item.PARTY_MIX));
    }

    @Test
    public void stateSyncWithSameSlotsUpdatesInPlaceAndKeepsFocusDuringDpadSteps() {
        Activity activity = Robolectric.buildActivity(Activity.class).create().get();
        activity.setTheme(R.style.AppTheme);
        java.util.concurrent.atomic.AtomicInteger lastGameVolume = new java.util.concurrent.atomic.AtomicInteger(-1);
        PartyAudioSheet sheet = new PartyAudioSheet(activity, new PartyAudioSheet.Callbacks() {
            @Override public void onOwnMixChanged(OwnMix mix, boolean continuous) { lastGameVolume.set(mix.gameVolumePct); }
            @Override public void onSlotChanged(SlotMix slot, boolean continuous) {}
            @Override public void onHostOutputChanged(boolean couchMirror) {}
            @Override public void onClosed() {}
        }, false);
        sheet.showState(sampleState(true, true));
        sheet.dialog().show();

        StepSlider gameSlider = (StepSlider) sheet.controlByKey(PartyAudioSheet.KEY_OWN_GAME_VOLUME);
        android.view.View muteBtn = sheet.controlByKey(PartyAudioSheet.KEY_OWN_MUTE_VOICES);
        android.view.View guestMute = sheet.controlByKey(PartyAudioSheet.slotMuteKey(2));
        android.widget.TextView guestStatus = sheet.slotStatusView(2);
        assertNotNull(gameSlider);
        assertNotNull(muteBtn);
        assertNotNull(guestMute);
        assertNotNull(guestStatus);
        assertEquals(activity.getString(R.string.party_audio_speaking), guestStatus.getText().toString());

        assertTrue(gameSlider.requestFocus());
        assertTrue(gameSlider.isFocused());

        // Incoming 0x554C StateSync flips slot 2 speaking flag & changes voice volume with same slot IDs.
        State next = new State(
                13,
                true,
                null,
                1,
                true,
                new HostOutput(HostOutputMode.REMOTE_ONLY, true, "Living Room TV", null, null),
                new OwnMix(85, 140, DuckingLevel.CLEAR, false),
                Arrays.asList(
                        new SlotMix(1, "Living Room Handheld", true, true, true, false, false, 100, 0),
                        new SlotMix(2, "Guest Phone", false, false, true, false, false, 120, 30)));
        sheet.showState(next);

        assertSame("Same-slot StateSync must update slider in place",
                gameSlider, sheet.controlByKey(PartyAudioSheet.KEY_OWN_GAME_VOLUME));
        assertSame("Same-slot StateSync must keep mute button instance",
                muteBtn, sheet.controlByKey(PartyAudioSheet.KEY_OWN_MUTE_VOICES));
        assertSame("Same-slot StateSync must keep guest mute button instance",
                guestMute, sheet.controlByKey(PartyAudioSheet.slotMuteKey(2)));
        assertTrue("Focus must remain on the active slider across StateSync updates", gameSlider.isFocused());
        assertEquals("Speaking badge must update in place", "", guestStatus.getText().toString());

        // D-pad step on StepSlider updates volume and keeps focus without destroying views.
        android.view.KeyEvent right = new android.view.KeyEvent(
                android.view.KeyEvent.ACTION_DOWN, android.view.KeyEvent.KEYCODE_DPAD_RIGHT);
        assertTrue(gameSlider.onKeyDown(android.view.KeyEvent.KEYCODE_DPAD_RIGHT, right));
        assertEquals(90, lastGameVolume.get());
        assertTrue(gameSlider.isFocused());

        // Toggling mute updates in place without dropping view identity.
        muteBtn.performClick();
        assertSame(muteBtn, sheet.controlByKey(PartyAudioSheet.KEY_OWN_MUTE_VOICES));
        assertTrue(sheet.currentState().ownMix.muted);
        sheet.dialog().dismiss();
    }

    @Test
    public void slotListChangeRebuildsAndRestoresFocusByControlKey() {
        Activity activity = Robolectric.buildActivity(Activity.class).create().get();
        activity.setTheme(R.style.AppTheme);
        PartyAudioSheet sheet = new PartyAudioSheet(activity, null, false);
        sheet.showState(sampleState(true, true));
        sheet.dialog().show();

        android.view.View guestVolBefore = sheet.controlByKey(PartyAudioSheet.slotVolumeKey(2));
        assertNotNull(guestVolBefore);
        assertTrue(guestVolBefore.requestFocus());
        assertTrue(guestVolBefore.isFocused());

        // Participant slot 3 joins: slot ID list changes -> sheet rebuilds and restores focus to slot 2 volume.
        State withThird = new State(
                14,
                true,
                null,
                1,
                true,
                new HostOutput(HostOutputMode.REMOTE_ONLY, true, "Living Room TV", null, null),
                new OwnMix(85, 120, DuckingLevel.SUBTLE, false),
                Arrays.asList(
                        new SlotMix(1, "Living Room Handheld", true, true, true, false, false, 100, 0),
                        new SlotMix(2, "Guest Phone", false, false, true, true, false, 110, -45),
                        new SlotMix(3, "Second Guest", false, false, true, false, false, 100, 25)));
        sheet.showState(withThird);

        android.view.View guestVolAfter = sheet.controlByKey(PartyAudioSheet.slotVolumeKey(2));
        assertNotNull(guestVolAfter);
        assertNotSame("Slot-list change rebuilds views", guestVolBefore, guestVolAfter);
        assertTrue("Focus must be restored to the same control key after rebuild", guestVolAfter.isFocused());
        sheet.dialog().dismiss();
    }

    @Test
    public void staleHttpRefreshMergesMetadataWithoutClobberingNewerWireRevision() {
        State wireNewer = new State(
                20,
                true,
                null,
                1,
                true,
                new HostOutput(HostOutputMode.COUCH_MIRROR, false, null, null, null),
                new OwnMix(65, 150, DuckingLevel.CLEAR, true),
                Arrays.asList(
                        new SlotMix(1, "Player 1", true, true, true, false, false, 100, 0),
                        new SlotMix(2, "Player 2", false, false, true, true, true, 130, 40)));
        State httpStale = new State(
                15,
                true,
                "active_session",
                1,
                true,
                new HostOutput(HostOutputMode.REMOTE_ONLY, true, "Living Room TV", "ok", "Using HDMI"),
                new OwnMix(100, 100, DuckingLevel.OFF, false),
                Arrays.asList(
                        new SlotMix(1, "Living Room Handheld", true, true, true, false, false, 100, 0),
                        new SlotMix(2, "Guest Phone", false, false, false, false, false, 100, -45)));

        State merged = NativePartyAudio.mergeHttpRefresh(wireNewer, httpStale);
        assertEquals(20, merged.revision);
        assertEquals(65, merged.ownMix.gameVolumePct);
        assertEquals(150, merged.ownMix.voiceVolumePct);
        assertEquals(DuckingLevel.CLEAR, merged.ownMix.ducking);
        assertTrue(merged.ownMix.muted);
        assertEquals(HostOutputMode.COUCH_MIRROR, merged.hostOutput.mode);
        assertTrue("HTTP-only configurable flag must be merged", merged.hostOutput.configurable);
        assertEquals("Living Room TV", merged.hostOutput.endpointName);
        assertEquals("Using HDMI", merged.hostOutput.message);
        assertEquals("active_session", merged.reason);
        assertEquals("Living Room Handheld", merged.slots.get(0).deviceName);
        assertEquals("Guest Phone", merged.slots.get(1).deviceName);
        assertTrue("Newer wire speaking flag must survive stale HTTP refresh", merged.slots.get(1).speaking);
        assertTrue("Newer wire mute flag must survive stale HTTP refresh", merged.slots.get(1).mutedForMe);
        assertEquals(130, merged.slots.get(1).volumePct);
        assertEquals(40, merged.slots.get(1).pan);

        // When HTTP revision is equal or newer, HTTP wins outright.
        State httpNewer = new State(
                20,
                true,
                "updated",
                1,
                true,
                new HostOutput(HostOutputMode.REMOTE_ONLY, true, "TV", null, null),
                new OwnMix(90, 90, DuckingLevel.OFF, false),
                httpStale.slots);
        assertSame(httpNewer, NativePartyAudio.mergeHttpRefresh(wireNewer, httpNewer));
    }
}
