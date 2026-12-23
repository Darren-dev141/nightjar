/** A Files button must still refer to the same online pairing at selection time. */
package com.limelight.files;

import android.app.Application;
import android.content.DialogInterface;
import android.view.View;

import androidx.appcompat.app.AlertDialog;

import com.limelight.R;
import com.limelight.backup.BackupSyncActivity;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.PairingManager;
import com.limelight.ui.TvScreensPreviewTest;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.shadows.ShadowDialog;
import org.robolectric.shadows.ShadowLooper;

import static org.junit.Assert.*;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class, qualifiers = "w960dp-h600dp-land")
public class FilePcPickerTest {
    @Test public void rechecksCurrentPairingEndpointAndNativeAvailability() {
        ComputerDetails pc = NativeApiFixtures.nativeHost("pc", "PC", true);
        ComputerDetails now = new ComputerDetails(pc);
        assertTrue(FilePcPicker.matches(pc, now));
        assertFalse(FilePcPicker.matches(pc, null));
        assertFalse(FilePcPicker.matches(pc, NativeApiFixtures.classicHost("pc", "PC")));
        assertFalse(FilePcPicker.matches(pc, NativeApiFixtures.nativeHost("pc", "PC", false)));
        now.uuid = "other";
        assertFalse(FilePcPicker.matches(pc, now));
        now = new ComputerDetails(pc);
        now.pairState = PairingManager.PairState.NOT_PAIRED;
        assertFalse(FilePcPicker.matches(pc, now));
        now = new ComputerDetails(pc);
        now.httpsPort++;
        assertFalse(FilePcPicker.matches(pc, now));
        now = new ComputerDetails(pc);
        now.serverCert = NativeApiFixtures.hostIdentity().certificate;
        assertFalse(FilePcPicker.matches(pc, now));
    }

    /** Until the first PC is found the list is one line of words: a remote or a pad stays on Cancel (nightjar#448). */
    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    public void aRemoteStaysOnCancelWhileNoPcIsListed() {
        try (var controller = Robolectric.buildActivity(BackupSyncActivity.class).setup().visible()) {
            FilePcPicker picker = new FilePcPicker(controller.get(), Runnable::run, () -> { });
            picker.show(R.string.files_title, pc -> { });
            ShadowLooper.idleMainLooper();
            AlertDialog dialog = (AlertDialog) ShadowDialog.getLatestDialog();
            TvScreensPreviewTest.leaveTouchMode(dialog.getWindow());
            View cancel = dialog.getButton(DialogInterface.BUTTON_NEGATIVE);
            assertSame(cancel, dialog.getWindow().getDecorView().findFocus());
            assertNull("Up from Cancel", cancel.focusSearch(View.FOCUS_UP));
            picker.close();
        }
    }
}
