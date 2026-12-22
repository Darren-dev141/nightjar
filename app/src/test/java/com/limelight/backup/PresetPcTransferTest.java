/** Paired-PC preset actions, from the native permission decision to the ordinary password and preview dialogs. */
package com.limelight.backup;

import android.app.Activity;
import android.app.Application;
import android.content.DialogInterface;
import android.content.Intent;
import android.net.Uri;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.TextView;

import androidx.appcompat.app.AlertDialog;

import com.limelight.R;
import com.limelight.binding.input.pad.PadLayout;
import com.limelight.binding.input.pad.PadNamedPresets;
import com.limelight.files.FileRow;
import com.limelight.files.FileTransferActivity;
import com.limelight.files.FileTransferEngine;
import com.limelight.files.RunningTransfers;
import com.limelight.nativeapi.HostEndpoint;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.jni.FileTransferBridge;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;
import org.robolectric.shadows.ShadowToast;
import org.robolectric.util.ReflectionHelpers;

import java.io.File;
import java.io.IOException;
import java.util.List;

import static org.junit.Assert.*;
import static org.robolectric.Shadows.shadowOf;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class PresetPcTransferTest {
    private final ComputerDetails pc = NativeApiFixtures.nativeHost("pc", "PC", true);
    private HostEndpoint host = NativeApiFixtures.endpoint(pc, "client", NativeApiFixtures.crypto());
    private ActivityController<BackupSyncActivity> screen;
    private BackupSyncActivity activity;
    private PresetDocument document;
    private PresetPcTransfer attempt;
    private final Files files = new Files();
    private boolean upload;
    private boolean download;
    private int checks;
    private String serverId = "pc";

    /** Only the queued row is simulated. The test delivers the bytes and terminal snapshots independently. */
    private static class Files implements FileTransferEngine {
        long size = 5;
        int lists;
        int modified;
        String name;
        long queued;
        int destroyed;

        @Override public String list(HostEndpoint host) {
            lists++;
            return "{\"ok\":{\"folder\":\"Files\",\"free_bytes\":999,\"max_file_bytes\":999,\"files\":["
                    + "{\"name\":\"settings.json\",\"size\":5,\"modified_unix_ms\":1},"
                    + "{\"name\":\"Backup.NJPRESETS\",\"size\":" + size + ",\"modified_unix_ms\":" + modified + "}]}}";
        }
        @Override public long create() { return 1; }
        @Override public void destroy(long handle) { destroyed++; }
        @Override public long queueUpload(long handle, String name, long size) {
            this.name = name;
            queued = size;
            return 7;
        }
        @Override public long queueDownload(long handle, String name, String localName, long size) {
            assertEquals(TouchPresetTransfer.FILENAME, localName);
            return queueUpload(handle, name, size);
        }
        @Override public boolean cancel(long handle, long id) { return false; }
        @Override public void cancelAll(long handle) {}
        @Override public boolean retry(long handle, long id) { return false; }
        @Override public void clearFinished(long handle) {}
        @Override public String snapshot(long handle) { return "[]"; }
        @Override public String startNext(long handle) { return "[]"; }
        @Override public String run(long handle, long id, HostEndpoint host, int fd, FileTransferBridge.Progress p) {
            throw new AssertionError();
        }

        List<FileRow> terminal(int id, boolean upload, String state) {
            return FileRow.parse("[{\"id\":" + id + ",\"direction\":\"" + (upload ? "upload" : "download")
                    + "\",\"state\":\"" + state + "\",\"name\":\"" + name + "\",\"local_name\":\"local\",\"size\":"
                    + queued + ",\"done\":" + queued + ",\"saved_name\":\"nightjar-touch (1).njpresets\"}]");
        }
    }

    @Before public void setup() {
        screen = Robolectric.buildActivity(BackupSyncActivity.class).setup();
        activity = screen.get();
        document = PresetDocument.create(activity);
    }

    @After public void cleanup() {
        if (attempt != null) attempt.close();
        screen.close();
    }

    private void select(long bytes) {
        attempt = new PresetPcTransfer(activity, Runnable::run, files, (endpoint, op, arg) -> {
            assertEquals("files.capabilities", op);
            checks++;
            return NativeApiFixtures.ok("{\"api_version\":1,\"host\":{\"name\":\"PC\",\"version\":\"3.0.0\","
                    + "\"unique_id\":\"" + serverId + "\"},\"features\":[\"files.upload\",\"files.download\"],"
                    + "\"permissions\":{\"list\":true,\"view\":true,\"launch\":true,\"host_control\":false,"
                    + "\"file_upload\":" + upload + ",\"file_download\":" + download + "}}");
        }, document, bytes);
        attempt.select(() -> host, pc);
        idle();
    }

    private static void idle() {
        shadowOf(Looper.getMainLooper()).idle();
    }

    private static AlertDialog dialog() {
        return (AlertDialog) ShadowDialog.getLatestDialog();
    }

    private static void confirm() {
        dialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick();
        idle();
    }

    private void choose() {
        files.name = null;
        download = true;
        select(0);
        assertEquals(1, dialog().getListView().getCount());
        dialog().getListView().performItemClick(null, 0, 0);
        idle();
        assertNull(files.name);
    }

    private void message(int id) {
        assertEquals(activity.getString(id), ((TextView) dialog().findViewById(android.R.id.message)).getText().toString());
    }

    @Test public void unavailableAndDeniedNeverListOrQueue() throws Exception {
        new PresetPcTransfer(activity, Runnable::run, null, null, document, 0).start();
        message(R.string.files_no_library);
        select(0);
        message(R.string.files_no_download_permission);
        select(document.write("bytes"));
        message(R.string.files_no_upload_permission);
        assertEquals(0, files.lists);
        assertNull(files.name);
        assertThrows(IOException.class, () -> document.consume(0));
    }

    @Test public void uploadOnlyUsesGeneratedNameAndShowsActualCollisionName() throws Exception {
        upload = true;
        select(document.write("bytes"));
        assertEquals(0, files.lists);
        assertEquals(TouchPresetTransfer.FILENAME, files.name);
        assertEquals(5, files.queued);
        attempt.onTransfersChanged(files.terminal(7, true, "done"));
        assertEquals(activity.getString(R.string.files_sent_as, "nightjar-touch (1).njpresets"),
                ShadowToast.getTextOfLatestToast());
        assertThrows(IOException.class, () -> document.consume(0));
    }

    @Test public void colocatedPcUsesRegistryKeyForSelectionAndRawServerIdForGrants() throws Exception {
        pc.uuid = "pc#48989";
        pc.serverId = "pc";
        host = NativeApiFixtures.endpoint(pc, "client", NativeApiFixtures.crypto());
        upload = download = true;
        serverId = pc.uuid;
        select(0);
        message(R.string.files_offline);
        assertEquals(0, files.lists);
        serverId = pc.serverId();
        select(document.write("bytes"));
        assertEquals(TouchPresetTransfer.FILENAME, files.name);
        assertEquals(5, files.queued);
    }

    @Test public void grantsFromAnotherServerNeverAuthorizeListingOrTransfers() throws Exception {
        upload = download = true;
        serverId = "other";
        select(document.write("bytes"));
        message(R.string.files_offline);
        select(0);
        message(R.string.files_offline);
        assertEquals(0, files.lists);
        assertNull(files.name);
        serverId = "pc";
        choose();
        serverId = "other";
        confirm();
        message(R.string.files_offline);
        assertEquals(1, files.lists);
        assertNull(files.name);
    }

    @Test public void oversizedAndUnsafeFilesNeverQueue() {
        assertFalse(PresetPcTransfer.preset("../test.njpresets"));
        assertFalse(PresetPcTransfer.preset("a.njpresets.json"));
        files.size = ClientBackupManager.MAX_BACKUP_FILE_BYTES + 1L;
        choose();
        message(R.string.backup_file_too_large);
        assertEquals(1, files.lists);
    }

    @Test public void stalePairingAndChangedFileAndRevokedGrantRequireNewSelection() {
        choose();
        files.modified++;
        confirm();
        message(R.string.files_problem_not_found);
        assertNull(files.name);
        choose();
        download = false;
        confirm();
        message(R.string.files_no_download_permission);
        assertNull(files.name);
        choose();
        host = NativeApiFixtures.endpoint(pc, "changed", NativeApiFixtures.crypto());
        confirm();
        message(R.string.files_offline);
        assertEquals(5, checks);
        assertNull(files.name);
    }

    @Test public void cancellationAndShortOrFailedDownloadsDiscardBytesEvenOnLateDone() throws Exception {
        for (String end : List.of("cancelled", "failed", "done")) {
            choose();
            confirm();
            document.write("few");
            if (end.equals("cancelled")) {
                dialog().cancel();
                idle();
            } else {
                attempt.onTransfersChanged(files.terminal(7, false, end));
            }
            attempt.onTransfersChanged(files.terminal(7, false, "done"));
            idle();
            assertThrows(IOException.class, () -> document.consume(0));
        }
        assertEquals(3, files.destroyed);
    }

    @Test public void wrongNameAndRecreationRejectCompletion() throws Exception {
        choose();
        confirm();
        files.name = "different.njpresets";
        document.write("bytes");
        attempt.onTransfersChanged(files.terminal(7, false, "done"));
        message(R.string.touch_presets_invalid);
        assertThrows(IOException.class, () -> document.consume(0));
        choose();
        confirm();
        document.write("bytes");
        ReflectionHelpers.setField(activity, "transfer", attempt);
        screen.recreate();
        attempt.onTransfersChanged(files.terminal(7, false, "done"));
        idle();
        assertEquals(2, files.destroyed);
        assertThrows(IOException.class, () -> document.consume(0));
    }

    @Test public void heldFilesAreNeverReplacedOrCancelled() throws Exception {
        var held = new FileTransferActivity.TransferWork(activity.getApplication());
        ReflectionHelpers.setField(held, "uuid", "other");
        ReflectionHelpers.setStaticField(RunningTransfers.class, "held", held);
        try {
            attempt = new PresetPcTransfer(activity, Runnable::run, files, null, document, document.write("bytes"));
            attempt.start();
            message(R.string.files_problem_busy);
            assertEquals("other", RunningTransfers.pcUuid());
            assertNull(files.name);
            assertThrows(IOException.class, () -> document.consume(0));
        } finally {
            ReflectionHelpers.setStaticField(RunningTransfers.class, "held", null);
        }
    }

    @Test public void attachedShareStartingBeforeOrAfterSelectionBlocksTransfer() throws Exception {
        var keeper = new FileTransferActivity.Keeper();
        var work = new FileTransferActivity.TransferWork(activity.getApplication());
        ReflectionHelpers.setField(keeper, "work", work);
        try {
            ReflectionHelpers.setField(work, "pendingDescribes", 1);
            attempt = new PresetPcTransfer(activity, Runnable::run, files, null, document, document.write("bytes"));
            attempt.start();
            message(R.string.files_problem_busy);
            assertNull(RunningTransfers.pcUuid());
            ReflectionHelpers.setField(work, "pendingDescribes", 0);
            assertFalse(RunningTransfers.busy());
            choose();
            ReflectionHelpers.setField(work, "pendingDescribes", 1);
            confirm();
            message(R.string.files_problem_busy);
            assertNull(files.name);
        } finally {
            ReflectionHelpers.setField(work, "pendingDescribes", 0);
            ReflectionHelpers.callInstanceMethod(keeper, "onCleared");
        }
        assertFalse(RunningTransfers.busy());
    }

    @Test public void savedTokenSurvivesRecreationAndPickerConsumesOrDiscardsIt() throws Exception {
        assertNull(PresetDocument.restore(activity, "../identity.json"));
        assertThrows(IOException.class, () -> document.write("x".repeat(ClientBackupManager.MAX_BACKUP_FILE_BYTES + 1)));
        for (boolean save : List.of(true, false)) {
            document = PresetDocument.create(activity);
            String encrypted = "ciphertext";
            document.write(encrypted);
            ReflectionHelpers.setField(activity, "pendingExport", document);
            screen.recreate();
            activity = screen.get();
            PresetDocument restored = ReflectionHelpers.getField(activity, "pendingExport");
            assertNotSame(document, restored);
            assertEquals(document.token, restored.token);
            File destination = File.createTempFile("export", ".njpresets", activity.getCacheDir());
            int request = ReflectionHelpers.getStaticField(BackupSyncActivity.class, "REQ_EXPORT_PRESETS");
            activity.onActivityResult(request, save ? Activity.RESULT_OK : Activity.RESULT_CANCELED,
                    new Intent().setData(Uri.fromFile(destination)));
            drainIo();
            assertEquals(save ? encrypted : "", java.nio.file.Files.readString(destination.toPath()));
            assertThrows(IOException.class, () -> document.consume(0));
            assertTrue(destination.delete());
        }
    }

    private void drainIo() throws Exception {
        java.util.concurrent.ExecutorService worker = ReflectionHelpers.getField(activity, "ioExecutor");
        worker.submit(() -> {}).get(10, java.util.concurrent.TimeUnit.SECONDS);
        idle();
    }

    /** The screen goes dark and comes back: the dialog is still there. */
    private AlertDialog darkAndBack() {
        AlertDialog open = dialog();
        screen.pause().stop();
        idle();
        assertTrue(open.isShowing());
        screen.restart().resume();
        idle();
        assertTrue(open.isShowing());
        assertSame(open, dialog());
        return open;
    }

    /** A click still queued when its dialog closes does nothing. */
    private void cancelAndReplayPositive() throws Exception {
        AlertDialog stale = dialog();
        var positive = stale.getButton(DialogInterface.BUTTON_POSITIVE);
        stale.cancel();
        idle();
        assertFalse(stale.isShowing());
        positive.performClick();
        idle();
        drainIo();
        assertSame(stale, dialog());
    }

    @Test public void dismissedPresetPromptsIgnoreALateClick() throws Exception {
        activity.unlockPresets("unused");
        cancelAndReplayPositive();
        PadNamedPresets.create(PadNamedPresets.store(activity), "Alpha", true, new PadLayout());
        var export = new java.util.ArrayList<View>();
        activity.getWindow().getDecorView().findViewsWithText(export,
                activity.getString(R.string.touch_presets_export), View.FIND_VIEWS_WITH_TEXT);
        assertEquals(1, export.size());
        export.get(0).performClick();
        password(dialog().getWindow().getDecorView()).setText("no match");
        cancelAndReplayPositive();
    }

    @Test public void aDarkScreenKeepsTheUnlockPromptAndThePreview() throws Exception {
        var store = PadNamedPresets.store(activity);
        PadNamedPresets.create(store, "Alpha", true, new PadLayout());
        String encrypted = TouchPresetTransfer.export(store, "password".toCharArray());
        store.edit().clear().commit();
        activity.unlockPresets(encrypted);
        password(dialog().getWindow().getDecorView()).setText("password");
        AlertDialog unlock = darkAndBack();
        assertEquals("password", password(unlock.getWindow().getDecorView()).getText().toString());
        confirm();
        drainIo();
        assertNotSame(unlock, dialog());
        darkAndBack();
        cancelAndReplayPositive();
        assertTrue("an old click imports nothing", store.getAll().isEmpty());
        activity.showPresetPreview(TouchPresetTransfer.prepare(store, encrypted, "password".toCharArray()));
        darkAndBack();
        confirm();
        drainIo();
        assertFalse(store.getAll().isEmpty());
    }

    @Test public void aDarkScreenLetsADownloadFinishAndAsksForItsPassword() throws Exception {
        choose();
        confirm();
        ReflectionHelpers.setField(activity, "transfer", attempt);
        AlertDialog progress = dialog();
        screen.pause().stop();
        idle();
        assertTrue(progress.isShowing());
        assertEquals(0, files.destroyed);
        document.write("bytes");
        attempt.onTransfersChanged(files.terminal(7, false, "done"));
        idle();
        screen.restart().resume();
        idle();
        assertFalse(progress.isShowing());
        assertTrue(dialog().isShowing());
        assertNotNull(password(dialog().getWindow().getDecorView()));
    }

    @Test public void anUploadThatEndsOnADarkScreenIsToldAboutAfterwards() throws Exception {
        upload = true;
        select(document.write("bytes"));
        ReflectionHelpers.setField(activity, "transfer", attempt);
        ShadowToast.reset();
        screen.pause().stop();
        attempt.onTransfersChanged(files.terminal(7, true, "done"));
        idle();
        assertNull(ShadowToast.getLatestToast());
        screen.restart().resume();
        assertEquals(activity.getString(R.string.files_sent_as, "nightjar-touch (1).njpresets"),
                ShadowToast.getTextOfLatestToast());
    }

    /** PCs are looked for only while their list can be seen, and another screen's search is never stopped. */
    @Test public void thePcSearchWaitsWithTheScreen() {
        List<String> calls = new java.util.ArrayList<>();
        var service = new com.limelight.computers.ComputerManagerService();
        var binder = service.new ComputerManagerBinder() {
            @Override public boolean waitForReady() { return true; }
            @Override public void startPolling(com.limelight.computers.ComputerManagerListener listener) { calls.add("start"); }
            @Override public void stopPolling() { calls.add("stop"); }
        };
        var picker = new com.limelight.files.FilePcPicker(activity, Runnable::run, () -> {});
        picker.show(R.string.touch_presets_from_pc, chosen -> {});
        picker.onServiceConnected(null, binder);
        assertEquals(List.of("start"), calls);
        picker.pause();
        picker.pause();
        assertEquals(List.of("start", "stop"), calls);
        picker.resume();
        assertEquals(List.of("start", "stop", "start"), calls);
        picker.pause();
        picker.close();
        picker.resume();
        assertEquals(List.of("start", "stop", "start", "stop"), calls);
    }

    private static EditText password(View view) {
        if (view instanceof EditText) return (EditText) view;
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                EditText child = password(group.getChildAt(i));
                if (child != null) return child;
            }
        }
        return null;
    }

    @Test public void onlyOneMatchingCompletionPromptsThenPreviewsWithoutImport() throws Exception {
        var store = PadNamedPresets.store(activity);
        PadNamedPresets.create(store, "Alpha", true, new PadLayout());
        String encrypted = TouchPresetTransfer.export(store, "password".toCharArray());
        store.edit().clear().putString("unrelated", "untouched").commit();
        var original = store.getAll();
        files.size = encrypted.getBytes(java.nio.charset.StandardCharsets.UTF_8).length;
        choose();
        confirm();
        assertEquals(2, checks);
        assertEquals(2, files.lists);
        assertEquals(files.size, files.queued);
        assertEquals("Backup.NJPRESETS", files.name);
        document.write(encrypted);
        attempt.onTransfersChanged(files.terminal(8, false, "done"));
        assertEquals(0, files.destroyed);
        attempt.onTransfersChanged(files.terminal(7, false, "done"));
        attempt.onTransfersChanged(files.terminal(7, false, "done"));
        idle();
        assertEquals(1, files.destroyed);
        assertThrows(IOException.class, () -> document.consume(0));
        AlertDialog unlock = dialog();
        password(unlock.getWindow().getDecorView()).setText("password");
        confirm();
        drainIo();
        assertTrue(((TextView) dialog().findViewById(android.R.id.message)).getText().toString().contains("Alpha"));
        dialog().cancel();
        idle();
        assertEquals(original, store.getAll());
        assertFalse(unlock.isShowing());
    }

    /** Closing the dialog over a typing mistake would lose the entry and the file chosen before it. */
    @Test public void aMistypedNewPasswordIsCorrectedInItsDialog() throws Exception {
        PadNamedPresets.create(PadNamedPresets.store(activity), "Alpha", true, new PadLayout());
        var export = new java.util.ArrayList<View>();
        activity.getWindow().getDecorView().findViewsWithText(export,
                activity.getString(R.string.touch_presets_export), View.FIND_VIEWS_WITH_TEXT);
        export.get(0).performClick();
        idle();
        AlertDialog ask = dialog();
        EditText first = password(ask.getWindow().getDecorView());
        EditText second = (EditText) ((ViewGroup) first.getParent()).getChildAt(1);
        confirm();
        assertEquals(activity.getString(R.string.backup_password_empty), first.getError());
        first.setText("password");
        second.setText("passwort");
        confirm();
        assertSame(ask, dialog());
        assertTrue(ask.isShowing());
        assertEquals("password", first.getText().toString());
        assertEquals(activity.getString(R.string.backup_password_mismatch), second.getError());
        second.setText("password");
        confirm();
        assertFalse(ask.isShowing());
        drainIo();
    }

    /** The presets a PC sent are gone from the cache by now: another try must not need them sent again. */
    @Test public void aWrongPasswordAsksAgainForTheSamePresets() throws Exception {
        var store = PadNamedPresets.store(activity);
        PadNamedPresets.create(store, "Alpha", true, new PadLayout());
        String encrypted = TouchPresetTransfer.export(store, "password".toCharArray());
        activity.unlockPresets(encrypted);
        AlertDialog first = dialog();
        password(first.getWindow().getDecorView()).setText("wrong");
        confirm();
        drainIo();
        assertFalse(first.isShowing());
        assertEquals(activity.getString(R.string.backup_wrong_password),
                ((TextView) dialog().findViewById(android.R.id.message)).getText().toString());
        AlertDialog again = ReflectionHelpers.getField(activity, "presetDialog");
        assertTrue(again.isShowing());
        password(again.getWindow().getDecorView()).setText("password");
        again.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
        idle();
        drainIo();
        assertTrue(((TextView) dialog().findViewById(android.R.id.message)).getText().toString().contains("Alpha"));
    }

    private void pressBackup() {
        var backup = new java.util.ArrayList<View>();
        activity.getWindow().getDecorView().findViewsWithText(backup,
                activity.getString(R.string.backup_export_button), View.FIND_VIEWS_WITH_TEXT);
        assertEquals(1, backup.size());
        backup.get(0).performClick();
        idle();
    }

    /** The document picker must not open above the PIN screen: whoever holds the device could make a file without the PIN. */
    @Test public void aBackupWaitsForThePin() throws Exception {
        com.limelight.pin.PinGate.resetForTests();
        com.limelight.pin.PinStore.clearForTests(activity);
        try {
            pressBackup();
            EditText first = password(dialog().getWindow().getDecorView());
            first.setText("password");
            ((EditText) ((ViewGroup) first.getParent()).getChildAt(1)).setText("password");
            screen.pause().stop();
            confirm();
            drainIo();
            var store = new com.limelight.pin.PinStore(activity);
            store.setPin("2468".getBytes(java.nio.charset.StandardCharsets.US_ASCII));
            store.setMode(com.limelight.pin.PinStore.Mode.APP);
            screen.restart().resume();
            idle();
            assertNull("the PIN comes first", shadowOf(activity).getNextStartedActivityForResult());
            screen.pause().stop();
            com.limelight.pin.PinGate.unlockApp();
            screen.restart().resume();
            assertEquals(Intent.ACTION_CREATE_DOCUMENT,
                    shadowOf(activity).getNextStartedActivityForResult().intent.getAction());
        } finally {
            com.limelight.pin.PinGate.resetForTests();
            com.limelight.pin.PinStore.clearForTests(activity);
        }
    }

    /** Choosing the document creates it, so the password comes first: Cancel leaves no empty file behind. */
    @Test public void aBackupIsLockedBeforeItsDocumentIsMade() throws Exception {
        pressBackup();
        dialog().cancel();
        idle();
        drainIo();
        assertNull(shadowOf(activity).getNextStartedActivityForResult());

        pressBackup();
        EditText first = password(dialog().getWindow().getDecorView());
        first.setText("password");
        ((EditText) ((ViewGroup) first.getParent()).getChildAt(1)).setText("password");
        screen.pause().stop();
        confirm();
        drainIo();
        assertNull("nothing opens over the app in front", shadowOf(activity).getNextStartedActivityForResult());
        screen.restart().resume();
        var picker = shadowOf(activity).getNextStartedActivityForResult();
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, picker.intent.getAction());
        File destination = File.createTempFile("backup", ".njbackup", activity.getCacheDir());
        activity.onActivityResult(picker.requestCode, Activity.RESULT_OK, new Intent().setData(Uri.fromFile(destination)));
        drainIo();
        new ClientBackupManager(activity).prepareRestore(java.nio.file.Files.readString(destination.toPath()),
                "password".toCharArray()).clear();
        assertTrue(destination.delete());
    }

    private static boolean scrolls(View view) {
        for (android.view.ViewParent at = view.getParent(); at != null; at = at.getParent()) {
            if (at instanceof android.widget.ScrollView) return true;
        }
        return false;
    }

    /** Held sideways or with a large font the backup dialogs are taller than the screen. */
    @Test public void theLastRowOfABackupDialogCanBeReached() throws Exception {
        pressBackup();
        assertTrue(scrolls(password(dialog().getWindow().getDecorView())));
        dialog().cancel();

        ClientBackupManager manager = new ClientBackupManager(activity);
        java.nio.file.Files.write(new File(activity.getFilesDir(), "identity.json").toPath(), "{}".getBytes());
        ClientBackupManager.PreparedRestore restore = manager.prepareRestore(
                manager.exportEncrypted("password".toCharArray(), true), "password".toCharArray());
        ReflectionHelpers.callInstanceMethod(activity, "showPreApplyPreviewDialog",
                ReflectionHelpers.ClassParameter.from(ClientBackupManager.PreparedRestore.class, restore));
        idle();
        var keys = new java.util.ArrayList<View>();
        dialog().getWindow().getDecorView().findViewsWithText(keys,
                activity.getString(R.string.backup_restore_include_keys_opt_in), View.FIND_VIEWS_WITH_TEXT);
        assertEquals(1, keys.size());
        assertTrue(scrolls(keys.get(0)));
        dialog().cancel();
        idle();
    }
}
