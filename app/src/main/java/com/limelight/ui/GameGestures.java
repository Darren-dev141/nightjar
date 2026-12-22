package com.limelight.ui;

/**
 * Callback interface for stream gesture actions such as toggling the soft keyboard, and for controller mouse moves.
 */
public interface GameGestures {
    void toggleKeyboard();
    /** UI thread: the controller mouse sent a move. */
    void onControllerMouseMove();
}
