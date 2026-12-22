package com.limelight.console;

import android.app.Activity;
import android.widget.Toast;

import com.limelight.LimeLog;
import com.limelight.R;
import com.limelight.computers.GameAction;
import com.limelight.nativeapi.ConsoleRepository;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.utils.ServerHelper;

import java.util.Collections;
import java.util.List;
import java.util.concurrent.Executor;
import java.util.function.Consumer;

/**
 * A new read of what a PC runs, between the answer to "Quit the game?" and the quit. A PC names its running game only to
 * the device it belongs to: for any other the last library read is all a screen has, no poll tells it of a change, and
 * neither Close game nor {@code /cancel} says which game it means.
 */
final class RunningGameRead implements Runnable {
    private final Activity activity;
    private final ConsoleRepository repository;
    private final NvApp app;
    private final ComputerDetails pc;
    private final Consumer<ConsoleSnapshot> then;
    private final Toast quitting;

    private RunningGameRead(Activity activity, ConsoleRepository repository, NvApp app, ComputerDetails pc,
                            Consumer<ConsoleSnapshot> then) {
        this.activity = activity;
        this.repository = repository;
        this.app = app;
        this.pc = new ComputerDetails(pc);
        this.then = then;
        // The read can take seconds on a slow connection.
        quitting = ServerHelper.showQuitting(activity, app);
    }

    /** The PC's own reports do not say what runs there, so they cannot confirm the game a question named. */
    static boolean needed(ComputerDetails pc) {
        return !pc.hasRunningGame();
    }

    /**
     * {@code then} gets the read on the UI thread; an empty one, which confirms no game, when it failed. It gets none
     * once the player left the screen, and a message says that {@code app} was not quit.
     */
    static void start(Activity activity, Executor worker, ConsoleRepository repository, NvApp app, ComputerDetails pc,
                      Consumer<ConsoleSnapshot> then) {
        RunningGameRead read = new RunningGameRead(activity, repository, app, pc, then);
        if (repository == null) read.answer(ConsoleSnapshot.empty());
        else worker.execute(read);
    }

    /** For what a worker had not begun when its screen shut it down. */
    static void dropped(List<Runnable> waiting) {
        for (Runnable task : waiting) if (task instanceof RunningGameRead) ((RunningGameRead) task).notQuit();
    }

    @Override
    public void run() {
        ConsoleSnapshot read = ConsoleSnapshot.empty();
        try {
            read = repository.refresh(Collections.singletonList(pc));
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        } catch (RuntimeException e) {
            LimeLog.warning("The running game could not be read before quitting it: " + e);
        }
        ConsoleSnapshot answer = read;
        activity.runOnUiThread(() -> answer(answer));
    }

    private void answer(ConsoleSnapshot read) {
        if (!GameAction.inFront(activity)) {
            notQuit();
            return;
        }
        quitting.cancel();
        then.accept(read);
    }

    private void notQuit() {
        quitting.cancel();
        Toast.makeText(activity.getApplicationContext(),
                activity.getString(R.string.applist_quit_screen_left, app.getAppName()), Toast.LENGTH_LONG).show();
    }
}
