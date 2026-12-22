package com.limelight.tips;

import android.app.Activity;
import android.content.Context;
import android.util.AttributeSet;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import com.limelight.R;
import com.limelight.ui.GlassForm;
import com.limelight.ui.NavigationDialogBuilder;
import com.limelight.utils.UiHelper;

/**
 * The stream tip on Home and on the PC list: one sentence, the change as a button, "No thanks" and "Why?". It is part of
 * the page, so it covers nothing. What is known when the page opens is there from its first picture on; what is found
 * later waits for the next time, as it would push the games down under a finger. After a change the card says what was
 * set and offers Undo until it is closed.
 */
public final class TipCard extends LinearLayout {
    /** The screen the card stands on. */
    public interface Page {
        /** Whether the card may stand there now: nothing else asks for the player's attention in its place. */
        boolean hasRoom();
        /** The page shows no games and no PCs yet, so nothing can be pushed down. */
        boolean blank();
        /** The card came, went or says something else. */
        void changed();
        /** The card goes while a button of it has the focus. */
        void takeFocus();
    }

    private Page page;
    private TextView sentence, hint;
    private TextView main, leave, why;
    private boolean resumed;
    /** The page was not on the screen: when it comes back, it opens. */
    private boolean opens = true;
    /** A tap waits for its answer; a second one must not count. */
    private boolean busy;
    /** What there is to say on this page, in view or waiting for room; null for nothing. */
    private StreamTips.Shown shown;
    private boolean counted;

