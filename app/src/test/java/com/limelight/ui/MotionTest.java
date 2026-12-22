package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.os.Bundle;
import android.preference.PreferenceManager;
import android.provider.Settings;
import android.util.TypedValue;
import android.view.LayoutInflater;
import android.widget.FrameLayout;

import com.google.android.material.card.MaterialCardView;
import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.NodeList;

import java.io.File;

import javax.xml.parsers.DocumentBuilderFactory;

/** Reduced motion: one decision, and the focus animators that follow it. */
@RunWith(org.robolectric.RobolectricTestRunner.class)
@Config(sdk = 30, application = Application.class)
public class MotionTest {
    private static void set(String setting) {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication())
                .edit().putString(Motion.REDUCE_MOTION, setting).commit();
    }

    private static void animatorScale(float scale) {
        Settings.Global.putFloat(RuntimeEnvironment.getApplication().getContentResolver(),
                Settings.Global.ANIMATOR_DURATION_SCALE, scale);
    }

    @Test
    public void followSystemReducesOnlyWhenTheSystemTurnsAnimationOff() {
        assertFalse(Motion.decide(Motion.FOLLOW_SYSTEM, 1f, true));
        assertFalse(Motion.decide(Motion.FOLLOW_SYSTEM, 0.5f, true));
        assertFalse(Motion.decide(Motion.FOLLOW_SYSTEM, 10f, true));
        assertTrue(Motion.decide(Motion.FOLLOW_SYSTEM, 0f, true));
        assertTrue("animators off for the app (battery saver)", Motion.decide(Motion.FOLLOW_SYSTEM, 1f, false));
    }

    @Test
    public void reduceAndFullIgnoreTheSystem() {
        for (float scale : new float[] {0f, 1f}) {
            for (boolean enabled : new boolean[] {false, true}) {
                assertTrue(Motion.decide(Motion.REDUCE, scale, enabled));
                assertFalse(Motion.decide(Motion.FULL, scale, enabled));
            }
        }
    }

    @Test
    public void anUnknownSettingFollowsTheSystem() {
        set("sideways");
        assertEquals(Motion.FOLLOW_SYSTEM, Motion.setting(RuntimeEnvironment.getApplication()));
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        assertEquals(Motion.FOLLOW_SYSTEM, Motion.setting(RuntimeEnvironment.getApplication()));
    }

    @Test
    public void theSettingAndTheSystemAnimatorScaleDecideForAContext() {
        Context context = RuntimeEnvironment.getApplication();
        PreferenceManager.getDefaultSharedPreferences(context).edit().clear().commit();
        animatorScale(1f);
        assertFalse(Motion.reduced(context));
        animatorScale(0f);
        assertTrue("Follow system with the animator scale at 0", Motion.reduced(context));
        set(Motion.FULL);
        assertFalse(Motion.reduced(context));
        animatorScale(1f);
        set(Motion.REDUCE);
        assertTrue(Motion.reduced(context));
    }

    /** Focus moves nothing on a control: its ring says it. Only a press pushes it in, and not under Reduce motion. */
    @Test
    public void aPressPushesAControlInAndFocusMovesNothing() throws Exception {
        NodeList items = parse("src/main/res/animator/press.xml").getElementsByTagName("item");
        assertEquals("pressed and at rest, no focus state", 2, items.getLength());
        assertTrue(((Element) items.item(0)).hasAttribute("android:state_pressed"));
        assertEquals("@dimen/nj_press_scale", ((Element) ((Element) items.item(0)).getElementsByTagName("objectAnimator").item(0)).getAttribute("android:valueTo"));
        NodeList still = parse("src/main/res/animator/press_still.xml").getElementsByTagName("objectAnimator");
        for (int i = 0; i < still.getLength(); i++) {
            assertEquals("1", ((Element) still.item(i)).getAttribute("android:valueTo"));
            assertEquals("0", ((Element) still.item(i)).getAttribute("android:duration"));
        }
    }

    /** The animators a reduced card uses never zoom and never wait. */
    @Test
    public void staticAnimatorsHaveNoScaleAndNoDuration() throws Exception {
        for (String name : new String[] {"tv_card_focus_static", "tv_card_focus_hc_static"}) {
            NodeList animators = parse("src/main/res/animator/" + name + ".xml").getElementsByTagName("objectAnimator");
            assertTrue(name, animators.getLength() > 0);
            for (int i = 0; i < animators.getLength(); i++) {
                Element animator = (Element) animators.item(i);
                String property = animator.getAttribute("android:propertyName");
                assertTrue(name + " animates " + property, property.equals("strokeWidth"));
                assertEquals(name, "0", animator.getAttribute("android:duration"));
            }
        }
    }

    private static Element parse(String path) throws Exception {
        return DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(new File(path)).getDocumentElement();
    }

    /** The poster tweens are the spec's: 200 ms to the focus scale, 150 ms back, 70 ms to the press scale; nothing else moves. */
    @Test
    public void posterAnimatorsFollowTheMotionSpec() throws Exception {
        for (String[] spec : new String[][] {{"tv_poster_focus", "1.08"}}) {
            NodeList items = parse("src/main/res/animator/" + spec[0] + ".xml").getElementsByTagName("item");
            boolean pressed = false, focused = false, rest = false;
            for (int i = 0; i < items.getLength(); i++) {
                Element item = (Element) items.item(i);
                NodeList tweens = item.getElementsByTagName("objectAnimator");
                for (int t = 0; t < tweens.getLength(); t++) {
                    String property = ((Element) tweens.item(t)).getAttribute("android:propertyName");
                    assertTrue(spec[0] + " animates " + property, property.matches("scaleX|scaleY|translationZ"));
                }
                Element first = (Element) tweens.item(0);
                if (item.hasAttribute("android:state_pressed")) {
                    pressed = true;
                    assertEquals("0.96", first.getAttribute("android:valueTo"));
                    assertEquals("70", first.getAttribute("android:duration"));
                } else if (item.hasAttribute("android:state_selected")) {
                    focused = true;
                    assertEquals(spec[1], first.getAttribute("android:valueTo"));
                    assertEquals("200", first.getAttribute("android:duration"));
                } else if (!item.hasAttribute("android:state_focused") && !item.hasAttribute("android:state_hovered")) {
                    rest = true;
                    assertEquals("1", first.getAttribute("android:valueTo"));
                    assertEquals("150", first.getAttribute("android:duration"));
                }
            }
            assertTrue(spec[0], pressed && focused && rest);
        }
        NodeList still = parse("src/main/res/animator/tv_poster_focus_static.xml").getElementsByTagName("objectAnimator");
        java.util.Set<String> reset = new java.util.HashSet<>();
        for (int i = 0; i < still.getLength(); i++) {
            Element tween = (Element) still.item(i);
            assertEquals("0", tween.getAttribute("android:duration"));
            String property = tween.getAttribute("android:propertyName");
            reset.add(property);
            assertEquals(property, property.equals("translationZ") ? "0dp" : "1", tween.getAttribute("android:valueTo"));
        }
        assertEquals("the still animator undoes everything the full one moves",
                new java.util.HashSet<>(java.util.Arrays.asList("scaleX", "scaleY", "translationZ")), reset);
    }

    /** Focus gives a cover its ring and nothing else, and a press pushes it in. */
    @Test
    @Config(qualifiers = "w960dp-h540dp-television-xhdpi")
    public void aFocusedCoverKeepsItsSizeAndAPressPushesItIn() {
        animatorScale(1f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            android.view.ViewGroup parent = new android.widget.FrameLayout(controller.get());
            android.view.View card = LayoutInflater.from(controller.get()).inflate(R.layout.console_card_cover, parent, false);
            parent.addView(card);
            parent.measure(android.view.View.MeasureSpec.makeMeasureSpec(400, android.view.View.MeasureSpec.EXACTLY),
                    android.view.View.MeasureSpec.makeMeasureSpec(600, android.view.View.MeasureSpec.EXACTLY));
            parent.layout(0, 0, 400, 600);
            assertTrue(card.requestFocus());
            Springs.finish(card);
            assertEquals("focus moves nothing", 1f, card.getScaleX(), 0f);
            card.setPressed(true);
            Springs.finish(card);
            assertEquals(0.97f, card.getScaleX(), 0.001f);
        }
    }

    /** A game in a PC's grid is the same cover as on Home: it stays put and keeps its ring. */
    private static android.view.View focusedGridCover(Context context, int layout) {
        android.view.ViewGroup parent = new android.widget.FrameLayout(context);
        android.view.View card = LayoutInflater.from(context).inflate(layout, parent, false);
        parent.addView(card);
        card.setFocusable(true);
        parent.measure(android.view.View.MeasureSpec.makeMeasureSpec(400, android.view.View.MeasureSpec.EXACTLY),
                android.view.View.MeasureSpec.makeMeasureSpec(600, android.view.View.MeasureSpec.EXACTLY));
        parent.layout(0, 0, 400, 600);
        assertTrue(card.requestFocus());
        Springs.finish(card);
        return card;
    }

    @Test
    @Config(qualifiers = "w960dp-h540dp-television-xhdpi")
    public void aGridCoverKeepsItsSizeToo() {
        animatorScale(1f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            for (int layout : new int[] {R.layout.app_grid_item, R.layout.app_grid_item_small}) {
                assertEquals(1f, focusedGridCover(controller.get(), layout).getScaleX(), 0f);
            }
        }
    }

    @Test
    @Config(qualifiers = "w960dp-h540dp-television-xhdpi")
    public void withReducedMotionAGridCoverStaysPut() {
        animatorScale(1f);
        set(Motion.REDUCE);
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            // Home's cover is the same cover: it stays put too.
            for (int layout : new int[] {R.layout.app_grid_item, R.layout.console_card_cover}) {
                android.view.View card = focusedGridCover(controller.get(), layout);
                assertEquals(1f, card.getScaleX(), 0f);
                assertEquals(1f, card.getScaleY(), 0f);
                assertEquals(0f, card.getTranslationZ(), 0f);
                assertTrue("the ring still shows it", org.robolectric.util.ReflectionHelpers.<Boolean>callInstanceMethod(card, "showsFocus"));
                card.setPressed(true);
                Springs.finish(card);
                assertEquals("no press dip either", 1f, card.getScaleX(), 0f);
            }
        }
    }

    /** The ring fades in 120 ms and out in 90, the glow 160 and 120; with reduced motion neither fades. */
    @Test
    public void posterRingAndGlowFadeAsSpecifiedAndNotAtAllWhenReduced() throws Exception {
        String[][] fades = {{"tv_poster_ring", "120", "90"}, {"tv_poster_ring_hc", "120", "90"},
                {"tv_focus_glow_fade", "160", "120"}, {"tv_poster_ring_static", "", ""},
                {"tv_poster_ring_hc_static", "", ""}, {"tv_focus_glow_static", "", ""}};
        for (String[] fade : fades) {
            Element selector = parse("src/main/res/drawable/" + fade[0] + ".xml");
            assertEquals(fade[0], fade[1], selector.getAttribute("android:enterFadeDuration"));
            assertEquals(fade[0], fade[2], selector.getAttribute("android:exitFadeDuration"));
        }
        // The thick high-contrast ring is 4 dp, the normal one 3 dp.
        assertEquals("3dp", ((Element) parse("src/main/res/drawable/tv_poster_ring_shape.xml")
                .getElementsByTagName("stroke").item(0)).getAttribute("android:width"));
        assertEquals("4dp", ((Element) parse("src/main/res/drawable/tv_poster_ring_shape_hc.xml")
                .getElementsByTagName("stroke").item(0)).getAttribute("android:width"));
    }

    public static class Screen extends NightjarActivity {
        @Override protected void onCreate(Bundle state) {
            super.onCreate(state);
            setContentView(new FrameLayout(this));
        }
    }

    private static int cardAnimator(Context context) {
        TypedValue value = new TypedValue();
        assertTrue(context.getTheme().resolveAttribute(R.attr.nightjarCardFocusAnimator, value, true));
        return value.resourceId;
    }

    @Test
    @Config(qualifiers = "television")
    public void withTheAnimatorScaleAtZeroATelevisionCardDoesNotZoomOnFocus() {
        animatorScale(0f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            Screen screen = controller.get();
            assertEquals(R.animator.tv_card_focus_static, cardAnimator(screen));
            MaterialCardView card = (MaterialCardView) LayoutInflater.from(screen).inflate(R.layout.console_card_host, null);
            card.setSelected(true);
            card.getStateListAnimator().jumpToCurrentState();
            assertEquals(1f, card.getScaleX(), 0f);
            assertEquals(1f, card.getScaleY(), 0f);
            assertTrue("the ring still shows", card.getStrokeWidth() > 0);
        }
    }

    @Test
    @Config(qualifiers = "television")
    public void withFullMotionATelevisionCardZoomsOnFocus() {
        animatorScale(1f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            Screen screen = controller.get();
            assertEquals(R.animator.tv_card_focus, cardAnimator(screen));
            MaterialCardView card = (MaterialCardView) LayoutInflater.from(screen).inflate(R.layout.console_card_host, null);
            card.setSelected(true);
            card.getStateListAnimator().jumpToCurrentState();
            assertNotEquals(1f, card.getScaleX(), 0.001f);
        }
    }

    @Test
    @Config(qualifiers = "television")
    public void reduceMotionOverridesAFullSystemAnimatorScale() {
        animatorScale(1f);
        set(Motion.REDUCE);
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            assertEquals(R.animator.tv_card_focus_static, cardAnimator(controller.get()));
            ActionSheet sheet = new ActionSheet(controller.get(), "Options");
            assertNotEquals("no TV slide for the sheet", R.style.TvSheetAnimation,
                    sheet.getWindow().getAttributes().windowAnimations);
        }
    }

    @Test
    @Config(qualifiers = "television")
    public void fullMotionKeepsTheSheetSlideOnTelevision() {
        animatorScale(1f);
        set(Motion.FULL);
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            ActionSheet sheet = new ActionSheet(controller.get(), "Options");
            assertEquals(R.style.TvSheetAnimation, sheet.getWindow().getAttributes().windowAnimations);
        }
    }

    @Test
    @Config(qualifiers = "television")
    public void sheetRowsUseTheStillFocusAnimatorWhenMotionIsReduced() {
        animatorScale(0f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            ActionSheet sheet = new ActionSheet(controller.get(), "Options");
            com.google.android.material.button.MaterialButton row = sheet.addAction(R.drawable.ic_settings, "Settings");
            row.setSelected(true);
            row.getStateListAnimator().jumpToCurrentState();
            assertEquals(1f, row.getScaleX(), 0f);
        }
    }

    @Test
    public void highContrastWithReducedMotionPicksTheThickStillRing() {
        animatorScale(0f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            assertEquals(R.animator.tv_card_focus_hc_static, cardAnimator(controller.get()));
        }
    }

    @Test
    public void highContrastAloneKeepsTheZoomAndThickensTheRing() {
        animatorScale(1f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            assertEquals(R.animator.tv_card_focus_hc, cardAnimator(controller.get()));
        }
    }

    @Test
    public void theStreamActivityKeepsItsOwnLook() {
        animatorScale(0f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        com.limelight.Game game = Robolectric.buildActivity(com.limelight.Game.class).get();
        AppTheme.apply(game);
        assertEquals("no overlays over a stream", R.animator.tv_card_focus, cardAnimator(game));
    }

    private static int[] sorted(int[] values) {
        int[] copy = values.clone();
        java.util.Arrays.sort(copy);
        return copy;
    }

    private static int resolved(Context context, int attr) {
        TypedValue value = new TypedValue();
        assertTrue(context.getTheme().resolveAttribute(attr, value, true));
        return value.resourceId;
    }

    @Test
    @Config(qualifiers = "television")
    public void highContrastThickensThePosterRingAndDropsItsGlow() {
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        animatorScale(1f);
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            assertEquals(R.drawable.tv_poster_ring_hc, resolved(controller.get(), R.attr.nightjarPosterRing));
            assertEquals(R.drawable.tv_focus_glow_none, resolved(controller.get(), R.attr.nightjarPosterGlow));
            assertEquals("the zoom stays", R.animator.tv_poster_focus,
                    resolved(controller.get(), R.attr.nightjarPosterFocusAnimator));
        }
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putString(Motion.REDUCE_MOTION, Motion.REDUCE).commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            assertEquals(R.drawable.tv_poster_ring_hc_static, resolved(controller.get(), R.attr.nightjarPosterRing));
            assertEquals(R.animator.tv_poster_focus_static, resolved(controller.get(), R.attr.nightjarPosterFocusAnimator));
        }
    }

    /** AAU-22: system animator duration scale is cached across calls and invalidated synchronously on change. */
    @Test
    public void animatorScaleIsCachedAndInvalidatedByContentObserver() {
        Context context = RuntimeEnvironment.getApplication();
        set(Motion.FOLLOW_SYSTEM);
        animatorScale(1f);
        assertFalse(Motion.reduced(context));
        assertTrue("scale should be cached after first read", Motion.hasCachedAnimatorScaleForTest());

        animatorScale(0.5f);
        assertFalse("Settings.Global update synchronously invalidates cache", Motion.hasCachedAnimatorScaleForTest());
        assertFalse(Motion.reduced(context));
        assertTrue(Motion.hasCachedAnimatorScaleForTest());

        animatorScale(0f);
        assertFalse("Zero scale also invalidates cache synchronously", Motion.hasCachedAnimatorScaleForTest());
        assertTrue(Motion.reduced(context));
    }
}
