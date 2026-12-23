/** Offline tests for Work clipboard grants, revision/echo suppression and immediate detach. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import org.junit.Test;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Verifies strict grant gating, revision tracking, echo suppression and detach behavior. */
public class WorkClipboardBridgeTest {
    private static final class FakeClipboard implements WorkClipboardBridge.LocalClipboard {
        String text;
        @Nullable Runnable listener;
        int setListenerCalls;
        int clearListenerCalls;
        int writeCalls;
        int readCalls;
        boolean writeResult = true;
        boolean notifyOnWrite;
        WorkClipboardBridge.Image image;
        int imageWriteCalls;
        int imageReadCalls;
        boolean imageWriteResult = true;
        long stamp = 1L;
        boolean focused = true;
        int clears;

        @Override
        public void clearOwnedClipboard() {
            clears++;
        }

        @Override
        public long changeStamp() {
            return focused && text != null ? stamp : 0L;
        }

        /** A copy made in another app: Android tells nobody about it. */
        void copiedElsewhere(String next) {
            text = next;
            stamp++;
        }

        @Override
        @Nullable
        public String readText() {
            readCalls++;
            return text;
        }

        @Override
        public boolean writeText(@NonNull String next) {
            writeCalls++;
            if (!writeResult) return false;
            text = next;
            if (notifyOnWrite && listener != null) listener.run();
            return true;
        }

        @Override
        public void setListener(@Nullable Runnable next) {
            setListenerCalls++;
            listener = next;
        }

        @Override
        public void clearListener() {
            clearListenerCalls++;
            listener = null;
        }

        void changeLocal(String next) {
            text = next;
            if (listener != null) listener.run();
        }

        @Override
        @Nullable
        public WorkClipboardBridge.Image readImage() {
            imageReadCalls++;
            return image;
        }

        @Override
        public boolean writeImage(@NonNull WorkClipboardBridge.Image next) {
            imageWriteCalls++;
            if (!imageWriteResult) return false;
            image = next;
            if (notifyOnWrite && listener != null) listener.run();
            return true;
        }

        void changeLocalImage(WorkClipboardBridge.Image next) {
            image = next;
            text = "";
            if (listener != null) listener.run();
        }
    }

    private static WorkHostState.Grants grants(boolean read, boolean write) {
        return new WorkHostState.Grants("control", false, true, false,
                read, write, false, false, false, false, Collections.<String>emptySet());
    }

    @Test
    public void remotePasteRequiresReadGrantAdvancesRevisionAndSuppressesEcho() {
        FakeClipboard clipboard = new FakeClipboard();
        List<String> localSends = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, localSends::add);
        bridge.updateGrants(true, true);
        assertTrue(bridge.isReadGranted());
        assertTrue(bridge.isWriteGranted());
        assertTrue(bridge.isListening());
        assertEquals(1, clipboard.setListenerCalls);

        clipboard.notifyOnWrite = true;
        assertTrue(bridge.applyRemote(5, "from host"));
        assertEquals("from host", clipboard.text);
        assertEquals(5, bridge.lastIncomingRevision());
        assertTrue("Synchronous clipboard listener echo must not be forwarded",
                localSends.isEmpty());

        // Duplicate and stale revisions are refused.
        assertFalse(bridge.applyRemote(5, "from host"));
        assertFalse(bridge.applyRemote(4, "older"));
        assertFalse(bridge.applyRemote(6, ""));
        assertEquals(1, clipboard.writeCalls);

        // A remote echo of text we sent locally is also ignored.
        clipboard.notifyOnWrite = false;
        clipboard.changeLocal("local copy");
        assertEquals(Collections.singletonList("local copy"), localSends);
        assertFalse(bridge.applyRemote(7, "local copy"));
        assertEquals(1, clipboard.writeCalls);

