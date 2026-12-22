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
 * The stream tip on Home and on the PC list: one sentence, the change as a button, "Not now" and "Why?". It is part of
 * the page, so it covers nothing, and it appears only on a page in front with room for it. After a change it says what
 * was set and offers Undo.
 */
public final class TipCard extends LinearLayout {
    /** The screen the card stands on. */
    public interface Page {
        /** Whether the card may stand there now: nothing else asks for the player's attention in its place. */
        boolean hasRoom();
        /** The card came, went or says something else. */
        void changed();
        /** The card goes while a button of it has the focus. */
        void takeFocus();
    }

    private Page page;
    private TextView sentence;
    private TextView main, leave, why;
    private final Runnable reload = this::load;
    private boolean resumed;
    /** A tap waits for its answer; a second one must not count. */
    private boolean busy;
    private int generation;
    private StreamTips.Shown shown;

    public TipCard(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    @Override
    protected void onFinishInflate() {
        super.onFinishInflate();
        sentence = findViewById(R.id.stream_tip_sentence);
        main = findViewById(R.id.stream_tip_main);
        leave = findViewById(R.id.stream_tip_leave);
        why = findViewById(R.id.stream_tip_why);
        main.setOnClickListener(v -> onMain());
        leave.setOnClickListener(v -> onLeave());
        why.setOnClickListener(v -> onWhy());
        if (GlassForm.of(getContext()) != GlassForm.PHONE) {
            // Wide and low: the words beside the buttons.
            setOrientation(HORIZONTAL);
            LayoutParams words = (LayoutParams) findViewById(R.id.stream_tip_text).getLayoutParams();
            words.width = 0;
            words.weight = 1;
            LayoutParams buttons = (LayoutParams) findViewById(R.id.stream_tip_buttons).getLayoutParams();
            buttons.width = ViewGroup.LayoutParams.WRAP_CONTENT;
            buttons.topMargin = 0;
            buttons.setMarginStart(getResources().getDimensionPixelSize(R.dimen.space_l));
        }
    }

    public void attach(Page page) {
        this.page = page;
    }

    /** The page came to the front. */
    public void resume() {
        resumed = true;
        StreamTips.listen(reload);
        load();
    }

    /** The page is no longer in front. */
    public void pause() {
        resumed = false;
        generation++;
        busy = false;
        StreamTips.unlisten(reload);
    }

    /** Whether there is room may have changed. */
    public void roomChanged() {
        if (!page.hasRoom()) hide();
        else if (resumed && getVisibility() != VISIBLE) load();
    }

    /** The button a D-pad enters the card by; null while the card is not there. */
    public View entry() {
        if (getVisibility() != VISIBLE || getDescendantFocusability() == FOCUS_BLOCK_DESCENDANTS) return null;
        return main.getVisibility() == VISIBLE ? main : leave;
    }

    /** A card scrolled away is no stop for a D-pad. */
    public void setReachable(boolean reachable) {
        int wanted = reachable ? FOCUS_AFTER_DESCENDANTS : FOCUS_BLOCK_DESCENDANTS;
        if (getDescendantFocusability() != wanted) setDescendantFocusability(wanted);
    }

    private void load() {
        if (!resumed || busy) return;
        int mine = ++generation;
        if (StreamTips.quiet(getContext()) || !page.hasRoom()) {
            hide();
            return;
        }
        if (StreamTips.done() != null) {
            bindDone(StreamTips.done());
            return;
        }
        // The activity: the settings depend on the screen it is on.
        Context context = getContext();
        StreamTips.run(() -> {
            StreamTips.Shown found = StreamTips.load(context, StreamTips.now());
            StreamTips.post(() -> {
                if (mine != generation || !resumed) return;
                if (!page.hasRoom()) hide();
                else if (StreamTips.done() != null) bindDone(StreamTips.done());
                else if (found == null) hide();
                else bind(found);
            });
        });
    }

    private void bind(StreamTips.Shown found) {
        TipText text = new TipText(getContext());
        String says = text.sentence(found.tip);
        if (says == null) {
            hide();
            return;
        }
        shown = found;
        show(says, text.change(found.tip), text.leave(found.tip), true);
    }

    private void bindDone(StreamTips.Done done) {
        shown = null;
        boolean focused = hasFocus();
        TipText text = new TipText(getContext());
        show(text.done(done), done.undo == null ? null : getResources().getString(R.string.stream_tip_undo),
                getResources().getString(android.R.string.ok), false);
        // Not on Undo: the press that made the change may come twice.
        if (focused) leave.requestFocus();
    }

    private void show(String says, String mainText, String leaveText, boolean explains) {
        if (!says.contentEquals(sentence.getText())) sentence.setText(says);
        main.setText(mainText);
        main.setVisibility(mainText == null ? GONE : VISIBLE);
        leave.setText(leaveText);
        why.setVisibility(explains ? VISIBLE : GONE);
        setVisibility(VISIBLE);
        page.changed();
    }

    private void hide() {
        shown = null;
        if (getVisibility() == GONE) return;
        boolean focused = hasFocus();
        setVisibility(GONE);
        page.changed();
        if (focused) page.takeFocus();
    }

    private void onMain() {
        if (busy) return;
        Context context = getContext();
        StreamTips.Done done = StreamTips.done();
        if (shown == null) {
            if (done == null || done.undo == null) return;
            busy = true;
            StreamTips.run(() -> {
                boolean undone = StreamTips.undo(context, done.undo, StreamTips.now());
                StreamTips.post(() -> {
                    busy = false;
                    if (undone) StreamTips.setDone(null);
                    finish(undone);
                });
            });
            return;
        }
        StreamTips.Shown taken = shown;
        busy = true;
        StreamTips.run(() -> {
            StreamTips.Result result = StreamTips.take(context, taken.tip, StreamTips.now());
            StreamTips.post(() -> {
                busy = false;
                if (result.taken != StreamTips.Taken.DONE) {
                    finish(result.taken != StreamTips.Taken.FAILED);
                    return;
                }
                StreamTips.Done made = new StreamTips.Done(taken.tip.to, taken.pcName, result.undo);
                StreamTips.setDone(made);
                if (resumed) bindDone(made);
            });
        });
    }

    /** The card is through; a change that could not be written is said. */
    private void finish(boolean fine) {
        if (!fine && resumed) Toast.makeText(getContext(), R.string.native_error_generic, Toast.LENGTH_LONG).show();
        hide();
    }

    private void onLeave() {
        if (busy) return;
        if (shown == null) {
            StreamTips.setDone(null);
            hide();
            return;
        }
        answer(shown, TipCalls.NOT_NOW);
    }

    private void answer(StreamTips.Shown about, String answer) {
        Context context = getContext().getApplicationContext();
        StreamTips.run(() -> TipBook.answer(context, about.tip.id, answer, StreamTips.now()));
        hide();
    }

    private void onWhy() {
        StreamTips.Shown about = shown;
        if (busy || about == null || !(getContext() instanceof Activity)) return;
        NavigationDialogBuilder dialog = new NavigationDialogBuilder(getContext());
        dialog.setTitle(R.string.stream_tip_why_title)
                .setMessage(new TipText(getContext()).why(about))
                .setPositiveButton(android.R.string.ok, null);
        // A missed promise has "Keep" for that.
        if (!about.tip.missed) {
            dialog.setNeutralButton(R.string.stream_tip_never, (asked, which) -> answer(about, TipCalls.NEVER));
        }
        UiHelper.showDialog(getContext(), dialog.create());
    }
}
