package com.limelight.ui;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.Context;
import android.util.TypedValue;

import androidx.appcompat.view.ContextThemeWrapper;
import androidx.core.graphics.ColorUtils;

import com.limelight.R;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.NodeList;

import java.io.File;
import java.util.HashMap;
import java.util.Map;

import javax.xml.parsers.DocumentBuilderFactory;

/** High contrast holds body text to 7:1 and focus rings and outlines to 3:1, from the palette and from the themes. */
@RunWith(org.robolectric.RobolectricTestRunner.class)
@org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
@Config(sdk = 30, application = Application.class)
public class ContrastTest {
    static final double BODY = 7.0;
    static final double RING = 3.0;

    // The palette, read from the XML so the numbers in palette.xml's comment cannot drift from the colours.
    private static Map<String, String> colors() throws Exception {
        Map<String, String> colors = new HashMap<>();
        for (String file : new String[] {"palette.xml", "brand_colors.xml", "design_tokens.xml"}) {
            Document document = DocumentBuilderFactory.newInstance().newDocumentBuilder()
                    .parse(new File("src/main/res/values/" + file));
            NodeList list = document.getElementsByTagName("color");
            for (int i = 0; i < list.getLength(); i++) {
                Element color = (Element) list.item(i);
                colors.put(color.getAttribute("name"), color.getTextContent().trim());
            }
        }
        return colors;
    }

    private static int resolve(Map<String, String> colors, String name) {
        String value = colors.get(name);
        if (value == null) throw new AssertionError("No colour " + name);
        return value.startsWith("@color/") ? resolve(colors, value.substring(7)) : 0xFF000000 | (int) Long.parseLong(value.substring(1), 16);
    }

    private static void assertContrast(String what, double minimum, int foreground, int background) {
        double ratio = ColorUtils.calculateContrast(foreground, background);
        assertTrue(String.format("%s: %.2f:1 is under %.1f:1", what, ratio, minimum), ratio >= minimum);
    }

    @Test
    public void theNightPaletteOnBlackClearsHighContrast() throws Exception {
        Map<String, String> colors = colors();
        int black = 0xFF000000;
        assertContrast("on-surface on black", BODY, resolve(colors, "night_on_surface"), black);
        assertContrast("moon amber focus ring on black", RING, resolve(colors, "night_primary"), black);
        assertContrast("dark text on amber", BODY, resolve(colors, "night_on_primary"), resolve(colors, "night_primary"));
    }

    @Test
    public void thePalettesBodyTextClearsSevenToOneOnItsOwnSurfaces() throws Exception {
        Map<String, String> colors = colors();
        for (String set : new String[] {"night", "day"}) {
            int onSurface = resolve(colors, set + "_on_surface");
            for (String surface : new String[] {"surface", "surface_container_low", "surface_container", "surface_container_high"}) {
                assertContrast(set + " on-surface on " + surface, BODY, onSurface, resolve(colors, set + "_" + surface));
            }
            assertContrast(set + " focus ring on the surface", RING, resolve(colors, set + "_primary"), resolve(colors, set + "_surface"));
        }
    }

    private static int color(Context theme, int attr) {
        TypedValue value = new TypedValue();
        assertTrue(theme.getTheme().resolveAttribute(attr, value, true));
        return value.data;
    }

