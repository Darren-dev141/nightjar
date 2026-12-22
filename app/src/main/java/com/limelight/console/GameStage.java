package com.limelight.console;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Shader;
import android.graphics.drawable.GradientDrawable;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.util.AttributeSet;
import android.util.TypedValue;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.core.graphics.ColorUtils;
import androidx.core.widget.TextViewCompat;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.color.MaterialColors;
import com.limelight.R;
import com.limelight.ui.CoverCard;
import com.limelight.ui.GlassButton;
import com.limelight.ui.GlassForm;
import com.limelight.ui.PageMetrics;
import com.limelight.ui.StageArt;

/**
 * The stage a game stands on: its art from edge to edge and up behind the bar, a status line, its title, one line of facts and its
 * actions at the start side, and the sharp cover at the end side when there is no wide art (client/design/README.md, "The stage").
 * Home and a game's page share it. {@link PageMetrics} has the sizes of each form; a long title is set smaller before it is cut, and
 * large type makes the stage taller instead of running into the bar.
 */
public final class GameStage extends ViewGroup {
    private static final int MAX_WORDS = 600, MAX_PAGE = 1760, BETWEEN = 48;
    private static final float WORDS_SHARE = .40f;
    /** A phone's words end this far below the art, and carry a scrim of their own from this far above the status line. */
    private static final int PHONE_BELOW_ART = 74, WORDS_SCRIM = 104;
    private static final int PHONE_COVER = 148, PHONE_COVER_TOP = 12, COVER_UNDER_BAR = 8, STAGE_ACTION = 52;
    private static final float[] TITLE_STEPS = {1f, .85f, .7f, .6f};

    private final PageMetrics metrics;
    /** Between two actions. */
    private final int actionGap;
    private final StageArt art;
    private final View words;
    private final TextView status, title, facts;
    private final View statusLine, factsLine, statusDot, factsDot;
    private final LinearLayout actions;
    private final MaterialButton play;
    private final CoverCard cover;
    private final ImageView coverImage;
    private final TextView coverText;
    private final Paint scrim = new Paint(Paint.DITHER_FLAG);
    private final int canvasColor;
    private final float wordsStrength;
    private float titleSize;
    private int insetLeft, insetRight, windowTop, barFoot, follow;
    private int stageFoot, actionsFoot, scrimTop = -1;
    private boolean coverShown;

    public GameStage(Context context) {
        this(context, null);
    }

