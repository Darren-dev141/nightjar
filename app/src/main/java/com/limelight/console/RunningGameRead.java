package com.limelight.console;

import android.app.Activity;

import com.limelight.LimeLog;
import com.limelight.nativeapi.ConsoleRepository;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nvstream.http.ComputerDetails;

import java.util.Collections;
import java.util.concurrent.Executor;
import java.util.function.Consumer;

/**
 * A new read of what a PC runs, between the answer to "Quit the game?" and the quit. A PC names its running game only to
 * the device it belongs to: for any other the last library read is all a screen has, no poll tells it of a change, and
 * neither Close game nor {@code /cancel} says which game it means.
 */
final class RunningGameRead {
    private RunningGameRead() {}

    /** The PC's own reports do not say what runs there, so they cannot confirm the game a question named. */
    static boolean needed(ComputerDetails pc) {
        return !pc.hasRunningGame();
    }

    /** {@code then} gets the read on the UI thread; an empty one, which confirms no game, when it failed. */
    static void start(Activity activity, Executor worker, ConsoleRepository repository, ComputerDetails pc,
                      Consumer<ConsoleSnapshot> then) {
        if (repository == null) {
            then.accept(ConsoleSnapshot.empty());
            return;
        }
        ComputerDetails asked = new ComputerDetails(pc);
        worker.execute(() -> {
            ConsoleSnapshot read = ConsoleSnapshot.empty();
            try {
                read = repository.refresh(Collections.singletonList(asked));
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            } catch (RuntimeException e) {
                LimeLog.warning("The running game could not be read before quitting it: " + e);
            }
            ConsoleSnapshot answer = read;
            activity.runOnUiThread(() -> then.accept(answer));
        });
    }
}
