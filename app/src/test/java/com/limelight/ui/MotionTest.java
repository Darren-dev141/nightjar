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
        assertEquals(java.util.Map.of("scaleX", "@dimen/nj_press_scale", "scaleY", "@dimen/nj_press_scale"), moves(tween((Element) items.item(0))));
        Element still = tween(parse("src/main/res/animator/press_still.xml"));
        assertEquals(java.util.Map.of("scaleX", "1", "scaleY", "1"), moves(still));
        assertEquals("0", still.getAttribute("android:duration"));
    }

    /** The one animator of a state; several values stand in it, and no set. */
    private static Element tween(Element state) {
        assertEquals("no set of animators", 0, state.getElementsByTagName("set").getLength());
        NodeList tweens = state.getElementsByTagName("objectAnimator");
        assertEquals("one animator per state", 1, tweens.getLength());
        return (Element) tweens.item(0);
    }

    /** What an animator moves, and to which value. */
    private static java.util.Map<String, String> moves(Element tween) {
        java.util.Map<String, String> moves = new java.util.HashMap<>();
        NodeList values = tween.getElementsByTagName("propertyValuesHolder");
        for (int i = 0; i < values.getLength(); i++) {
            Element value = (Element) values.item(i);
            moves.put(value.getAttribute("android:propertyName"), value.getAttribute("android:valueTo"));
        }
        return moves;
    }

    private static Element parse(String path) throws Exception {
        return DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(new File(path)).getDocumentElement();
    }

    /**
     * A page or a menu that is built again lets go of controls that were never on a screen, while their animator still runs to
     * its first state. Android 10 and older then restarted an animator set on every frame, for as long as the app lived.
     */
    @Test
    @Config(sdk = {28, 29, 34})
    public void anAnimatorOfAControlThatWasLetGoComesToRest() throws Exception {
        for (int animator : new int[] {R.animator.press, R.animator.press_still, R.animator.tv_poster_focus, R.animator.tv_poster_focus_static}) {
            java.lang.ref.WeakReference<android.view.View> gone = letGo(animator);
            for (int i = 0; i < 40 && gone.get() != null; i++) {
                System.gc();
                System.runFinalization();
                Thread.sleep(25);
            }
            assertEquals("the control was collected", null, gone.get());
            org.robolectric.shadows.ShadowLooper looper = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper());
            int frames = 0;
            while (frames < 500 && looper.getNextScheduledTaskTime().toMillis() > 0) {
                looper.runOneTask();
                frames++;
            }
            assertTrue(RuntimeEnvironment.getApplication().getResources().getResourceEntryName(animator) + " still runs", frames < 500);
        }
    }

    /** A control whose animator has started and which nothing holds on to. */
    private static java.lang.ref.WeakReference<android.view.View> letGo(int animator) {
        android.view.View view = new android.view.View(RuntimeEnvironment.getApplication());
        view.setStateListAnimator(android.animation.AnimatorInflater.loadStateListAnimator(view.getContext(), animator));
        view.setPressed(true);
        view.setPressed(false);
        return new java.lang.ref.WeakReference<>(view);
    }

    /** The poster tweens are the spec's: 200 ms to the focus scale, 150 ms back, 70 ms to the press scale; nothing else moves. */
    @Test
    public void posterAnimatorsFollowTheMotionSpec() throws Exception {
        for (String[] spec : new String[][] {{"tv_poster_focus", "1.08"}}) {
            NodeList items = parse("src/main/res/animator/" + spec[0] + ".xml").getElementsByTagName("item");
            boolean pressed = false, focused = false, rest = false;
            for (int i = 0; i < items.getLength(); i++) {
                Element item = (Element) items.item(i);
                Element tween = tween(item);
                java.util.Map<String, String> moves = moves(tween);
                assertEquals(spec[0], java.util.Set.of("scaleX", "scaleY", "translationZ"), moves.keySet());
                assertEquals("both ways alike", moves.get("scaleX"), moves.get("scaleY"));
                if (item.hasAttribute("android:state_pressed")) {
                    pressed = true;
                    assertEquals("0.96", moves.get("scaleX"));
                    assertEquals("70", tween.getAttribute("android:duration"));
                } else if (item.hasAttribute("android:state_selected")) {
                    focused = true;
                    assertEquals(spec[1], moves.get("scaleX"));
                    assertEquals("200", tween.getAttribute("android:duration"));
                } else if (!item.hasAttribute("android:state_focused") && !item.hasAttribute("android:state_hovered")) {
                    rest = true;
                    assertEquals("1", moves.get("scaleX"));
                    assertEquals("150", tween.getAttribute("android:duration"));
                }
            }
            assertTrue(spec[0], pressed && focused && rest);
        }
        Element still = tween(parse("src/main/res/animator/tv_poster_focus_static.xml"));
        assertEquals("0", still.getAttribute("android:duration"));
        assertEquals("the still animator undoes everything the full one moves",
                java.util.Map.of("scaleX", "1", "scaleY", "1", "translationZ", "0dp"), moves(still));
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

    private static int pressAnimator(Context context) {
        return resolved(context, R.attr.nightjarPressAnimator);
    }

    /** How large the theme's animator makes a view that is focused, or focused and pressed. */
    private static float scale(Context context, boolean pressed) {
        android.view.View view = new android.view.View(context);
        view.setStateListAnimator(android.animation.AnimatorInflater.loadStateListAnimator(context, pressAnimator(context)));
        view.setSelected(true);
        view.setPressed(pressed);
        view.getStateListAnimator().jumpToCurrentState();
        assertEquals(view.getScaleX(), view.getScaleY(), 0f);
        return view.getScaleX();
    }

    @Test
    @Config(qualifiers = "television")
    public void withTheAnimatorScaleAtZeroNothingMovesOnATelevision() {
        animatorScale(0f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            Screen screen = controller.get();
            assertEquals(R.animator.press_still, pressAnimator(screen));
            assertEquals(1f, scale(screen, false), 0f);
            assertEquals("no press dip either", 1f, scale(screen, true), 0f);
        }
    }

    @Test
    @Config(qualifiers = "television")
    public void withFullMotionATelevisionMovesOnAPressAndNotOnFocus() {
        animatorScale(1f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit().clear().commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            Screen screen = controller.get();
            assertEquals(R.animator.press, pressAnimator(screen));
            assertEquals("focus moves nothing", 1f, scale(screen, false), 0f);
            assertEquals(0.97f, scale(screen, true), 0.001f);
        }
    }

    @Test
    @Config(qualifiers = "television")
    public void reduceMotionOverridesAFullSystemAnimatorScale() {
        animatorScale(1f);
        set(Motion.REDUCE);
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            assertEquals(R.animator.press_still, pressAnimator(controller.get()));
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
            assertEquals(R.animator.press_still, pressAnimator(controller.get()));
            assertEquals(R.dimen.nj_hc_focus_ring_width, resolved(controller.get(), R.attr.nightjarCardFocusRingWidth));
        }
    }

    @Test
    public void highContrastAloneKeepsThePressAndThickensTheRing() {
        animatorScale(1f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        try (var controller = Robolectric.buildActivity(Screen.class).setup()) {
            assertEquals(R.animator.press, pressAnimator(controller.get()));
            assertEquals(R.dimen.nj_hc_focus_ring_width, resolved(controller.get(), R.attr.nightjarCardFocusRingWidth));
        }
    }

    @Test
    public void theStreamActivityKeepsItsOwnLook() {
        animatorScale(0f);
        PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication()).edit()
                .putBoolean(AppTheme.HIGH_CONTRAST, true).commit();
        com.limelight.Game game = Robolectric.buildActivity(com.limelight.Game.class).get();
        AppTheme.apply(game);
        assertEquals("no overlays over a stream", R.animator.press, pressAnimator(game));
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