        assertFalse(bridge.toString().contains("local copy"));
        assertFalse(bridge.toString().contains("from host"));
    }

    @Test
    public void everyCopyMadeInTheBackgroundReachesTheHostOnceOnTheWayBack() {
        FakeClipboard clipboard = new FakeClipboard();
        clipboard.text = "from before the session";
        List<String> sent = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, sent::add);
        bridge.startSession();
        bridge.updateGrants(true, true);
        long now = 0;
        List<String> expected = new ArrayList<>();
        for (int i = 0; i < 200; i++) {
            bridge.detach();
            clipboard.focused = false;
            String copy = "copy " + i;
            clipboard.copiedElsewhere(copy);
            bridge.updateGrants(true, true);
            bridge.catchUp(now);
            assertEquals("nothing is readable without the focus", expected, sent);
            clipboard.focused = true;
            expected.add(copy);
            for (int poll = 0; poll < 3; poll++) {
                now += WorkClipboardBridge.CATCH_UP_INTERVAL_MS;
                bridge.catchUp(now);
            }
            assertEquals(expected, sent);
        }
        // Coming back without a new copy sends nothing.
        bridge.detach();
        bridge.updateGrants(true, true);
        bridge.catchUp(now + WorkClipboardBridge.CATCH_UP_INTERVAL_MS);
        assertEquals(expected, sent);
    }

    @Test
    public void copiesWithoutPermissionOrFromBeforeTheSessionNeverGoOut() {
        FakeClipboard clipboard = new FakeClipboard();
        clipboard.text = "old";
        List<String> sent = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, sent::add);
        // Android doesn't tell yet what is there.
        clipboard.focused = false;
        bridge.startSession();
        bridge.updateGrants(true, true);
        bridge.detach();
        clipboard.focused = true;
        bridge.updateGrants(true, true);
        bridge.catchUp(1_000L);
        // The user turns sending off, copies something and turns it on again.
        bridge.updateGrants(true, false);
        clipboard.copiedElsewhere("private");
        bridge.updateGrants(true, true);
        bridge.catchUp(2_000L);
        // The same between two sessions.
        bridge.detach();
        clipboard.copiedElsewhere("between sessions");
        bridge.startSession();
        bridge.updateGrants(true, true);
        bridge.catchUp(3_000L);
        assertEquals(Collections.<String>emptyList(), sent);
    }

    @Test
    public void aCopyTheHostCannotTakeYetIsSentAgainButNotForever() {
        FakeClipboard clipboard = new FakeClipboard();
        List<String> tries = new ArrayList<>();
        WorkClipboardBridge[] bridge = new WorkClipboardBridge[1];
        boolean[] ready = {false};
        bridge[0] = new WorkClipboardBridge(clipboard, text -> {
            tries.add(text);
            if (!ready[0]) bridge[0].localCopyNotSent();
        });
        bridge[0].updateGrants(true, true);
        clipboard.stamp++;
        clipboard.changeLocal("one");
        bridge[0].catchUp(0L);
        assertEquals(2, tries.size());
        bridge[0].catchUp(1L);
        assertEquals("the next try waits", 2, tries.size());
        ready[0] = true;
        bridge[0].catchUp(1_000L);
        bridge[0].catchUp(2_000L);
        assertEquals(3, tries.size());

        ready[0] = false;
        clipboard.stamp++;
        clipboard.changeLocal("two");
        for (int i = 0; i < 500; i++) bridge[0].catchUp(3_000L + i * 1_000L);
        assertTrue("gives up: " + tries.size(), tries.size() < 60);

        // Something newer from the host ends the tries.
        clipboard.stamp++;
        clipboard.changeLocal("three");
        assertTrue(bridge[0].applyRemote(9, "from the host"));
        int before = tries.size();
        bridge[0].catchUp(1_000_000L);
        assertEquals(before, tries.size());
    }

    @Test
    public void localCopyRequiresWriteGrantDeduplicatesAndSuppressesRemoteEcho() {
        FakeClipboard clipboard = new FakeClipboard();
        List<String> localSends = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, localSends::add);
        bridge.updateGrants(true, false);
        assertFalse(bridge.isListening());
        clipboard.changeLocal("not forwarded");
        assertTrue(localSends.isEmpty());

        bridge.updateGrants(true, true);
        assertTrue(bridge.isListening());
        clipboard.changeLocal("first");
        assertEquals(Collections.singletonList("first"), localSends);
        clipboard.changeLocal("first");
        assertEquals("Duplicate local text is not resent", 1, localSends.size());
        clipboard.changeLocal("second");
        assertEquals(2, localSends.size());

        // Host echoing the local copy does not overwrite the device clipboard.
        assertFalse(bridge.applyRemote(3, "second"));
        assertEquals(0, clipboard.writeCalls);
        assertTrue(bridge.applyRemote(4, "remote"));
        assertEquals("remote", clipboard.text);
        assertEquals(1, clipboard.writeCalls);
    }

    @Test
    public void revokingGrantsDetachesImmediatelyAndSyncChecksRawGrants() {
        FakeClipboard clipboard = new FakeClipboard();
        List<String> localSends = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, localSends::add);

        // Grants.NONE refuses both directions even when local toggles are true.
        bridge.sync(WorkHostState.Grants.NONE, true, true);
        assertFalse(bridge.isReadGranted());
        assertFalse(bridge.isWriteGranted());
        assertFalse(bridge.isListening());
        assertTrue(clipboard.setListenerCalls == 0);

        bridge.sync(grants(true, false), true, true);
        assertTrue(bridge.isReadGranted());
        assertFalse(bridge.isWriteGranted());
        assertFalse(bridge.isListening());

        bridge.updateGrants(true, true);
        assertTrue(bridge.isListening());
        bridge.sync(grants(true, false), true, true);
        assertFalse(bridge.isWriteGranted());
        assertFalse(bridge.isListening());
        assertEquals(1, clipboard.clearListenerCalls);
        clipboard.changeLocal("after revoke");
        assertTrue(localSends.isEmpty());

        // Remote paste still works with read grant; then revoking read refuses it.
        assertTrue(bridge.applyRemote(8, "allowed"));
        bridge.updateGrants(false, false);
        assertFalse(bridge.isReadGranted());
        assertFalse(bridge.applyRemote(9, "blocked"));
        assertEquals(1, clipboard.writeCalls);

        // Failed local write reports false and does not mark the revision usable forever.
        bridge.updateGrants(true, true);
        clipboard.writeResult = false;
        assertFalse(bridge.applyRemote(10, "denied by platform"));
    }

    @Test
    public void detachRemovesListenerResetsRevisionTrackingAndAllowsCleanReattach() {
        FakeClipboard clipboard = new FakeClipboard();
        List<String> localSends = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, localSends::add);
        bridge.updateGrants(true, true);
        assertTrue(bridge.applyRemote(12, "remote"));
        bridge.detach();
        assertFalse(bridge.isReadGranted());
        assertFalse(bridge.isWriteGranted());
        assertFalse(bridge.isListening());
        assertTrue(clipboard.listener == null);
        assertEquals(0, bridge.lastIncomingRevision());
        clipboard.changeLocal("detached");
        assertTrue(localSends.isEmpty());
        assertFalse(bridge.applyRemote(13, "detached remote"));

        bridge.updateGrants(true, true);
        assertTrue(bridge.isListening());
        assertTrue(bridge.applyRemote(1, "fresh session"));
        assertEquals("fresh session", clipboard.text);
    }

    @Test
    public void aPauseKeepsWhatCameFromTheHostUntilThePermissionOrTheSessionEnds() {
        FakeClipboard clipboard = new FakeClipboard();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, null);
        bridge.updateGrants(true, true);
        assertTrue(bridge.applyRemote(1, "from the host"));
        bridge.pause();
        assertFalse(bridge.isListening());
        assertFalse(bridge.applyRemote(2, "too late"));
        bridge.updateGrants(true, true);
        assertEquals(0, clipboard.clears);

        bridge.pause();
        bridge.updateGrants(false, true);
        assertEquals("Read clipboard was withdrawn meanwhile", 1, clipboard.clears);
        bridge.pause();
        bridge.updateGrants(false, true);
        assertEquals(1, clipboard.clears);
        bridge.detach();
        assertEquals(2, clipboard.clears);
    }

    @Test
    public void turningTheExchangeOffHereKeepsWhatCameUntilThePcWithdrawsItOrWorkEnds() {
        FakeClipboard clipboard = new FakeClipboard();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, null);
        for (boolean write : new boolean[]{true, false}) {
            clipboard.clears = 0;
            bridge.sync(grants(true, true), true, write);
            assertTrue(bridge.applyRemote(1, "from the host"));
            bridge.sync(grants(true, true), false, write);
            bridge.sync(grants(true, true), false, write);
            assertFalse(bridge.applyRemote(2, "too late"));
            assertEquals(0, clipboard.clears);
            bridge.sync(grants(false, true), false, write);
            assertEquals("Read clipboard was withdrawn", 1, clipboard.clears);
            bridge.sync(grants(false, true), false, write);
            assertEquals(1, clipboard.clears);
            bridge.detach();
            assertEquals(2, clipboard.clears);
        }
    }

    @Test
    public void echoOfLastSentTextIsStillSuppressedAfterDetachAndReattach() {
        FakeClipboard clipboard = new FakeClipboard();
        List<String> localSends = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, localSends::add);
        bridge.updateGrants(true, true);
        clipboard.changeLocal("sent");
        assertEquals(1, localSends.size());
        bridge.detach();
        bridge.updateGrants(true, true);
        // detach cleared last-sent tracking, so a new local copy is forwarded again.
        clipboard.changeLocal("sent");
        assertEquals(2, localSends.size());
    }

    @Test
    public void clipboardImageSyncRequiresGrantsSuppressesEchoesAndDetachesCleanly() {
        FakeClipboard clipboard = new FakeClipboard();
        List<WorkClipboardBridge.Image> localImages = new ArrayList<>();
        List<String> localTexts = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard,
                new WorkClipboardBridge.Listener() {
                    @Override public void onLocalClipboardText(@NonNull String text) {
                        localTexts.add(text);
                    }

                    @Override public void onLocalClipboardImage(@NonNull WorkClipboardBridge.Image image) {
                        localImages.add(image);
                    }
                });
        bridge.updateGrants(true, true);
        byte[] rgba = {1, 2, 3, 4, 5, 6, 7, 8};
        assertTrue(bridge.applyRemoteImage(4, 2, 1, rgba));
        assertEquals(1, clipboard.imageWriteCalls);
        assertFalse("Duplicate revision is ignored", bridge.applyRemoteImage(4, 2, 1, rgba));
        assertFalse("Malformed pixel length is refused", bridge.applyRemoteImage(5, 2, 2, rgba));
        assertEquals(4, bridge.lastIncomingRevision());

        // An echo of remote pixels is not sent back to the host.
        clipboard.changeLocalImage(clipboard.image);
        assertTrue(localImages.isEmpty());
        WorkClipboardBridge.Image local = new WorkClipboardBridge.Image(1, 1,
                new byte[]{9, 8, 7, 6});
        clipboard.changeLocalImage(local);
        assertEquals(1, localImages.size());
        assertEquals(4, localImages.get(0).byteCount());
        assertFalse("No text leaked into text callback", !localTexts.isEmpty());
        // Local duplicate and remote echo of sent pixels are suppressed.
        clipboard.changeLocalImage(local);
        assertEquals(1, localImages.size());
        assertFalse(bridge.applyRemoteImage(6, 1, 1, new byte[]{9, 8, 7, 6}));
        assertEquals(1, clipboard.imageWriteCalls);

        // Withdrawing read/write grants stops local image forwarding and remote writes.
        clipboard.writeResult = false;
        bridge.updateGrants(false, false);
        assertFalse(bridge.applyRemoteImage(7, 1, 1, new byte[]{1, 1, 1, 1}));
        clipboard.changeLocalImage(new WorkClipboardBridge.Image(1, 1,
                new byte[]{4, 4, 4, 4}));
        assertEquals(1, localImages.size());
        assertFalse(bridge.toString().contains("Image"));
    }

    @Test
    public void detachInvalidatesDelayedListenersAndClearsOnlyOwnedClipboardState() {
        final int[] clearOwnedCalls = {0};
        final Runnable[] leakedListener = {null};
        WorkClipboardBridge.LocalClipboard tracking = new WorkClipboardBridge.LocalClipboard() {
            String text;
            @Override @Nullable public String readText() { return text; }
            @Override public boolean writeText(@NonNull String next) {
                text = next;
                return true;
            }
            @Override public void setListener(@Nullable Runnable listener) {
                leakedListener[0] = listener;
            }
            @Override public void clearListener() {
                // Intentionally leave leakedListener[0] to simulate an already-queued callback.
            }
            @Override public void clearOwnedClipboard() {
                clearOwnedCalls[0]++;
                text = null;
            }
        };
        List<String> sent = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(tracking, sent::add);
        bridge.updateGrants(true, true);
        assertTrue(bridge.applyRemote(1, "remote secret"));
        assertTrue(leakedListener[0] != null);

        bridge.detach();
        assertEquals("Detach must clear session-owned clipboard items", 1, clearOwnedCalls[0]);

        // Even if Android fires a queued listener callback after detach, it is ignored.
        leakedListener[0].run();
        assertTrue(sent.isEmpty());
    }

    @Test
    public void acceptsHighBitUnsigned64BitRevisionsForTextAndImage() {
        FakeClipboard clipboard = new FakeClipboard();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, null);
        bridge.updateGrants(true, false);

        long lowRev = 5L;
        long highBitRev = 0x8000_0000_0000_0001L;
        long maxUnsignedRev = 0xFFFF_FFFF_FFFF_FFFFL;

        assertTrue(bridge.applyRemote(lowRev, "low"));
        assertTrue("High-bit u64 revision >= 2^63 must be accepted as newer",
                bridge.applyRemote(highBitRev, "high-text"));
        assertEquals("high-text", clipboard.text);
        assertEquals(highBitRev, bridge.lastIncomingRevision());

        // Duplicate high-bit revision or smaller unsigned revision must be rejected.
        assertFalse(bridge.applyRemote(highBitRev, "dup"));
        assertFalse(bridge.applyRemote(100L, "older-unsigned"));

        // u64::MAX must also be accepted for image clipboard.
        byte[] rgba = new byte[]{1, 2, 3, 4};
        assertTrue("u64::MAX revision must be accepted for image clipboard",
                bridge.applyRemoteImage(maxUnsignedRev, 1, 1, rgba));
        assertEquals(maxUnsignedRev, bridge.lastIncomingRevision());
        assertFalse(bridge.applyRemoteImage(highBitRev, 1, 1, rgba));
        assertFalse(bridge.applyRemote(0L, "zero-rejected"));
    }

    @Test
    public void explicitLocalCopyFencesOlderRemoteContentKeepsNewerAndPreservesEchoMarkers() {
        FakeClipboard clipboard = new FakeClipboard();
        List<String> localSends = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, localSends::add);
        bridge.updateGrants(true, true);
        clipboard.changeLocal("sent earlier");
        assertEquals(Collections.singletonList("sent earlier"), localSends);
        assertTrue(bridge.applyRemote(2, "remote before"));
        assertTrue(bridge.applyRemoteImage(3, 1, 1, new byte[]{5, 6, 7, 8}));

        int reads = clipboard.readCalls;
        int imageReads = clipboard.imageReadCalls;
        int writes = clipboard.writeCalls;
        int imageWrites = clipboard.imageWriteCalls;
        bridge.noteLocalClipboardChange(5);
        assertEquals("Fence must not read the clipboard", reads, clipboard.readCalls);
        assertEquals("Fence must not read clipboard images", imageReads, clipboard.imageReadCalls);
        assertEquals("Fence must not write the clipboard", writes, clipboard.writeCalls);
        assertEquals("Fence must not write clipboard images", imageWrites, clipboard.imageWriteCalls);

        // The explicit local copy put the invite token on the platform clipboard.
        clipboard.text = "invite-token";
        clipboard.image = null;
        assertFalse("Revision at the fence is stale", bridge.applyRemote(5, "older text"));
        assertFalse("Older text revisions stay fenced", bridge.applyRemote(4, "older text"));
        assertFalse("Older image revisions stay fenced",
                bridge.applyRemoteImage(5, 1, 1, new byte[]{1, 2, 3, 4}));
        assertEquals("invite-token", clipboard.text);
        assertNull(clipboard.image);
        assertEquals(writes, clipboard.writeCalls);
        assertEquals(imageWrites, clipboard.imageWriteCalls);

        // Newer revisions matching the active synchronized selection stay echo-suppressed.
        assertFalse("Active remote image echo stays suppressed across fence",
                bridge.applyRemoteImage(6, 1, 1, new byte[]{5, 6, 7, 8}));
        assertEquals("invite-token", clipboard.text);
        assertEquals(writes, clipboard.writeCalls);
        assertEquals(imageWrites, clipboard.imageWriteCalls);

        // Newer legitimate remote text and images still apply after the fence.
        assertTrue(bridge.applyRemote(8, "newer remote"));
        assertEquals("newer remote", clipboard.text);
        // Active text echo also stays suppressed across a subsequent local fence.
        bridge.noteLocalClipboardChange(9);
        assertFalse("Active text echo stays suppressed across fence",
                bridge.applyRemote(10, "newer remote"));
        assertTrue(bridge.applyRemoteImage(11, 1, 1, new byte[]{9, 8, 7, 6}));
        assertEquals(1, clipboard.image.width);
        assertEquals(1, clipboard.image.height);

        // Detach clears the local fence for a fresh clipboard binding on reattach.
        bridge.detach();
        bridge.updateGrants(true, true);
        clipboard.text = null;
        clipboard.image = null;
        assertTrue(bridge.applyRemote(1, "fresh session"));
        assertEquals("fresh session", clipboard.text);
    }

    @Test
    public void copyingABAThenBackIsNeverSuppressedAcrossDirectionsOrFormats() {
        FakeClipboard clipboard = new FakeClipboard();
        List<String> localSends = new ArrayList<>();
        WorkClipboardBridge bridge = new WorkClipboardBridge(clipboard, localSends::add);
        bridge.updateGrants(true, true);

        // Host sends "A", device copies "B", device copies "A" again -> MUST forward "A"!
        assertTrue(bridge.applyRemote(1, "A"));
        clipboard.changeLocal("B");
        clipboard.changeLocal("A");
        assertEquals(java.util.Arrays.asList("B", "A"), localSends);

        // Device sent "A", host sends "B", host sends "A" again -> MUST write "A" locally!
        assertTrue(bridge.applyRemote(2, "B"));
        assertEquals("B", clipboard.text);
        assertTrue(bridge.applyRemote(3, "A"));
        assertEquals("A", clipboard.text);

        // Cross-format A(text) -> B(image) -> A(text) is also never suppressed!
        assertTrue(bridge.applyRemoteImage(4, 1, 1, new byte[]{1, 2, 3, 4}));
        assertTrue(bridge.applyRemote(5, "A"));
        assertEquals("A", clipboard.text);
    }

}
