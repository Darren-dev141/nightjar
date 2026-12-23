package com.limelight.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;

import androidx.core.content.res.ResourcesCompat;
import androidx.core.graphics.ColorUtils;

import com.limelight.R;

/**
 * Flat panels for sheets, dialogs and HUDs. A dialog and a sheet belong to the theme they open over. A panel needs no edge where its
 * fill already stands apart: only OLED's black, high contrast and what floats over a running game have a rim. Only HUDs honor the
 * player’s opacity adjustment.
 */
public final class GlassPanelDrawable extends Drawable {
    private GlassSpec spec;
    private float rimWidth;
    private int rimColor;
    private final float[] radii;
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rim = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path shape = new Path();
    private final Path rimShape = new Path();
    // Set only for the stream menu, whose recipe can change while it is open.
    private Context menuContext;
    // Over a stream: the menu's recipes, or the HUD's.
    private boolean overStream;
    private int baseFill;
    /** The user's opacity for the fill, or below 0 for the recipe's own. */
    private float fillOpacity = -1f;
    /** The statistics' own opacity over a stream, or below 0 for the recipe's. */
    private float panelOpacity = -1f;

    private GlassPanelDrawable(Context context, float[] radii) {
        this.radii = radii;
        android.content.res.Resources res = context.getResources();
        boolean day = isDay(context);
        boolean highContrast = AppTheme.isHighContrast(context);
        boolean oled = !highContrast && AppTheme.isOledBlack(context);
        spec = GlassSpec.of(context, "panel", highContrast ? GlassTier.SOLID : GlassTier.BAKED, day);
        baseFill = highContrast || oled ? 0xFF000000
                : ResourcesCompat.getColor(res, day ? R.color.nj_day_popover_fill : R.color.nj_popover_fill, null);
        fill.setColor(baseFill);
        rim(highContrast ? spec.rimWidth : oled ? Math.max(1f, res.getDisplayMetrics().density) : 0f,
                highContrast ? spec.rimTop : ResourcesCompat.getColor(res, R.color.nj_tint_separator, null));
    }

    private void rim(float width, int color) {
        rimWidth = width;
        rimColor = color;
        rim.setStyle(Paint.Style.STROKE);
        rim.setStrokeWidth(width);
        rim.setColor(shownRim());
    }

    private GlassPanelDrawable(Context context, float radius, boolean overBlur) {
        radii = new float[] {radius, radius, radius, radius, radius, radius, radius, radius};
        menuContext = context;
        overStream = true;
        useMenuRecipe(overBlur);
    }

    private GlassPanelDrawable(GlassSpec spec, float[] radii, float rimWidth, int rimColor) {
        this.radii = radii;
        this.spec = spec;
        overStream = true;
        setFill(spec.fill);
        rim(rimWidth, rimColor);
    }

    /**
     * What stays up over a stream while it plays: the statistics and the keyboards. See-through on every tier and never
     * over a blur, which would compose each stream frame on the GPU; high contrast is solid.
     */
    public static GlassPanelDrawable hud(Context context, float[] radii) {
        if (AppTheme.isHighContrast(context)) return stream(context, radii);
        GlassSpec hud = GlassSpec.hud(context);
        return new GlassPanelDrawable(hud, radii, hud.rimWidth, ResourcesCompat.getColor(context.getResources(), R.color.nj_surface_hud_rim, null));
    }

    /** A modal surface over the stream with no blur of its own, such as the controller editor's panel: the menu's near-opaque glass. */
    public static GlassPanelDrawable stream(Context context, float[] radii) {
        boolean highContrast = AppTheme.isHighContrast(context);
        GlassSpec menu = GlassSpec.of(context, "menu", highContrast ? GlassTier.SOLID : GlassTier.BAKED, false);
        return new GlassPanelDrawable(menu, radii, highContrast ? menu.rimWidth : 0f, menu.rimTop);
    }

    /** Whether this is a surface over a stream rather than over a page. */
    boolean overStream() {
        return overStream;
    }

    /**
     * A user's opacity setting for the panel (0 to 1): scales the recipe fill's own alpha so 1 keeps the recipe
     * and lower values let more of the stream through while keeping its colour. High Contrast ({@link GlassTier#SOLID})
     * ignores reductions so its solid panel never drops below its contrast floor. Only the fill: what stands on the
     * panel keeps its own.
     */
    public void setFillOpacity(float opacity) {
        fillOpacity = Math.max(0f, Math.min(1f, opacity));
        setFill(baseFill);
        invalidateSelf();
    }

    private void setFill(int color) {
        baseFill = color;
        if (spec != null && spec.solid) fill.setColor(color);
        else if (panelOpacity >= 0f) fill.setColor(ColorUtils.setAlphaComponent(color, Math.round(255 * panelOpacity)));
        else fill.setColor(fillOpacity < 0f ? color : fadedTo(color, fillOpacity));
    }

    /**
     * How opaque the statistics' panel is (0 to 1), whatever its recipe has: at 1 nothing of the game shines through. The rim
     * keeps its colour down to the recipe's own opacity and fades with the panel below it. High Contrast ({@link GlassTier#SOLID})
     * ignores it, so its solid panel never drops below its 7:1 contrast floor.
     */
    public void setOpacity(float opacity) {
        panelOpacity = Math.max(0f, Math.min(1f, opacity));
        applyOpacity();
        invalidateSelf();
    }

    private void applyOpacity() {
        setFill(baseFill);
        rim.setColor(shownRim());
    }

    private int shownRim() {
        if (panelOpacity < 0f || (spec != null && spec.solid)) return rimColor;
        return fadedTo(rimColor, Math.min(1f, panelOpacity * 255f / Math.max(1, android.graphics.Color.alpha(baseFill))));
    }