    public TipCard(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    @Override
    protected void onFinishInflate() {
        super.onFinishInflate();
        sentence = findViewById(R.id.stream_tip_sentence);
        hint = findViewById(R.id.stream_tip_hint);
        main = findViewById(R.id.stream_tip_main);
        leave = findViewById(R.id.stream_tip_leave);
        why = findViewById(R.id.stream_tip_why);
        main.setOnClickListener(v -> onMain());
        leave.setOnClickListener(v -> onLeave());
        why.setOnClickListener(v -> onWhy());
        setWide(GlassForm.of(getContext()) != GlassForm.PHONE);
    }

    /** Wide and low, with the words beside the buttons, or narrow, with the buttons under them. */
    public void setWide(boolean wide) {
        setOrientation(wide ? HORIZONTAL : VERTICAL);
        LayoutParams words = (LayoutParams) findViewById(R.id.stream_tip_text).getLayoutParams();
        words.width = wide ? 0 : ViewGroup.LayoutParams.MATCH_PARENT;
        words.weight = wide ? 1 : 0;
        LayoutParams buttons = (LayoutParams) findViewById(R.id.stream_tip_buttons).getLayoutParams();
        buttons.width = wide ? ViewGroup.LayoutParams.WRAP_CONTENT : ViewGroup.LayoutParams.MATCH_PARENT;
        buttons.topMargin = wide ? 0 : getResources().getDimensionPixelSize(R.dimen.space_s);
        buttons.setMarginStart(wide ? getResources().getDimensionPixelSize(R.dimen.space_l) : 0);
        requestLayout();
    }

    public void attach(Page page) {
        this.page = page;
    }

    /** The page came to the front. */
    public void resume() {
        resumed = true;
        if (opens) {
            opens = false;
            say(StreamTips.ready(getContext()));
        }
        // The activity: the settings depend on the screen it is on.
        StreamTips.prepare(getContext(), () -> {
            if (resumed && shown == null && !busy && page.blank()) say(StreamTips.ready(getContext()));
        });
    }

    /** The page is no longer in front. */
    public void pause() {
        resumed = false;
    }

    /** The page is no longer on the screen. */
    public void stop() {
        opens = true;
    }

    /** Whether there is room may have changed. */
    public void roomChanged() {
        if (!page.hasRoom()) hide();
        else if (resumed && getVisibility() != VISIBLE) place();
    }

    /** The button a D-pad enters the card by; null while the card is not there. */
    public View entry() {
        return getVisibility() == VISIBLE ? main : null;
    }

    /** The card's last button, for what a screen reader reads after it. */
    public View last() {
        return why.getVisibility() == VISIBLE ? why : leave;
    }

    /** Up or Down inside the card: the button of its next line, where the buttons stand in more than one; else null. */
    public View nextLine(boolean up) {
        View from = findFocus(), best = null;
        if (from == null) return null;
        for (View button : new View[] {main, leave, why}) {
            if (button.getVisibility() != VISIBLE || (up ? button.getBottom() > from.getTop() : button.getTop() < from.getBottom())) continue;
            if (best == null || (up ? button.getTop() > best.getTop() : button.getTop() < best.getTop())) best = button;
        }
        return best;
    }

    /** What the page does when a key lands on a button of the card: it may have scrolled away. */
    public void setOnButtonFocus(Runnable whenFocused) {
        for (View button : new View[] {main, leave, why}) {
            button.setOnFocusChangeListener((v, focused) -> {
                if (focused && !v.isInTouchMode()) whenFocused.run();
            });
        }
    }

    public boolean isReachable() {
        return getDescendantFocusability() != FOCUS_BLOCK_DESCENDANTS;
    }

    /** A card scrolled away is no stop for a D-pad. */
    public void setReachable(boolean reachable) {
        int wanted = reachable ? FOCUS_AFTER_DESCENDANTS : FOCUS_BLOCK_DESCENDANTS;
        if (getDescendantFocusability() != wanted) setDescendantFocusability(wanted);
    }

    private void say(StreamTips.Shown what) {
        shown = what;
        counted = false;
        place();
    }

    private void place() {
        if (shown == null || !page.hasRoom()) {
            hide();
            return;
        }
        TipText text = new TipText(getContext());
        TipCalls.Tip tip = shown.tip;
        String says = tip == null ? text.made(shown) : text.sentence(tip);
        if (says == null) {
            // A newer version's sentence.
            shown = null;
            hide();
            return;
        }
        boolean focused = hasFocus();
        if (!says.contentEquals(sentence.getText())) sentence.setText(says);
        String about = tip == null ? null : text.hint(tip);
        hint.setText(about);
        hint.setVisibility(about == null ? GONE : VISIBLE);
        main.setText(tip == null ? getResources().getString(R.string.stream_tip_undo) : text.change(tip));
        String leaves = tip == null ? getResources().getString(android.R.string.ok) : text.leave(tip);
        leave.setText(leaves);
        leave.setVisibility(leaves == null ? GONE : VISIBLE);
        why.setVisibility(tip == null ? GONE : VISIBLE);
        setVisibility(VISIBLE);
        page.changed();
        // Not on Undo: the press that made the change may come twice.
        if (focused && tip == null) leave.requestFocus();
        if (tip != null && !counted) {
            counted = true;
            StreamTips.seen(getContext(), shown);
        }
    }

    private void hide() {
        if (getVisibility() == GONE) return;
        boolean focused = hasFocus();
        setVisibility(GONE);
        page.changed();
        if (focused) page.takeFocus();
    }

    /** Carries out an answer. A change that was made takes the tip's place; anything else waits for the next time. */
    private void act(StreamTips.Work work) {
        busy = true;
        StreamTips.act(getContext(), work, (fine, next) -> {
            busy = false;
            if (!fine && resumed) Toast.makeText(getContext(), R.string.native_error_generic, Toast.LENGTH_LONG).show();
            say(next != null && next.made != null ? next : null);
        });
    }

    private void onMain() {
        StreamTips.Shown about = shown;
        if (busy || about == null) return;
        Context context = getContext();
        if (about.tip == null) {
            act(() -> StreamTips.undo(context, about.undo, StreamTips.now()));
        } else if (about.tip.hint()) {
            answer(about, TipCalls.DISMISS);
        } else {
            act(() -> StreamTips.take(context, about.tip, StreamTips.now()) != StreamTips.Taken.FAILED);
        }
    }

    private void onLeave() {
        StreamTips.Shown about = shown;
        if (busy || about == null) return;
        if (about.tip != null) {
            answer(about, TipCalls.DISMISS);
            return;
        }
        Context context = getContext();
        shown = null;
        hide();
        act(() -> {
            TipBook.close(context);
            return true;
        });
    }

    private void answer(StreamTips.Shown about, String answer) {
        Context context = getContext();
        shown = null;
        hide();
        act(() -> {
            TipBook.answer(context, about.tip.id, answer, StreamTips.now());
            return true;
        });
    }

    private void onWhy() {
        StreamTips.Shown about = shown;
        if (busy || about == null || about.tip == null || !(getContext() instanceof Activity)) return;
        NavigationDialogBuilder dialog = new NavigationDialogBuilder(getContext());
        dialog.setTitle(R.string.stream_tip_why_title)
                .setMessage(new TipText(getContext()).why(about))
                .setPositiveButton(android.R.string.ok, null);
        UiHelper.showDialog(getContext(), dialog.create());
    }
}
