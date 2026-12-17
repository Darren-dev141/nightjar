/** Nightjar's typed Paired Work session control transport. */
package com.limelight.nativeapi;

import com.limelight.nvstream.jni.Json;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * Paired Work controller session control ({@code /api/native/v1/workstation/*}). Gate on the
 * host's current native {@code workstation.control.v1} listing and this device's live Work grant
 * (view or control); gaming grants alone never enable it. The opaque attachment travels only in
 * the bounded request body and is never put into a URL, log line or cache. The session reply is a
 * ticket or a structured refusal; the other routes answer their full state or a structured error.
 */
public final class NativeWorkstation {
    /** The native feature string that advertises these endpoints. */
    public static final String FEATURE = "workstation.control.v1";
    /** The client's request body bound, matching the host's 16 KiB limit. */
    public static final int MAX_REQUEST_BYTES = 16 * 1024;
    /** The ALPN every attachment ticket names. */
    public static final String WORK_ALPN = "rubylight-work/1";
    /** Additive peripheral class for controller-only security keys (WebAuthn). */
    public static final String PERIPHERAL_SECURITY_KEY = "security_key";

    private NativeWorkstation() {
    }

    // Keep the full u64 bit pattern in Java longs. Emit an unsigned decimal
    // integer on the wire, including when Java's sign bit is set.
    private static Number unsigned(long bits) {
        if (bits >= 0) return bits;
        return BigInteger.valueOf(bits & Long.MAX_VALUE).setBit(Long.SIZE - 1);
    }

    private static Json.Obj envelope(String attachment, long generation, long requestId,
                                     Json.Obj operation) {
        Json.Obj root = Json.obj();
        if (attachment != null && !attachment.isEmpty()) {
            root.put("attachment", attachment);
        }
        root.put("generation", unsigned(generation))
                .put("request_id", unsigned(requestId))
                .put("operation", operation);
        return root;
    }

    /** One typed request for {@code POST /workstation/session}. */
    public static final class SessionRequest {
        private final String attachment;
        private final long generation;
        private final long requestId;
        private final long expectedGeneration;
        private final long expectedRevision;
        private final Json.Obj action;

        private SessionRequest(String attachment, long generation, long requestId,
                               long expectedGeneration, long expectedRevision, Json.Obj action) {
            this.attachment = attachment;
            this.generation = generation;
            this.requestId = requestId;
            this.expectedGeneration = expectedGeneration;
            this.expectedRevision = expectedRevision;
            this.action = action;
        }

        /** Brings the workstation up (or takes control of a detached one). No attachment yet. */
        public static SessionRequest start(long generation, long requestId) {
            return new SessionRequest(null, generation, requestId, 0, 0,
                    Json.obj().put("action", "start"));
        }

        /** Reattaches to a detached workstation as its controller. No attachment yet. */
        public static SessionRequest resume(long generation, long requestId,
                                            long expectedGeneration, long expectedRevision) {
            return new SessionRequest(null, generation, requestId,
                    expectedGeneration, expectedRevision, Json.obj().put("action", "resume"));
        }

        /** Joins as a viewer; a view grant suffices. No attachment yet. */
        public static SessionRequest watch(long generation, long requestId,
                                           long expectedGeneration, long expectedRevision) {
            return new SessionRequest(null, generation, requestId,
                    expectedGeneration, expectedRevision, Json.obj().put("action", "watch"));
        }

        /** Releases control so another granted device can take it; work and viewers stay. */
        public static SessionRequest handoff(String attachment, long generation, long requestId,
                                             long expectedGeneration, long expectedRevision) {
            return new SessionRequest(attachment, generation, requestId,
                    expectedGeneration, expectedRevision, Json.obj().put("action", "handoff"));
        }

        /** Ends this device's own visit; work keeps running. */
        public static SessionRequest disconnect(String attachment, long generation, long requestId,
                                                long expectedGeneration, long expectedRevision) {
            return new SessionRequest(attachment, generation, requestId,
                    expectedGeneration, expectedRevision, Json.obj().put("action", "disconnect"));
        }

        /** Stops and restarts the workstation's apps; the PC is never rebooted. Needs the flag. */
        public static SessionRequest restart(String attachment, long generation, long requestId,
                                             long expectedGeneration, long expectedRevision,
                                             boolean confirmRestart) {
            return new SessionRequest(attachment, generation, requestId, expectedGeneration,
                    expectedRevision, Json.obj().put("action", "restart")
                            .put("confirm_restart", confirmRestart));
        }

        /** Signs the workstation out; unsaved work may be lost. Needs the flag. */
        public static SessionRequest end(String attachment, long generation, long requestId,
                                         long expectedGeneration, long expectedRevision,
                                         boolean confirmEnd) {
            return new SessionRequest(attachment, generation, requestId, expectedGeneration,
                    expectedRevision, Json.obj().put("action", "end")
                            .put("confirm_end", confirmEnd));
        }

        Json.Obj toJson() {
            Json.Obj root = Json.obj();
            if (attachment != null && !attachment.isEmpty()) {
                root.put("attachment", attachment);
            }
            root.put("generation", unsigned(generation))
                    .put("request_id", unsigned(requestId))
                    .put("expected_generation", unsigned(expectedGeneration))
                    .put("expected_revision", unsigned(expectedRevision))
                    .put("action", action);
            return root;
        }

        @Override
        public String toString() {
            return "NativeWorkstation.SessionRequest{generation=" + generation
                    + ",requestId=" + requestId + "}";
        }
    }

    /** One typed request for the other five {@code /workstation/*} routes. */
    public static final class OperationRequest {
        private final String attachment;
        private final long generation;
        private final long requestId;
        private final Json.Obj operation;

        private OperationRequest(String attachment, long generation, long requestId,
                                 Json.Obj operation) {
            this.attachment = attachment;
            this.generation = generation;
            this.requestId = requestId;
            this.operation = operation;
        }

        /** {@code POST /workstation/viewers} list ({@code {"op":"list"}}). */
        public static OperationRequest viewersList(String attachment, long generation, long requestId) {
            return new OperationRequest(attachment, generation, requestId, Json.obj().put("op", "list"));
        }

        /** {@code POST /workstation/displays} get ({@code {"op":"get"}}). */
        public static OperationRequest displaysGet(String attachment, long generation, long requestId) {
            return new OperationRequest(attachment, generation, requestId, Json.obj().put("op", "get"));
        }

        /** {@code POST /workstation/apps} list ({@code {"op":"list"}}). */
        public static OperationRequest appsList(String attachment, long generation, long requestId) {
            return new OperationRequest(attachment, generation, requestId, Json.obj().put("op", "list"));
        }

        /** {@code POST /workstation/apps} launch ({@code {"op":"launch"}}). */
        public static OperationRequest appsLaunch(String attachment, long generation, long requestId,
                                                  long appId) {
            return new OperationRequest(attachment, generation, requestId,
                    Json.obj().put("op", "launch").put("app_id", unsigned(appId)));
        }

        /** {@code POST /workstation/apps} close one app's window ({@code {"op":"close_window"}}). */
        public static OperationRequest appsCloseWindow(String attachment, long generation, long requestId,
                                                       long appId) {
            return new OperationRequest(attachment, generation, requestId,
                    Json.obj().put("op", "close_window").put("app_id", unsigned(appId)));
        }

        /** {@code POST /workstation/manage} list processes ({@code {"op":"list_processes"}}). */
        public static OperationRequest manageListProcesses(String attachment, long generation,
                                                           long requestId) {
            return new OperationRequest(attachment, generation, requestId,
                    Json.obj().put("op", "list_processes"));
        }

        /** {@code POST /workstation/manage} open the terminal; needs the terminal grant. */
        public static OperationRequest manageOpenTerminal(String attachment, long generation,
                                                          long requestId) {
            return new OperationRequest(attachment, generation, requestId,
                    Json.obj().put("op", "open_terminal"));
        }

        /** {@code POST /workstation/browser} issue ({@code {"op":"issue"}}). */
        public static OperationRequest browserIssue(String attachment, long generation, long requestId,
                                                    long seconds) {
            return new OperationRequest(attachment, generation, requestId,
                    Json.obj().put("op", "issue").put("seconds", seconds));
        }

        /** {@code POST /workstation/browser} revoke ({@code {"op":"revoke"}}). */
        public static OperationRequest browserRevoke(String attachment, long generation, long requestId,
                                                     String token) {
            return new OperationRequest(attachment, generation, requestId,
                    Json.obj().put("op", "revoke").put("token", token));
        }

        Json.Obj toJson() {
            return envelope(attachment, generation, requestId, operation);
        }

        @Override
        public String toString() {
            return "NativeWorkstation.OperationRequest{generation=" + generation
                    + ",requestId=" + requestId + "}";
        }
    }

    /** The attachment ticket from a session action. */
    public static final class AttachmentTicket {
        /** Opaque; never logged or cached. */
        public final String token;
        public final long generation;
        /** {@code "control"} or {@code "viewer"}. */
        public final String role;
        /** Opaque presentation scope the ticket covers. */
        public final String scope;
        public final String workAlpn;
        public final int workPort;

        AttachmentTicket(Json.Obj json) {
            this.token = json.getString("attachment_token");
            this.generation = json.getUnsignedLong("generation");
            this.role = json.getString("role");
            this.scope = json.getString("scope");
            this.workAlpn = json.getString("work_alpn");
            this.workPort = json.getInt("work_port");
        }

        @Override
        public String toString() {
            return "NativeWorkstation.AttachmentTicket{generation=" + generation
                    + ",role=" + role + "}";
        }
    }

    /** A structured refusal from {@code POST /workstation/session}. */
    public static final class Refused {
        public final String reason;
        /** Plain English the UI can show as it is. */
        public final String message;

        Refused(Json.Obj json) {
            this.reason = json.getString("reason");
            this.message = json.getString("message");
        }

        @Override
        public String toString() {
            return "NativeWorkstation.Refused{reason=" + reason + "}";
        }
    }

    /** The host's answer for {@code POST /workstation/session}: a ticket or a refusal. */
    public static final class SessionReply {
        public final long requestId;
        public final AttachmentTicket ticket;
        public final Refused refused;

        private SessionReply(long requestId, AttachmentTicket ticket, Refused refused) {
            this.requestId = requestId;
            this.ticket = ticket;
            this.refused = refused;
        }

        static SessionReply parse(Json.Obj json) {
            String result = json.getString("result");
            long requestId = json.getUnsignedLong("request_id");
            if ("ticket".equals(result)) {
                return new SessionReply(requestId, new AttachmentTicket(json.getObject("ticket")), null);
            }
            if ("refused".equals(result)) {
                Json.Obj refused = Json.obj()
                        .put("reason", json.getString("reason"))
                        .put("message", json.getString("message"));
                return new SessionReply(requestId, null, new Refused(refused));
            }
            throw new Json.SyntaxException("unknown workstation session reply: " + result);
        }

        public boolean isTicket() { return ticket != null; }
        public boolean isRefused() { return refused != null; }

        @Override
        public String toString() {
            return "NativeWorkstation.SessionReply{requestId=" + requestId + "}";
        }
    }

    /** Optional additive workstation capabilities; defaults to false for older hosts. */
    public static final class Capabilities {
        /** True only when the host passed live child-session security-key isolation checks. */
        public final boolean securityKey;

        Capabilities(boolean securityKey) {
            this.securityKey = securityKey;
        }

        static Capabilities fromJson(Json.Obj json) {
            Json.Obj raw = json == null ? null : json.optObject("capabilities");
            return new Capabilities(raw != null && raw.optBoolean("security_key", false));
        }
    }

    /** The workstation's status: phase, members and this device's grants. */
    public static final class Status {
        public final long revision;
        public final long generation;
        /** {@code "active"}, {@code "detached"}, {@code "blocked"} or {@code "ended"}. */
        public final String phase;
        public final boolean ready;
        public final Json.Obj controller;
        public final List<Json.Obj> viewers;
        public final Json.Obj caller;
        public final Capabilities capabilities;

        Status(Json.Obj json) {
            this.revision = json.getUnsignedLong("revision");
            this.generation = json.getUnsignedLong("generation");
            this.phase = json.getString("phase");
            this.ready = json.optBoolean("ready", false);
            this.controller = json.isNull("controller") ? null : json.getObject("controller");
            Json.Arr rawViewers = json.optArray("viewers");
            List<Json.Obj> viewers = new ArrayList<>();
            for (int i = 0; rawViewers != null && i < rawViewers.length(); i++) {
                viewers.add(rawViewers.getObject(i));
            }
            this.viewers = Collections.unmodifiableList(viewers);
            this.caller = json.getObject("caller");
            this.capabilities = Capabilities.fromJson(json);
        }

        @Override
        public String toString() {
            return "NativeWorkstation.Status{revision=" + revision + ",phase=" + phase + "}";
        }
    }
}
