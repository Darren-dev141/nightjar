/** Files of nested brackets must be refused before {@code org.json} recurses into them. */
package com.limelight.utils;

import android.app.Application;

import com.limelight.backup.BackupCrypto;
import com.limelight.binding.input.KeyboardShortcuts;
import com.limelight.binding.input.TouchLayout;
import com.limelight.binding.input.TouchLayoutImport;

import org.json.JSONException;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.nio.charset.StandardCharsets;

import static org.junit.Assert.*;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class)
public class ImportedJsonTest {
    /** Shallow enough that every org.json reads it, so only the bound refuses it. */
    private static final String DEEP = nested(300);

    private static String nested(int depth) {
        return "[".repeat(depth) + "]".repeat(depth);
    }

    @Test public void everyImporterRefusesADeepFile() throws Exception {
        String shortcuts = "{\"data\":[],\"x\":" + DEEP + "}";
        assertThrows(IllegalArgumentException.class, () -> KeyboardShortcuts.parse(shortcuts));

        String layout = "{\"version\":1,\"buttons\":[],\"x\":" + DEEP + "}";
        assertThrows(TouchLayout.InvalidLayoutException.class, () -> TouchLayout.parse(layout));
        assertNull(TouchLayoutImport.detect(layout));
        String element = "{\"LEFT\":1,\"TOP\":1,\"WIDTH\":1,\"HEIGHT\":1,\"x\":" + DEEP + "}";
        assertNull(TouchLayoutImport.detect(new JSONObject().put("key_29", element).toString()));

        char[] password = "password".toCharArray();
        String backup = BackupCrypto.encrypt("{}".getBytes(StandardCharsets.UTF_8), password, BackupCrypto.MIN_ITERATIONS);
        assertTrue(BackupCrypto.isEncryptedEnvelope(backup));
        String deepBackup = backup.substring(0, backup.length() - 1) + ",\"x\":" + DEEP + "}";
        assertFalse(BackupCrypto.isEncryptedEnvelope(deepBackup));
        assertThrows(BackupCrypto.InvalidBackupFormatException.class, () -> BackupCrypto.decrypt(deepBackup, password));
    }

    @Test public void aMegabyteOfBracketsIsAnErrorNotAStackOverflow() {
        String brackets = "{\"a\":" + "[".repeat(1 << 20);
        assertThrows(BackupCrypto.InvalidBackupFormatException.class,
                () -> BackupCrypto.decrypt(brackets, "password".toCharArray()));
    }

    @Test public void onlyRealNestingCounts() throws Exception {
        String brackets = "[".repeat(1000);
        assertEquals(brackets, ImportedJson.object("{\"name\":\"" + brackets + "\"}").getString("name"));
        ImportedJson.checked("{\"name\":\"\\\"" + brackets + "\"}");
        ImportedJson.checked("[" + "[],{},".repeat(1000) + "1]");
        ImportedJson.checked(nested(ImportedJson.MAX_DEPTH));
        assertThrows(JSONException.class, () -> ImportedJson.checked(nested(ImportedJson.MAX_DEPTH + 1)));
    }

    @Test public void looseSyntaxCannotHideBrackets() {
        // org.json reads each of these up to the brackets, though strict JSON has no such syntax.
        for (String start : new String[] {
                "{'a\"':", "{a\":", "{a'b=>", "{\"a\":>", "/*\"*/", "//\"\n", "#'\r", "{\"a\":1;\"b\"=", "[tru\ne\","}) {
            assertThrows(start, JSONException.class, () -> ImportedJson.checked(start + DEEP));
        }
    }
}