    private static Context highContrast(int base, boolean reducedMotion) {
        ContextThemeWrapper theme = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), base);
        theme.getTheme().applyStyle(R.style.ThemeOverlay_Nightjar_HighContrast, true);
        if (reducedMotion) theme.getTheme().applyStyle(R.style.ThemeOverlay_Nightjar_HighContrast_ReducedMotion, true);
        return theme;
    }

    private static void assertHighContrast(Context theme) {
        int[] surfaces = {
                com.google.android.material.R.attr.colorSurface,
                com.google.android.material.R.attr.colorSurfaceContainerLow,
                com.google.android.material.R.attr.colorSurfaceContainer,
                com.google.android.material.R.attr.colorSurfaceContainerHigh};
        int onSurface = color(theme, com.google.android.material.R.attr.colorOnSurface);
        int variant = color(theme, com.google.android.material.R.attr.colorOnSurfaceVariant);
        int outline = color(theme, com.google.android.material.R.attr.colorOutline);
        int outlineVariant = color(theme, com.google.android.material.R.attr.colorOutlineVariant);
        int primary = color(theme, androidx.appcompat.R.attr.colorPrimary);
        assertEquals("secondary text is body text", onSurface, variant);
        for (int surface : surfaces) {
            int background = color(theme, surface);
            assertContrast("body text", BODY, onSurface, background);
            assertContrast("secondary text", BODY, variant, background);
            assertContrast("outline", BODY, outline, background);
            assertContrast("card outline", BODY, outlineVariant, background);
            assertContrast("focus ring", RING, primary, background);
        }
        assertContrast("text on the amber button", BODY, color(theme, com.google.android.material.R.attr.colorOnPrimary), primary);
    }

    @Test
    @Config(qualifiers = "notnight")
    public void highContrastOnTheBlackThemeInSystemLightMode() {
        assertHighContrast(highContrast(R.style.OledBlackTheme, false));
        assertHighContrast(highContrast(R.style.OledBlackTheme, true));
    }

    @Test
    @Config(qualifiers = "night")
    public void highContrastOnTheBlackThemeInSystemDarkMode() {
        assertHighContrast(highContrast(R.style.OledBlackTheme, false));
    }

    @Test
    @Config(qualifiers = "night")
    public void theOverlayAloneLiftsTheAppThemesDimTextRoles() {
        Context theme = highContrast(R.style.AppTheme, false);
        assertEquals(color(theme, com.google.android.material.R.attr.colorOnSurface),
                color(theme, com.google.android.material.R.attr.colorOnSurfaceVariant));
    }

    private static final double AA = 4.5;

    /**
     * nightjar#445: in 8.0.1 the ruby was hard to read on a selected entry. Every word and icon on a selected surface reads at
     * WCAG AA in every look, and so does the ruby ink where a checked mark stands on one.
     */
    private static void assertSelectedSurfacesRead(String look, Context theme, double floor) {
        int canvas = color(theme, R.attr.glassCanvas), group = over(color(theme, R.attr.glassGroupFill), canvas);
        int[] selected = {over(color(theme, R.attr.glassSelectedFill), canvas), over(color(theme, R.attr.glassSelectedFill), group)};
        int[][] inks = {
                {R.color.shell_item_text, android.R.attr.state_selected}, {R.color.work_segment_text, android.R.attr.state_selected},
                {R.color.tv_rail_title, android.R.attr.state_activated}, {R.color.tv_rail_icon, android.R.attr.state_activated},
                {R.color.chip_text, android.R.attr.state_checked}, {R.color.settings_preset_chip_text, android.R.attr.state_checked}};
        for (int surface : selected) {
            for (int[] ink : inks) {
                int shown = androidx.appcompat.content.res.AppCompatResources.getColorStateList(theme, ink[0])
                        .getColorForState(new int[] {android.R.attr.state_enabled, ink[1]}, 0);
                assertContrast(look + ": " + theme.getResources().getResourceEntryName(ink[0]) + " on a selected surface", floor, shown, surface);
            }
            assertContrast(look + ": a selected entry's second line", floor,
                    color(theme, com.google.android.material.R.attr.colorOnSurfaceVariant), surface);
            assertContrast(look + ": the ruby ink on a selected surface", floor, color(theme, androidx.appcompat.R.attr.colorPrimary), surface);
        }
        int segment = over(color(theme, R.attr.glassSegmentOn), over(color(theme, R.attr.glassTrack), group));
        assertContrast(look + ": the chosen segment", floor, color(theme, com.google.android.material.R.attr.colorOnSurface), segment);
    }

    private static int over(int colour, int under) {
        return ColorUtils.compositeColors(colour, under | 0xFF000000);
    }

    private static Context theme(int style) {
        return new ContextThemeWrapper(RuntimeEnvironment.getApplication(), style);
    }

    @Test
    @Config(qualifiers = "night")
    public void whatStandsOnASelectedSurfaceReadsAtNightAndOnOledBlack() {
        assertSelectedSurfacesRead("night", theme(R.style.AppTheme), AA);
        assertSelectedSurfacesRead("OLED black", theme(R.style.OledBlackTheme), AA);
        assertSelectedSurfacesRead("high contrast", highContrast(R.style.OledBlackTheme, false), BODY);
    }

    @Test
    @Config(qualifiers = "notnight")
    public void whatStandsOnASelectedSurfaceReadsByDay() {
        assertSelectedSurfacesRead("day", theme(R.style.AppTheme), AA);
    }

    /** nightjar#445: black groups on the black page showed only as a hairline. */
    @Test
    @Config(qualifiers = "night")
    public void aGroupOfRowsStandsOutFromTheOledPageAsMuchAsAtNight() {
        Context night = theme(R.style.AppTheme), oled = theme(R.style.OledBlackTheme);
        assertEquals("the page itself is black", 0xFF000000, color(oled, R.attr.glassCanvas));
        double apart = ColorUtils.calculateContrast(color(oled, R.attr.glassGroupFill), color(oled, R.attr.glassCanvas));
        assertTrue("OLED " + apart, apart >= ColorUtils.calculateContrast(over(color(night, R.attr.glassGroupFill), color(night, R.attr.glassCanvas)),
                color(night, R.attr.glassCanvas) | 0xFF000000));
    }

    @Test
    public void highContrastThickensTheRing() {
        Context normal = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme);
        Context thick = highContrast(R.style.OledBlackTheme, false);
        float before = dimension(normal, R.attr.nightjarFocusRingWidth);
        float after = dimension(thick, R.attr.nightjarFocusRingWidth);
        assertTrue(after + " dp after " + before + " dp", after > before);
        assertEquals("the moon ring is 4 dp in high contrast", 4f, after, 0.01f);
    }

    private static float dimension(Context theme, int attr) {
        TypedValue value = new TypedValue();
        assertTrue(theme.getTheme().resolveAttribute(attr, value, true));
        return value.getDimension(theme.getResources().getDisplayMetrics()) / theme.getResources().getDisplayMetrics().density;
    }

    private static final int REACH = 12, WIDTH = 200, HEIGHT = 48;

    /** What a button of {@code style} draws on black in {@code states}, with {@link #REACH} px around it for the ring. */
    private static android.graphics.Bitmap draw(Context theme, int style, int... states) {
        android.graphics.drawable.Drawable background =
                new com.google.android.material.button.MaterialButton(theme, null, style).getBackground();
        background.setState(states);
        background.jumpToCurrentState();
        background.setBounds(0, 0, WIDTH, HEIGHT);
        android.graphics.Bitmap bitmap = android.graphics.Bitmap.createBitmap(WIDTH + 2 * REACH, HEIGHT + 2 * REACH,
                android.graphics.Bitmap.Config.ARGB_8888);
        android.graphics.Canvas canvas = new android.graphics.Canvas(bitmap);
        canvas.drawColor(0xFF000000);
        canvas.translate(REACH, REACH);
        background.draw(canvas);
        return bitmap;
    }

    private static int fill(android.graphics.Bitmap button) {
        return button.getPixel(REACH + WIDTH / 2, REACH + HEIGHT / 2);
    }

    private static int rim(android.graphics.Bitmap button) {
        return button.getPixel(REACH + WIDTH / 2, REACH);
    }

    /** Whether the ring's colour stands anywhere over the button's upper edge. */
    private static boolean ringed(android.graphics.Bitmap button, int ring) {
        for (int y = 0; y < REACH; y++) if (button.getPixel(REACH + WIDTH / 2, y) == ring) return true;
        return false;
    }

    private static final int[] REST = {android.R.attr.state_enabled};
    private static final int[] FOCUSED = {android.R.attr.state_enabled, android.R.attr.state_focused};

    @Test
    @Config(qualifiers = "night")
    public void aTonalButtonHasAnOutlineAtRestOnlyInHighContrast() {
        Context normal = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.OledBlackTheme);
        android.graphics.Bitmap plain = draw(normal, R.attr.nightjarButtonTonalStyle, REST);
        // The clear stroke leaves the fill's edge half a pixel soft; an outline would stand out from it.
        assertTrue("no outline at rest normally", ColorUtils.calculateLuminance(rim(plain)) <= ColorUtils.calculateLuminance(fill(plain)));
        assertEquals("nor inside its edge", fill(plain), plain.getPixel(REACH + WIDTH / 2, REACH + 1));

        Context high = highContrast(R.style.OledBlackTheme, false);
        int ring = color(high, R.attr.glassRing);
        android.graphics.Bitmap rest = draw(high, R.attr.nightjarButtonTonalStyle, REST);
        assertContrast("tonal button outline at rest", BODY, rim(rest), 0xFF000000);
        assertEquals("no ring at rest", false, ringed(rest, ring));
        android.graphics.Bitmap disabled = draw(high, R.attr.nightjarButtonTonalStyle);
        assertEquals("disabled: no outline", fill(disabled), rim(disabled));
        assertTrue("focused: the ring around it", ringed(draw(high, R.attr.nightjarButtonTonalStyle, FOCUSED), ring));
    }

    @Test
    @Config(qualifiers = "night")
    public void aDestructiveButtonStandsOnTheSoftDangerFillAndShowsTheRing() {
        Context night = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme);
        Context high = highContrast(R.style.OledBlackTheme, false);
        for (Context theme : new Context[] {night, high}) {
            android.graphics.Bitmap rest = draw(theme, R.attr.nightjarButtonDestructiveStyle, REST);
            assertEquals("rest: the soft danger fill", color(theme, R.attr.nightjarDangerFill), fill(rest));
            assertEquals("rest: outlined in high contrast alone",
                    color(theme, theme == high ? R.attr.nightjarDangerBorder : R.attr.nightjarDangerFill), rim(rest));
            android.graphics.Bitmap disabled = draw(theme, R.attr.nightjarButtonDestructiveStyle);
            assertEquals("disabled: no outline", fill(disabled), rim(disabled));
            int ring = color(theme, R.attr.glassRing);
            assertEquals("no ring at rest", false, ringed(rest, ring));
            assertTrue("focused: the ring around it", ringed(draw(theme, R.attr.nightjarButtonDestructiveStyle, FOCUSED), ring));
            int ink = new com.google.android.material.button.MaterialButton(theme, null, R.attr.nightjarButtonDestructiveStyle)
                    .getCurrentTextColor();
            assertContrast("danger ink on its fill", theme == high ? BODY : 4.5, ink, fill(rest));
        }
    }

    @Test
    @Config(qualifiers = "night")
    public void filledCtaButtonsAndTvFabUseRubylightRubyAndLiftToAaaInHighContrast() {
        int filledStyle = com.google.android.material.R.attr.materialButtonStyle;
        Context night = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme);
        assertEquals(0xFFCE1E49, fill(draw(night, filledStyle, REST)));
        assertEquals(0xFFFFFFFF, new com.google.android.material.button.MaterialButton(night, null, filledStyle).getCurrentTextColor());
        com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton fab =
                new com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton(night);
        assertEquals(0xFFCE1E49, fab.getBackgroundTintList().getDefaultColor());
        assertEquals(0xFFFFFFFF, fab.getCurrentTextColor());

        Context high = highContrast(R.style.OledBlackTheme, false);
        assertContrast("high-contrast filled CTA meets AAA", BODY,
                new com.google.android.material.button.MaterialButton(high, null, filledStyle).getCurrentTextColor(),
                fill(draw(high, filledStyle, REST)));
        com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton hcFab =
                new com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton(high);
        assertContrast("high-contrast ExtendedFab meets AAA", BODY,
                hcFab.getCurrentTextColor(), hcFab.getBackgroundTintList().getDefaultColor());
    }

    @Test
    @Config(qualifiers = "w960dp-h540dp-land-television-night-xhdpi")
    public void tvExtendedFabUsesRubylightRubyAndLiftsToAaaInHighContrast() {
        Context tv = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme);
        com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton fab =
                new com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton(tv);
        assertEquals("TV ExtendedFab fill is Rubylight Ruby", 0xFFCE1E49, fab.getBackgroundTintList().getDefaultColor());
        assertEquals("TV ExtendedFab ink is pure white", 0xFFFFFFFF, fab.getCurrentTextColor());

        Context tvHc = highContrast(R.style.OledBlackTheme, false);
        com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton hcFab =
                new com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton(tvHc);
        assertContrast("TV high-contrast ExtendedFab meets AAA", BODY,
                hcFab.getCurrentTextColor(), hcFab.getBackgroundTintList().getDefaultColor());
    }

    @Test
    @Config(qualifiers = "night")
    public void focusRingRowUsesGlassRingNotAccentPrimary() {
        Context theme = new ContextThemeWrapper(RuntimeEnvironment.getApplication(), R.style.AppTheme);
        android.graphics.drawable.Drawable ring = androidx.appcompat.content.res.AppCompatResources.getDrawable(theme, R.drawable.focus_ring_row);
        ring.setBounds(0, 0, 200, 60);
        ring.setState(new int[] {android.R.attr.state_focused});
        android.graphics.Bitmap bmp = android.graphics.Bitmap.createBitmap(200, 60, android.graphics.Bitmap.Config.ARGB_8888);
        ring.draw(new android.graphics.Canvas(bmp));
        int expected = color(theme, R.attr.glassRing) | 0xFF000000;
        boolean found = false;
        for (int y = 0; y < 10; y++) {
            if ((bmp.getPixel(100, y) | 0xFF000000) == expected && android.graphics.Color.alpha(bmp.getPixel(100, y)) > 200) {
                found = true;
                break;
            }
        }
        assertTrue("focus_ring_row draws ?attr/glassRing", found);
    }
}
