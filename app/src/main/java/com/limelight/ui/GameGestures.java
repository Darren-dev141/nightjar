package com.limelight.ui;

/**
 * Callback interface for stream gesture actions such as toggling the soft keyboard, and for controller mouse moves.
 */
public interface GameGestures {
    void toggleKeyboard();
    /** UI thread: the controller mouse sent a move. */
    void onControllerMouseMove();
    /**
     * UI thread: the lines of the picture the controller mouse crosses, which its speed follows; 0 while a game holds
     * the PC's cursor, where the stick turns a view.
     */
    int controllerMouseLines();
}
