/** Android preset file isolation, compatibility, validation, preview and additive import. */
package com.limelight.backup;

import android.app.Application;
import android.content.Context;
import android.content.SharedPreferences;
import android.preference.PreferenceManager;

import com.limelight.binding.input.pad.PadButtonAction;
import com.limelight.binding.input.pad.PadCustomButton;
import com.limelight.binding.input.pad.PadLayout;
import com.limelight.binding.input.pad.PadNamedPresets;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;

import java.io.File;
import java.io.IOException;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

import static org.junit.Assert.*;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class TouchPresetTransferTest {
    private final char[] password = "test passphrase".toCharArray();
    private Context context;
    private SharedPreferences store;

    @Before
    public void setUp() {
        context = RuntimeEnvironment.getApplication();
        store = context.getSharedPreferences("osc_modern", Context.MODE_PRIVATE);
        store.edit().clear().commit();
    }

    private String encrypt(String payload) throws Exception {
        return BackupCrypto.encrypt(payload.getBytes(StandardCharsets.UTF_8), password, BackupCrypto.MIN_ITERATIONS);
    }

    private String document(String rows) throws Exception {
        return encrypt("{\"touchPresetsV1\":[" + rows + "]}");
    }

    private static String row(String id, String layout) {
        return new JSONArray().put(id).put("Name").put(42).put(layout).put(JSONObject.NULL).toString();
    }

    @Test
    public void roundTripSelectsOnlyLiveRowsAndPreservesOtherStoresAndUndo() throws Exception {
        List<SharedPreferences> others = new ArrayList<>();
        others.add(PreferenceManager.getDefaultSharedPreferences(context));
        for (String name : ClientBackupManager.PROFILE_STORES) others.add(context.getSharedPreferences(name, 0));
        others.add(context.getSharedPreferences("GameTouchLayouts", 0));
        others.add(context.getSharedPreferences(ClientBackupManager.SYNC_PREFS, 0));
        for (SharedPreferences other : others) other.edit().putString("private", "secret").commit();
        File identity = new File(context.getFilesDir(), "identity.json");
        Files.write(identity.toPath(), "secret".getBytes(StandardCharsets.UTF_8));
        PadNamedPresets.Entry deleted = PadNamedPresets.create(store, "secret-trash", true, new PadLayout());
        PadNamedPresets.delete(store, deleted.id);
        PadNamedPresets.Entry a = PadNamedPresets.create(store, "Alpha", false, new PadLayout());
        PadNamedPresets.Entry b = PadNamedPresets.create(store, "Beta", true, new PadLayout(), new PadLayout());
        PadNamedPresets.bindToGame(store, "secret-game", a.id);
        PadNamedPresets.bindToGameController(store, "secret-game", "secret-device", b.id);
        store.edit().putString("landscape", "secret-active")
                .putString("preset:portrait:orphan", "secret-orphan")
                .putString(PadNamedPresets.versionKey(a.id, 0), "secret-history").commit();

        PadLayout layout = new PadLayout();
        PadCustomButton button = PadCustomButton.switchLayout("swap", b.id, false, "β", .3f, .4f);
        button.secondary = PadButtonAction.switchLayout(a.id, true);
        layout.addCustomButton(button);
        PadNamedPresets.save(store, a.id, a.name, false, layout);
        Map<String, ?> before = store.getAll();
        String encrypted = TouchPresetTransfer.export(store, password);
        String payload = new String(BackupCrypto.decrypt(encrypted, password), StandardCharsets.UTF_8);
        assertFalse(encrypted.contains("Alpha"));
        assertFalse(payload.contains("secret"));
        JSONObject root = new JSONObject(payload);
        assertEquals(1, root.length());
        JSONArray rows = root.getJSONArray("touchPresetsV1");
        assertEquals(2, rows.length());
        assertTrue(rows.getJSONArray(0).isNull(3));
        assertEquals(layout.serialize(), rows.getJSONArray(0).getString(4));

        TouchPresetTransfer.Preview preview = TouchPresetTransfer.prepare(store, encrypted, password);
        assertEquals(before, store.getAll());
        assertEquals("Alpha → Alpha (2)\nBeta → Beta (2)", preview.summary());
        preview.apply(store);
        PadNamedPresets.Entry copy = PadNamedPresets.findByName(store, "Alpha (2)");
        PadNamedPresets.Entry target = PadNamedPresets.findByName(store, "Beta (2)");
        assertNotEquals(a.id, copy.id);
        assertNotEquals(b.id, target.id);
        assertFalse(copy.hasLandscape);
        assertTrue(copy.hasPortrait && target.hasLandscape && target.hasPortrait);
        assertEquals(PadNamedPresets.meta(store, a.id).updatedAtMs, copy.updatedAtMs);
        PadCustomButton imported = PadNamedPresets.readLayout(store, copy.id, false).customButton("swap");
        assertEquals(target.id, imported.switchPresetId);
        assertFalse(imported.switchToggleBack);
        assertEquals(copy.id, imported.secondary.targetPresetId);
        assertTrue(imported.secondary.toggleBack);
        assertEquals(before.size() + 5, store.getAll().size());
        assertTrue(store.getAll().entrySet().containsAll(before.entrySet()));
        for (SharedPreferences other : others) assertEquals("secret", other.getString("private", null));
        assertEquals("secret", new String(Files.readAllBytes(identity.toPath()), StandardCharsets.UTF_8));
        assertEquals(deleted.id, PadNamedPresets.restoreLastDeleted(store).id);
    }

    @Test
    public void fullAndPresetFilesRejectEachOtherAndWrongPasswordDoesNotWrite() throws Exception {
        PadNamedPresets.create(store, "A", true, new PadLayout());
        Map<String, ?> before = store.getAll();
        ClientBackupManager manager = new ClientBackupManager(context);
        String full = manager.exportEncrypted(password, false, BackupCrypto.MIN_ITERATIONS);
        String presets = TouchPresetTransfer.export(store, password);
        assertThrows(BackupCrypto.InvalidBackupFormatException.class,
                () -> manager.restoreEncrypted(presets, password, false));
        assertThrows(IOException.class, () -> TouchPresetTransfer.prepare(store, full, password));
        assertThrows(BackupCrypto.BackupDecryptionException.class,
                () -> TouchPresetTransfer.prepare(store, presets, "wrong".toCharArray()));
        assertEquals(before, store.getAll());
        store.edit().clear().commit();
        manager.restoreEncrypted(full, password, false);
        assertEquals(before, store.getAll());
    }

    @Test
    public void malformedOrOverLimitDocumentsNeverWriteEvenAfterAValidRow() throws Exception {
        String good = row("good", "v1");
        for (String bad : new String[]{good, row("../id", "v1"), row("next", "v3"), row("next", "v1|"),
                row("next", "v1|kbm=broken"), row("next", "v1|A,NaN,0,1,100,0"),
                row("next", "v1|LB,-,-,1.000,200,0"), row("next", "v1|glyph=bogus"),
                row("next", "v1" + "x".repeat(TouchPresetTransfer.MAX_LAYOUT)),
                "[\"id\",\"N\",1,null,null]", "[\"id\",42,1,null,\"v1\"]",
                "[\"id\",\"N\",\"1\",null,\"v1\"]", "[\"id\",\"N\",1,null,\"v1\",0]"}) {
            String file = document(good + "," + bad);
            assertThrows(IOException.class, () -> TouchPresetTransfer.prepare(store, file, password));
        }
        String both = encrypt("{\"touchPresetsV1\":[" + good + "],\"schemaVersion\":1,\"sections\":{}}");
        assertThrows(IOException.class, () -> TouchPresetTransfer.prepare(store, both, password));
        assertThrows(IOException.class, () -> TouchPresetTransfer.prepare(store, document(""), password));
        assertThrows(IOException.class, () -> TouchPresetTransfer.prepare(store,
                "x".repeat(ClientBackupManager.MAX_BACKUP_FILE_BYTES + 1), password));
        assertTrue(store.getAll().isEmpty());
        assertThrows(IOException.class, () -> TouchPresetTransfer.export(store, password));
        List<String> rows = new ArrayList<>();
        for (int i = 0; i <= TouchPresetTransfer.MAX_PRESETS; i++) {
            rows.add(row("preset" + i, "v1"));
            PadNamedPresets.create(store, "preset" + i, true, new PadLayout());
        }
        String tooMany = document(String.join(",", rows));
        assertThrows(IOException.class, () -> TouchPresetTransfer.prepare(store, tooMany, password));
        assertThrows(IOException.class, () -> TouchPresetTransfer.export(store, password));
    }

    @Test
    public void missingSwitchTargetCannotBindToLocalPresetOrLeavePartialImport() throws Exception {
        PadNamedPresets.create(store, "Local", true, new PadLayout());
        PadLayout layout = new PadLayout();
        PadCustomButton button = PadCustomButton.key("key", 65, "A", .5f, .5f);
        button.secondary = PadButtonAction.switchLayout("local", true);
        layout.addCustomButton(button);
        String file = document(row("first", "v1") + "," + row("second", layout.serialize()));
        assertEquals("local", assertThrows(TouchPresetTransfer.MissingTarget.class,
                () -> TouchPresetTransfer.prepare(store, file, password)).getMessage());
        assertEquals(1, PadNamedPresets.list(store).size());
        button.setSwitchLayout("missing", false);
        PadNamedPresets.create(store, "Broken", true, layout);
        assertEquals("missing", assertThrows(TouchPresetTransfer.MissingTarget.class,
                () -> TouchPresetTransfer.export(store, password)).getMessage());
    }

    @Test
    public void strictEncodingAndExportLimits() throws Exception {
        byte[] raw = ("{\"touchPresetsV1\":[" + row("first", "v1") + "]}").getBytes(StandardCharsets.UTF_8);
        raw[new String(raw, StandardCharsets.UTF_8).indexOf("Name")] = (byte) 0xff;
        String invalidUtf8 = BackupCrypto.encrypt(raw, password, BackupCrypto.MIN_ITERATIONS);
        assertThrows(IOException.class, () -> TouchPresetTransfer.prepare(store, invalidUtf8, password));
        PadLayout layout = new PadLayout();
        layout.addCustomButton(PadCustomButton.key("one", 65, "a|b", .3f, .5f));
        String badEscape = layout.serialize().replace("%7C", "%FF");
        assertThrows(IOException.class, () -> TouchPresetTransfer.prepare(store,
                document(row("first", badEscape)), password));
        PadNamedPresets.Entry a = PadNamedPresets.create(store, "Alpha", true, layout);
        store.edit().putString(PadNamedPresets.layoutKey(a.id, true),
                "v1" + "|".repeat(TouchPresetTransfer.MAX_LAYOUT)).commit();
        assertThrows(IOException.class, () -> TouchPresetTransfer.export(store, password));
    }

    @Test
    public void oneEditorAndDiskFailureReported() throws Exception {
        String file = document(row("one", "v1") + "," + row("two", "v1"));
        TouchPresetTransfer.Preview preview = TouchPresetTransfer.prepare(store, file, password);
        List<String> operations = new ArrayList<>();
        SharedPreferences failing = (SharedPreferences) Proxy.newProxyInstance(getClass().getClassLoader(),
                new Class<?>[]{SharedPreferences.class}, (proxy, method, args) -> {
                    if (!method.getName().equals("edit")) return method.invoke(store, args);
                    operations.add("edit");
                    return Proxy.newProxyInstance(getClass().getClassLoader(),
                            new Class<?>[]{SharedPreferences.Editor.class}, (editor, action, values) -> {
                                operations.add(action.getName());
                                return action.getName().equals("commit") ? false : editor;
                            });
                });
        assertThrows(IOException.class, () -> preview.apply(failing));
        assertEquals(List.of("edit", "putString", "putString", "putString", "putString", "commit"), operations);
    }

    @Test
    public void cancellationAndConflictsAfterPreviewLeaveDestinationIntact() throws Exception {
        String file = document(row("new", "v2"));
        TouchPresetTransfer.Preview preview = TouchPresetTransfer.prepare(store, file, password);
        try (var controller = Robolectric.buildActivity(BackupSyncActivity.class).setup()) {
            controller.get().showPresetPreview(preview);
            ShadowDialog.getLatestDialog().cancel();
        }
        assertTrue(store.getAll().isEmpty());
        PadNamedPresets.create(store, "NAME", false, new PadLayout());
        Map<String, ?> before = store.getAll();
        assertThrows(IOException.class, () -> preview.apply(store));
        assertEquals(before, store.getAll());
        TouchPresetTransfer.Preview fresh = TouchPresetTransfer.prepare(store, file, password);
        fresh.apply(store);
        assertThrows(IOException.class, () -> fresh.apply(store));
        assertEquals(2, PadNamedPresets.list(store).size());
    }
}
