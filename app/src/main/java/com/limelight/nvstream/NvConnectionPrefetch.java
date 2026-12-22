/**
 * A stream's first request, the PC's state, sent while the app still waits for its video surface.
 * Only a read: a start that never comes leaves nothing behind on the PC.
 */
package com.limelight.nvstream;

import com.limelight.nvstream.http.NvHTTP;

import org.xmlpull.v1.XmlPullParserException;

import java.io.IOException;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.FutureTask;
import java.util.function.LongSupplier;

final class NvConnectionPrefetch {
    /** The PC's client that asked, for the requests that follow, and its answer. */
    static final class Answer {
        final NvHTTP http;
        final String serverInfo;

        Answer(NvHTTP http, String serverInfo) {
            this.http = http;
            this.serverInfo = serverInfo;
        }
    }

    /**
     * An older answer is asked for again. The surface takes a tenth of a second; a start that waited longer waited for
     * the stream before it, whose end changes what the PC runs.
     */
    static final long FRESH_MS = 1_000;

    private final FutureTask<Answer> request;
    private final LongSupplier clock;
    private final long askedAt;

    /** Sends the request on a thread of its own. `clock` counts milliseconds. */
    NvConnectionPrefetch(Callable<Answer> ask, LongSupplier clock) {
        this.clock = clock;
        this.askedAt = clock.getAsLong();
        this.request = new FutureTask<>(ask);
        Thread thread = new Thread(request, "Stream prefetch");
        thread.setDaemon(true);
        thread.start();
    }

    /**
     * The answer for a start that begins now, waited for as its own request would be. Null when there is none to use,
     * and the start asks itself: it is too old, or the request failed before the start began.
     */
    Answer take() throws IOException, XmlPullParserException, InterruptedException {
        boolean endedBefore = request.isDone();
        if (clock.getAsLong() - askedAt > FRESH_MS) return null;
        try {
            return request.get();
        } catch (ExecutionException e) {
            if (endedBefore) return null;
            // The start waited for this failure as for its own; asking again would double the wait for a PC that is off.
            Throwable cause = e.getCause();
            if (cause instanceof IOException) throw (IOException) cause;
            if (cause instanceof XmlPullParserException) throw (XmlPullParserException) cause;
            if (cause instanceof RuntimeException) throw (RuntimeException) cause;
            throw new IOException(cause);
        }
    }
}