    public GameStage(Context context, AttributeSet attrs) {
        super(context, attrs);
        metrics = PageMetrics.of(context);
        actionGap = PageMetrics.actionGap(context);
        setClipChildren(false);
        setClipToPadding(false);
        LayoutInflater.from(context).inflate(R.layout.view_stage, this);
        art = findViewById(R.id.stage_art);
        words = findViewById(R.id.stage_words);
        status = findViewById(R.id.stage_status);
        statusLine = findViewById(R.id.stage_status_line);
        statusDot = findViewById(R.id.stage_status_dot);
        title = findViewById(R.id.hero_title);
        facts = findViewById(R.id.hero_line);
        factsLine = findViewById(R.id.stage_facts_line);
        factsDot = findViewById(R.id.stage_facts_dot);
        actions = findViewById(R.id.stage_actions);
        play = findViewById(R.id.hero_play);
        cover = findViewById(R.id.hero_cover);
        coverImage = findViewById(R.id.hero_cover_image);
        coverText = findViewById(R.id.hero_cover_text);
        TextViewCompat.setTextAppearance(title, titleStyle(metrics));
        titleSize = title.getTextSize();
        ((LinearLayout.LayoutParams) title.getLayoutParams()).topMargin = metrics.px(metrics.titleTop);
        ((LinearLayout.LayoutParams) factsLine.getLayoutParams()).topMargin = metrics.px(metrics.factsTop);
        if (metrics.phone()) {
            // The ruby action fills the row beside the quiet ones.
            LinearLayout.LayoutParams wide = (LinearLayout.LayoutParams) play.getLayoutParams();
            wide.width = 0;
            wide.weight = 1f;
        }
        // The first key after a finger lands on Play, not on whatever comes first in the tree.
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) play.setFocusedByDefault(true);
        canvasColor = MaterialColors.getColor(this, R.attr.glassCanvas);
        com.limelight.ui.AppTheme.Look look = com.limelight.ui.AppTheme.look(context);
        wordsStrength = look == com.limelight.ui.AppTheme.Look.HIGH_CONTRAST ? .94f : look == com.limelight.ui.AppTheme.Look.DAY ? .84f : .74f;
        follow = metrics.phone() ? 20 : -4;
    }

    /** The size a stage's title starts from in each form; a page without games has its PC's name in it. */
    static int titleStyle(PageMetrics metrics) {
        return metrics.phone() ? R.style.TextAppearance_Nightjar_Stage_Phone
                : metrics.form == GlassForm.HANDHELD && !metrics.large ? R.style.TextAppearance_Nightjar_Stage_Handheld
                : R.style.TextAppearance_Nightjar_Stage;
    }

    public StageArt art() {
        return art;
    }

    /** The one ruby action. */
    public MaterialButton play() {
        return play;
    }

    CoverCard cover() {
        return cover;
    }

    ImageView coverImage() {
        return coverImage;
    }

    TextView coverText() {
        return coverText;
    }

    TextView titleView() {
        return title;
    }

    /** A quiet action beside Play; without a word it is a square with its icon. */
    public MaterialButton addAction(int id, int icon, CharSequence word, CharSequence description) {
        GlassButton button = (GlassButton) LayoutInflater.from(getContext()).inflate(R.layout.view_stage_action, actions, false);
        button.setId(id);
        button.setIconResource(icon);
        button.setContentDescription(description);
        button.setTag(R.id.stage_actions, word);
        ((LinearLayout.LayoutParams) button.getLayoutParams()).setMarginStart(actionGap);
        actions.addView(button);
        word(button, word);
        return button;
    }

    /** A button's word, or its icon alone in a square; nothing changes when it has that already. */
    private void word(MaterialButton button, CharSequence word) {
        boolean alone = word == null || word.length() == 0 || metrics.phone();
        String next = alone ? "" : word.toString();
        if (next.equals(button.getTag(R.id.stage_words))) return;
        button.setTag(R.id.stage_words, next);
        int target = metrics.px(STAGE_ACTION);
        button.setText(next);
        button.setIconPadding(alone ? 0 : metrics.px(9));
        button.setMinWidth(alone ? target : 0);
        button.setMinimumWidth(alone ? target : 0);
        int side = alone ? 0 : metrics.px(18);
        button.setPaddingRelative(alone ? 0 : side - metrics.px(3), button.getPaddingTop(), side, button.getPaddingBottom());
        button.setIconGravity(MaterialButton.ICON_GRAVITY_TEXT_START);
    }

    /** The word an action has where there is room for it. */
    void setActionWord(MaterialButton button, CharSequence word, CharSequence description) {
        button.setTag(R.id.stage_actions, word);
        button.setContentDescription(description);
        word(button, word);
        requestLayout();
    }

    /** {@code dot} is a colour attribute, 0 for a line without one. */
    public void setStatus(CharSequence text, int dot) {
        line(statusLine, status, statusDot, text, dot);
    }

    public void setFacts(CharSequence text, int dot) {
        line(factsLine, facts, factsDot, text, dot);
    }

    public void setTitle(CharSequence text) {
        if (!text.toString().contentEquals(title.getText())) title.setText(text);
    }

    private static void line(View line, TextView view, View dot, CharSequence text, int color) {
        boolean said = text != null && text.length() > 0;
        line.setVisibility(said ? VISIBLE : GONE);
        if (!said) return;
        if (!text.toString().contentEquals(view.getText())) view.setText(text);
        dot.setVisibility(color == 0 ? GONE : VISIBLE);
        if (color == 0) return;
        GradientDrawable round = new GradientDrawable();
        round.setShape(GradientDrawable.OVAL);
        round.setColor(MaterialColors.getColor(dot, color, Color.GRAY));
        dot.setBackground(round);
    }

    /** The sharp cover beside the words: for a game without wide art. */
    void showCover(boolean show) {
        if (coverShown == show) return;
        coverShown = show;
        cover.setVisibility(show ? VISIBLE : GONE);
    }

    /**
     * Where the stage stands in the window: the side insets, the window's own top inset, and where the bar over it ends (a phone's own
     * top row there). {@code follow} is the free space down to what comes next, in dp.
     */
    public void place(int left, int windowTop, int right, int barFoot, int follow) {
        if (insetLeft == left && this.windowTop == windowTop && insetRight == right && this.barFoot == barFoot && this.follow == follow) return;
        insetLeft = left;
        insetRight = right;
        this.windowTop = windowTop;
        this.barFoot = barFoot;
        this.follow = follow;
        art.setTopInset(windowTop);
        requestLayout();
    }

    /** The page's margin inside a window this wide: a very wide one centres the page. */
    private int side(int width) {
        int inner = width - insetLeft - insetRight;
        return Math.max(metrics.marginPx(), (inner - metrics.px(MAX_PAGE)) / 2 + metrics.marginPx());
    }

    private static int below(View view) {
        return view.getVisibility() == GONE ? 0 : view.getMeasuredHeight();
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int width = MeasureSpec.getSize(widthSpec);
        int content = Math.max(1, width - insetLeft - insetRight - 2 * side(width));
        boolean phone = metrics.phone();
        int gap = metrics.px(metrics.actionsTop);
        // The actions first: what they need is fixed, the words take what is left.
        fitActions(phone ? content : content - (coverShown ? metrics.px(BETWEEN + PHONE_COVER) : 0), phone);
        int wordsRoom = phone ? content : Math.round(Math.min(metrics.px(MAX_WORDS), content * WORDS_SHARE));
        stageFoot = windowTop + metrics.px(metrics.stage);
        actionsFoot = phone ? stageFoot + metrics.px(PHONE_BELOW_ART) : stageFoot - metrics.px(metrics.underActions);
        int least = barFoot + metrics.px(phone ? 24 : 4);
        int room = actionsFoot - least - gap - actions.getMeasuredHeight();
        fitTitle(wordsRoom, room);
        int over = words.getMeasuredHeight() - room;
        if (over > 0) {
            stageFoot += over;
            actionsFoot += over;
        }
        if (coverShown) {
            int top = phone ? barFoot + metrics.px(PHONE_COVER_TOP) : barFoot + metrics.px(COVER_UNDER_BAR);
            int wordsTop = actionsFoot - actions.getMeasuredHeight() - gap - words.getMeasuredHeight();
            int high = phone ? Math.min(metrics.px(PHONE_COVER) * 3 / 2, wordsTop - metrics.px(PHONE_COVER_TOP) - top) : actionsFoot - top;
            high = Math.max(0, high);
            cover.measure(MeasureSpec.makeMeasureSpec(high * 2 / 3, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(high, MeasureSpec.EXACTLY));
        }
        int artHeight = stageFoot + (phone ? 0 : metrics.px(StageArt.BELOW_DP));
        art.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(artHeight, MeasureSpec.EXACTLY));
        setMeasuredDimension(width, (phone ? actionsFoot : stageFoot) + metrics.px(follow));
    }

    /**
     * The quiet actions give up their words, the last one first, before the row would run past its room. Decided from the words
     * themselves and not by trying them on: a view that changes while it is measured would be measured for ever.
     */
    private void fitActions(int room, boolean phone) {
        int height = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
        if (!phone) {
            play.measure(MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED), height);
            int count = actions.getChildCount(), icon = metrics.px(STAGE_ACTION), words = count;
            while (words > 1) {
                int needed = play.getMeasuredWidth();
                for (int i = 1; i < count; i++) {
                    CharSequence word = (CharSequence) actions.getChildAt(i).getTag(R.id.stage_actions);
                    needed += actionGap + (word == null || i >= words ? icon : wide((MaterialButton) actions.getChildAt(i), word));
                }
                if (needed <= room) break;
                words--;
            }
            for (int i = 1; i < count; i++) {
                MaterialButton button = (MaterialButton) actions.getChildAt(i);
                word(button, i < words ? (CharSequence) button.getTag(R.id.stage_actions) : null);
            }
        }
        actions.measure(MeasureSpec.makeMeasureSpec(room, phone ? MeasureSpec.EXACTLY : MeasureSpec.AT_MOST), height);
    }

    private int wide(MaterialButton button, CharSequence word) {
        return Math.round(button.getPaint().measureText(word.toString())) + button.getIconSize() + metrics.px(9 + 15 + 18) + 1;
    }

    /** The largest step of the title that keeps it on two lines, breaks no word and leaves the bar free. */
    private void fitTitle(int width, int room) {
        int high = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
        int around = 0;
        for (View line : new View[] {statusLine, factsLine}) {
            if (line.getVisibility() == GONE) continue;
            line.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.AT_MOST), high);
            around += line.getMeasuredHeight() + ((MarginLayoutParams) line.getLayoutParams()).topMargin;
        }
        around += ((MarginLayoutParams) title.getLayoutParams()).topMargin;
        CharSequence text = title.getText();
        TextPaint paint = new TextPaint(title.getPaint());
        float size = titleSize;
        for (float step : TITLE_STEPS) {
            size = titleSize * step;
            paint.setTextSize(size);
            StaticLayout set = StaticLayout.Builder.obtain(text, 0, text.length(), paint, width).build();
            if (set.getLineCount() <= 2 && whole(text, paint, width) && around + set.getLineCount() * lineOf(size) <= room) break;
        }
        if (title.getTextSize() != size) title.setTextSize(TypedValue.COMPLEX_UNIT_PX, size);
        if (title.getLineHeight() != lineOf(size)) TextViewCompat.setLineHeight(title, lineOf(size));
        words.measure(MeasureSpec.makeMeasureSpec(width, metrics.phone() ? MeasureSpec.EXACTLY : MeasureSpec.AT_MOST), high);
    }

    private int lineOf(float size) {
        return Math.round(size * (metrics.phone() ? 38f / 32f : 1.09f));
    }

    private static boolean whole(CharSequence text, TextPaint paint, int width) {
        for (String word : text.toString().split("\\s+")) {
            if (paint.measureText(word) > width) return false;
        }
        return true;
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        int width = r - l;
        art.layout(0, 0, width, art.getMeasuredHeight());
        int start = side(width) + (getLayoutDirection() == LAYOUT_DIRECTION_RTL ? insetRight : insetLeft);
        int end = side(width) + (getLayoutDirection() == LAYOUT_DIRECTION_RTL ? insetLeft : insetRight);
        int actionsTop = actionsFoot - actions.getMeasuredHeight();
        put(actions, start, actionsTop, width);
        int wordsTop = actionsTop - metrics.px(metrics.actionsTop) - below(words);
        put(words, start, wordsTop, width);
        if (coverShown) {
            put(cover, width - end - cover.getMeasuredWidth(),
                    barFoot + metrics.px(metrics.phone() ? PHONE_COVER_TOP : COVER_UNDER_BAR), width);
        }
        if (metrics.phone() && scrimTop != wordsTop - metrics.px(WORDS_SCRIM)) {
            scrimTop = wordsTop - metrics.px(WORDS_SCRIM);
            float height = Math.max(1, metrics.px(100));
            int[] colors = {veil(0f), veil(.14f), veil(.44f), veil(wordsStrength)};
            scrim.setShader(new LinearGradient(0, scrimTop, 0, scrimTop + height, colors, new float[] {0f, .30f, .64f, 1f}, Shader.TileMode.CLAMP));
        }
    }

    private void put(View view, int start, int top, int width) {
        int w = view.getMeasuredWidth();
        int left = getLayoutDirection() == LAYOUT_DIRECTION_RTL ? width - start - w : start;
        view.layout(left, top, left + w, top + view.getMeasuredHeight());
    }

    private int veil(float alpha) {
        return ColorUtils.setAlphaComponent(canvasColor, Math.round(255 * alpha));
    }

    /** On a phone the words bring their own scrim, so a title that wraps grows up over the art and stays readable. */
    @Override
    protected boolean drawChild(Canvas canvas, View child, long drawingTime) {
        if (child == words && metrics.phone()) {
            canvas.drawRect(0, scrimTop, getWidth(), actionsFoot, scrim);
        }
        return super.drawChild(canvas, child, drawingTime);
    }

    /** Where the art ends: what follows on the page starts over it. */
    int stageFoot() {
        return stageFoot;
    }

    @Override
    protected LayoutParams generateDefaultLayoutParams() {
        return new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
    }

    @Override
    public LayoutParams generateLayoutParams(AttributeSet attrs) {
        return new LayoutParams(getContext(), attrs);
    }

    @Override
    public boolean shouldDelayChildPressedState() {
        return false;
    }
}
