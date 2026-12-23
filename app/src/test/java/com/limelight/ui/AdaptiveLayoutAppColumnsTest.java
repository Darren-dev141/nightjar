package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import com.limelight.console.HomeView;

import org.junit.Test;

public class AdaptiveLayoutAppColumnsTest {
    @Test
    public void aPhoneHasThreeColumnsAndATvSeven() {
        for (float width : new float[] {320, 360, 393, 411, 480}) assertEquals(3, AdaptiveLayout.appColumns(GlassForm.PHONE, width, HomeView.Size.MEDIUM));
        for (float width : new float[] {960, 1280, 1920}) assertEquals(7, AdaptiveLayout.appColumns(GlassForm.TELEVISION, width, HomeView.Size.MEDIUM));
    }

    @Test
    public void aHandheldAndAnOpenFoldKeepTheCoversSizeAndTakeMore() {
        assertEquals(5, AdaptiveLayout.appColumns(GlassForm.HANDHELD, 640, HomeView.Size.MEDIUM));
        assertEquals(6, AdaptiveLayout.appColumns(GlassForm.HANDHELD, 960, HomeView.Size.MEDIUM));
        assertEquals(5, AdaptiveLayout.appColumns(GlassForm.PHONE, 673, HomeView.Size.MEDIUM));
    }

    @Test
    public void smallIconsAddColumns() {
        assertEquals(4, AdaptiveLayout.appColumns(GlassForm.PHONE, 393, HomeView.Size.SMALL));
        assertEquals(9, AdaptiveLayout.appColumns(GlassForm.TELEVISION, 960, HomeView.Size.SMALL));
        assertEquals(8, AdaptiveLayout.appColumns(GlassForm.HANDHELD, 960, HomeView.Size.SMALL));
    }

    @Test
    public void largeCoversTakeFewerColumns() {
        assertEquals(2, AdaptiveLayout.appColumns(GlassForm.PHONE, 393, HomeView.Size.LARGE));
        assertEquals(5, AdaptiveLayout.appColumns(GlassForm.TELEVISION, 960, HomeView.Size.LARGE));
        assertEquals(5, AdaptiveLayout.appColumns(GlassForm.HANDHELD, 960, HomeView.Size.LARGE));
        for (GlassForm form : GlassForm.values()) {
            for (float width = 320; width <= 1920; width += 10) {
                int medium = AdaptiveLayout.appColumns(form, width, HomeView.Size.MEDIUM);
                assertTrue(form + " " + width, AdaptiveLayout.appColumns(form, width, HomeView.Size.LARGE) < medium);
                assertTrue(form + " " + width, AdaptiveLayout.appColumns(form, width, HomeView.Size.SMALL) > medium);
            }
        }
    }
}
