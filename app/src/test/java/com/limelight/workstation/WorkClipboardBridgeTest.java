/** Offline tests for Work clipboard grants, revision/echo suppression and immediate detach. */
package com.limelight.workstation;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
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
}
