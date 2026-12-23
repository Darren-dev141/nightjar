package com.limelight.ui;

import android.content.Context;
import android.graphics.Bitmap;
import android.util.AttributeSet;
import android.view.View;
import android.widget.ImageView;
import android.widget.TextView;

import com.google.android.material.color.MaterialColors;
import com.limelight.R;

/**
 * A picture to choose for a game (picture_card.xml): two by three like a cover, whatever width its grid gives it. The one the
 * game has now carries a mark, the one being fetched turns.
 */
public final class PictureCard extends CoverCard {
    private View frame;

    public PictureCard(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    @Override
    protected void onFinishInflate() {
        super.onFinishInflate();
        frame = findViewById(R.id.console_cover_frame);
        // Without a picture yet it is a control on the sheet; a cover's own placeholder has the sheet's colour in the dark.
        ((PosterImageView) image()).setPlaceholder(MaterialColors.getColor(this, R.attr.glassControlFill));
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        frame.getLayoutParams().height = Math.round(MeasureSpec.getSize(widthSpec) * 1.5f);
        super.onMeasure(widthSpec, heightSpec);
    }

    /** What a cover loader binds: the picture, and the tile of a game without one. */
    public ImageView image() {
        return findViewById(R.id.console_cover);
    }

    public TextView tile() {
        return findViewById(R.id.console_cover_text);
    }

    /** What it is, under the picture and for TalkBack; a cover among covers has no words under it. */
    public void setName(CharSequence name, boolean shown) {
        TextView title = findViewById(R.id.console_title);
        title.setText(name);
        title.setVisibility(shown ? VISIBLE : GONE);
        setContentDescription(name);
    }

    /** A picture, or the empty frame for null. */
    public void setArt(Bitmap art) {
        if (art == null) image().setImageDrawable(null);
        else ArtFit.show(image(), art);
    }

    /** A symbol in the frame's middle, for a way to a picture instead of one. */
    public void setSymbol(int icon) {
        ImageView image = image();
        image.setScaleType(ImageView.ScaleType.CENTER);
        image.setImageResource(icon);
    }

    /** The game has this picture now. */
    public void setMarked(boolean marked) {
        findViewById(R.id.picture_mark).setVisibility(marked ? VISIBLE : GONE);
        setSelected(marked);
    }

    /** It was chosen and is on its way. */
    public void setBusy(boolean busy) {
        findViewById(R.id.picture_busy).setVisibility(busy ? VISIBLE : GONE);
        image().setAlpha(busy ? .4f : 1f);
    }
}
