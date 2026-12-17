/** Confirmed lifecycle, handoff, transfer and consent dialogs for Nightjar Work. */
package com.limelight.workstation;

import android.content.Context;
import android.content.DialogInterface;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.appcompat.app.AlertDialog;

import com.limelight.ui.NavigationDialogBuilder;

import java.util.List;

/**
 * Destructive or consent-sensitive Work actions always pass through an explicit confirmation.
 * The End workstation and Restart workstation dialogs keep Cancel focused by default and never
 * blur the surface behind them.
 */
public final class WorkLifecycleDialogs {
    public static final String CANCEL = "Cancel";
    public static final String RESTART = "Restart workstation";
    public static final String END = "End workstation";
    public static final String CONTINUE = "Continue";
    public static final String TRANSFER = "Transfer";
    public static final String ACCEPT = "Accept";
    public static final String RESUME = "Resume";

    private WorkLifecycleDialogs() {
    }

    /** Restart stops and restarts the listed workstation apps; it never reboots the PC. */
    public static AlertDialog confirmRestart(@NonNull Context context,
                                             @Nullable List<String> affectedApps,
                                             @NonNull Runnable onConfirm) {
        StringBuilder message = new StringBuilder();
        message.append("Restart stops and restarts the workstation's apps. The PC itself is not rebooted.");
        if (affectedApps != null && !affectedApps.isEmpty()) {
            message.append("\n\nAffected apps: ");
            for (int i = 0; i < affectedApps.size(); i++) {
                if (i > 0) message.append(", ");
                message.append(affectedApps.get(i));
            }
        } else {
            message.append("\n\nNo running apps were reported; the workstation's apps will be restarted.");
        }
        return confirm(context, "Restart workstation?", message.toString(), RESTART, onConfirm);
    }

    /** End signs the workstation out and can lose unsaved documents; Cancel is the default. */
    public static AlertDialog confirmEnd(@NonNull Context context, @NonNull Runnable onConfirm) {
        String message = "Ending the workstation signs it out. Unsaved documents and work may be lost."
                + "\n\nUse Disconnect instead to leave work running.";
        return confirm(context, "End workstation?", message, END, onConfirm);
    }

    /** Releases control so another granted device can take over while work and viewers stay. */
    public static AlertDialog confirmHandoff(@NonNull Context context, @NonNull Runnable onConfirm) {
        String message = "Release control so another granted device can take over?"
                + " Work keeps running and viewers stay connected.";
        return confirm(context, "Hand off control?", message, CONTINUE, onConfirm);
    }

    /** Explicit app transfer confirmation; it warns that the original window may change or close. */
    public static AlertDialog confirmTransfer(@NonNull Context context, long appId,
                                              long targetPresentation, @NonNull Runnable onConfirm) {
        String message = "Transfer app " + appId + " to presentation " + targetPresentation + "?"
                + " The original window may close or change on the PC. Nothing moves silently.";
        return confirm(context, "Transfer app?", message, TRANSFER, onConfirm);
    }

    /** Explicit consent for a new file offer or a resumed transfer. */
    public static AlertDialog confirmFileTransfer(@NonNull Context context, @NonNull String name,
                                                  boolean resuming, @NonNull Runnable onConfirm) {
        String message = resuming
                ? "Resume transferring \"" + name + "\"? Access, file identity and destination"
                        + " are rechecked and fresh consent is required."
                : "Accept \"" + name + "\"? Only this file offer is approved; nothing else is shared.";
        return confirm(context, resuming ? "Resume transfer?" : "Accept file?", message,
                resuming ? RESUME : ACCEPT, onConfirm);
    }

    private static AlertDialog confirm(Context context, String title, String message,
                                       String positive, Runnable onConfirm) {
        AlertDialog dialog = new NavigationDialogBuilder(context)
                .setTitle(title)
                .setMessage(message)
                .setPositiveButton(positive, (d, which) -> onConfirm.run())
                .setNegativeButton(CANCEL, (d, which) -> { })
                .create();
        dialog.setOnShowListener(d -> {
            // Cancel is the safe default for a stray controller or keyboard confirmation.
            dialog.getButton(DialogInterface.BUTTON_NEGATIVE).requestFocus();
        });
        dialog.show();
        return dialog;
    }
}
