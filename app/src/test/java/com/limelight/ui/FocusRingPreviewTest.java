/** Local pictures of the focus ring where a TV's player meets it: the Control Center and a choice dialog. */
package com.limelight.ui;

import android.app.Activity;
import android.app.Application;
import android.view.KeyEvent;
import android.view.View;

import androidx.appcompat.app.AlertDialog;

import com.limelight.R;
import com.limelight.nvstream.http.NvApp;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

import java.io.File;
import java.util.ArrayList;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, application = Application.class, qualifiers = ControlCenterTest.TELEVISION)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class FocusRingPreviewTest {
    @Before
    public void quiet() {
        ControlCenterTest.quietDevice();
    }

    @After
    public void forget() {
        ControlCenterTest.forgetDevice();
    }

    @Test
    public void controlCenter() throws Exception {
        File directory = ScreenShots.directory("focus");
        try (var controller = Robolectric.buildActivity(Activity.class).setup().visible()) {
            Activity activity = controller.get();
            StreamMenu menu = ControlCenterTest.open(activity, ControlCenterTest.everything(NvApp.Role.STREAM),
                    new ArrayList<>(), null);
            ControlCenterTest.layOut(activity, menu);
            ControlCenterTest.byKeys(menu.sheet().panel());
            menu.sheet().railEntry(menu.modules().get(0)).requestFocus();
            ControlCenterTest.layOut(activity, menu);
            ScreenShots.capture(activity, menu.sheet(), 1920, 1080, new File(directory, "cc-tab.png"));
            menu.select(ControlCenterModel.PICTURE);
            ControlCenterTest.layOut(activity, menu);
            View slider = find(menu.sheet().page().content(), StepSlider.class);
            slider.requestFocus();
            ControlCenterTest.layOut(activity, menu);
            ScreenShots.capture(activity, menu.sheet(), 1920, 1080, new File(directory, "cc-bitrate.png"));
            menu.sheet().dismiss();
        }
    }

    @Test
    public void choiceDialog() throws Exception {
        File directory = ScreenShots.directory("focus");
        try (var controller = Robolectric.buildActivity(UiNavigationTest.Screen.class).setup().visible()) {
            Activity activity = controller.get();
            AlertDialog dialog = new NavigationDialogBuilder(activity).setTitle("Resolution")
                    .setSingleChoiceItems(new String[] {"4K", "1440p", "1080p", "720p"}, 0, null)
                    .setPositiveButton("Custom...", null).setNegativeButton(android.R.string.cancel, null).show();
            ScreenShots.capture(activity, dialog, 1920, 1080, new File(directory, "dialog-first.png"));
            ControlCenterTest.byKeys(dialog.getListView());
            dialog.getListView().requestFocus();
            ScreenShots.capture(activity, dialog, 1920, 1080, new File(directory, "dialog-first.png"));
            dialog.dismiss();
        }
    }

    private static <T extends View> View find(View view, Class<T> type) {
        if (type.isInstance(view)) return view;
        if (view instanceof android.view.ViewGroup) {
            android.view.ViewGroup group = (android.view.ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                View found = find(group.getChildAt(i), type);
                if (found != null) return found;
            }
        }
        return null;
    }
}