    private static int fadedTo(int color, float share) {
        return ColorUtils.setAlphaComponent(color, Math.round(android.graphics.Color.alpha(color) * share));
    }

    /**
     * The stream menu: night in every theme. Over a system blur it is the see-through window recipe, otherwise near-opaque over
     * the stream; high contrast is solid.
     */
    public static GlassPanelDrawable menu(Context context, boolean overBlur) {
        return new GlassPanelDrawable(context, context.getResources().getDimension(R.dimen.nj_radius_sheet), overBlur);
    }

    /** The system turned its blur on or off while the menu is open. */
    void setOverBlur(boolean overBlur) {
        if (menuContext == null) return;
        useMenuRecipe(overBlur);
        onBoundsChange(getBounds());
        invalidateSelf();
    }

    private void useMenuRecipe(boolean overBlur) {
        boolean highContrast = AppTheme.isHighContrast(menuContext);
        spec = highContrast ? GlassSpec.of(menuContext, "menu", GlassTier.SOLID, false)
                : overBlur ? GlassSpec.menuWindow(menuContext) : GlassSpec.of(menuContext, "menu", GlassTier.BAKED, false);
        baseFill = spec.fill;
        rim(highContrast ? spec.rimWidth : 0f, spec.rimTop);
        applyOpacity();
    }

    /** What the panel is filled with now. */
    int fillColor() {
        return fill.getColor();
    }

    /** The rim paint's alpha now. */
    int rimAlpha() {
        return rim.getAlpha();
    }

    /** All corners round: a dialog. */
    public static GlassPanelDrawable dialog(Context context) {
        float r = context.getResources().getDimension(R.dimen.nj_radius_sheet);
        return new GlassPanelDrawable(context, new float[] {r, r, r, r, r, r, r, r});
    }

    /** A small menu dropped on a page, which stays bright around it: a hairline marks its edge. */
    public static GlassPanelDrawable menuOnPage(Context context) {
        float r = context.getResources().getDimension(R.dimen.nj_radius_panel);
        GlassPanelDrawable menu = new GlassPanelDrawable(context, new float[] {r, r, r, r, r, r, r, r});
        if (menu.rimWidth == 0f) {
            menu.rim(Math.max(1f, context.getResources().getDisplayMetrics().density), ResourcesCompat.getColor(context.getResources(),
                    isDay(context) ? R.color.nj_day_popover_separator : R.color.nj_popover_separator, null));
        }
        return menu;
    }

    /** The top corners round: a sheet along the bottom edge. */
    public static GlassPanelDrawable sheet(Context context) {
        float r = context.getResources().getDimension(R.dimen.nj_radius_sheet);
        return new GlassPanelDrawable(context, new float[] {r, r, r, r, 0, 0, 0, 0});
    }

    /** By day only on a light theme: a stream stays night in every theme, and its dialogs with it. */
    static boolean isDay(Context context) {
        android.util.TypedValue light = new android.util.TypedValue();
        return AppTheme.look(context) == AppTheme.Look.DAY
                && context.getTheme().resolveAttribute(androidx.appcompat.R.attr.isLightTheme, light, true) && light.data != 0;
    }

    /**
     * How dark the page behind a centred dialog goes. A TV's night page goes deeper than under a sheet: the dialog stands in
     * the middle of a page seen from across the room, and the title and cards it covers must read as behind it, not cut.
     */
    public static float dialogBackdropDim(Context context) {
        boolean television = (context.getResources().getConfiguration().uiMode & android.content.res.Configuration.UI_MODE_TYPE_MASK)
                == android.content.res.Configuration.UI_MODE_TYPE_TELEVISION;
        if (!television || isDay(context)) return backdropDim(context);
        return 1f - ResourcesCompat.getFloat(context.getResources(), R.dimen.nj_dialog_tv_backdrop_brightness);
    }

    /** How dark the page behind a dialog goes: from the design's backdrop brightness, barely by day. */
    public static float backdropDim(Context context) {
        return 1f - ResourcesCompat.getFloat(context.getResources(),
                isDay(context) ? R.dimen.nj_day_sheet_backdrop_brightness : R.dimen.nj_sheet_backdrop_brightness);
    }

    @Override
    protected void onBoundsChange(Rect bounds) {
        float inset = rimWidth / 2f;
        shape.reset();
        shape.addRoundRect(new RectF(bounds), radii, Path.Direction.CW);
        float[] inner = new float[8];
        for (int i = 0; i < 8; i++) inner[i] = Math.max(0f, radii[i] - inset);
        rimShape.reset();
        rimShape.addRoundRect(new RectF(bounds.left + inset, bounds.top + inset, bounds.right - inset, bounds.bottom - inset),
                inner, Path.Direction.CW);
    }

    @Override
    public void draw(Canvas canvas) {
        canvas.drawPath(shape, fill);
        if (rimWidth > 0f) canvas.drawPath(rimShape, rim);
    }

    /** The rim keeps a black panel apart from a black page; 0 where the fill does that. */
    float rimWidth() {
        return rimWidth;
    }

    /** Its shape, so the window's shadow and any clip follow the corners. */
    @Override
    public void getOutline(Outline outline) {
        Rect bounds = getBounds();
        float radius = radii[0];
        // A sheet's square bottom edge lies below the window: a round rect is the one outline every Android can clip to.
        outline.setRoundRect(bounds.left, bounds.top, bounds.right, bounds.bottom + (radii[4] > 0f ? 0 : Math.round(radius)), radius);
    }

    @Override
    public void setAlpha(int alpha) {
        fill.setAlpha(alpha);
    }

    @Override
    public void setColorFilter(ColorFilter filter) {
        fill.setColorFilter(filter);
    }

    @Override
    public int getOpacity() {
        return PixelFormat.TRANSLUCENT;
    }
}
