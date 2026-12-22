/** Test factory for constructing {@link WorkspaceBinding} with deterministic in-memory projections. */
package com.limelight.workstation;

import android.content.Context;

import java.util.function.Function;

/** Allows cross-package Robolectric tests to drive {@link WorkspaceBinding} without native handles. */
public final class WorkspaceBindings {
    private WorkspaceBindings() {
    }

    /** A session bridge that attaches to nothing, for a {@link WorkSessionController} in another package's test. */
    public static WorkSessionBridge sessionBridge() {
        return new WorkTestBridge();
    }

    /** One that can resume after {@link #dropConnection}. */
    public static WorkSessionBridge resumableBridge() {
        return new WorkTestBridge() {
            @Override public boolean supportsReconnect() {
                return true;
            }
        };
    }

    /** The network under a session goes away, and the session notices. */
    public static void dropConnection(WorkSessionController session, WorkSessionBridge bridge) {
        ((WorkTestBridge) bridge).connected = false;
        session.pollLive();
    }

    public static WorkspaceBinding fake(Context context, long handle, Function<String, String> handler) {
        return new WorkspaceBinding(context, handle, (boundHandle, action) -> handler.apply(action));
    }
}
