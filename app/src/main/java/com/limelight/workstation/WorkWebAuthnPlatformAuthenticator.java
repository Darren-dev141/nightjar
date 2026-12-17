/** Android platform FIDO2 / CredentialManager adapter for Workstation WebAuthn CTAP2 bytes. */
package com.limelight.workstation;

import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import android.os.CancellationSignal;
import android.os.OutcomeReceiver;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.annotation.RequiresApi;

import android.credentials.CreateCredentialException;
import android.credentials.CreateCredentialRequest;
import android.credentials.CreateCredentialResponse;
import android.credentials.Credential;
import android.credentials.CredentialManager;
import android.credentials.CredentialOption;
import android.credentials.GetCredentialException;
import android.credentials.GetCredentialRequest;
import android.credentials.GetCredentialResponse;

import android.util.Base64;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Best-effort Android platform authenticator for Work WebAuthn. Incoming payloads are sanitized
 * CTAP2 commands ({@code 0x01 authenticatorMakeCredential} or {@code 0x02
 * authenticatorGetAssertion} followed by a CBOR parameter map); responses are clean CTAP2 bytes
 * (status byte plus CBOR map). On Android 14+ the call is routed through the platform
 * {@link CredentialManager} provider which can offer passkeys and connected USB-C/NFC security
 * keys. Older API levels, emulators without a provider, or unsupported CTAP2 payloads fail
 * gracefully through {@link WorkWebAuthnBridge.Authenticator.Callback#onError} and never sign
 * silently. No CBOR payloads or credentials are ever logged.
 */
final class WorkWebAuthnPlatformAuthenticator {
    private static final String TYPE_PUBLIC_KEY_CREDENTIAL =
            "androidx.credentials.TYPE_PUBLIC_KEY_CREDENTIAL";
    private static final String BUNDLE_KEY_REQUEST_JSON =
            "androidx.credentials.BUNDLE_KEY_REQUEST_JSON";
    private static final String BUNDLE_KEY_TYPE =
            "androidx.credentials.BUNDLE_KEY_TYPE";
    private static final String BUNDLE_KEY_RESPONSE_JSON =
            "androidx.credentials.BUNDLE_KEY_PUBLIC_KEY_CREDENTIAL_RESPONSE_JSON";

    private static final int CTAP2_MAKE_CREDENTIAL = 0x01;
    private static final int CTAP2_GET_ASSERTION = 0x02;
    private static final int CTAP2_OK = 0x00;

    private static final Object LOCK = new Object();
    private static long activeId;
    @Nullable private static CancellationSignal activeSignal;

    private WorkWebAuthnPlatformAuthenticator() {
    }

    static void perform(@Nullable Context context,
                        @NonNull WorkWebAuthnBridge.Request request,
                        @NonNull WorkWebAuthnBridge.Authenticator.Callback callback) {
        if (context == null) {
            callback.onError("platform WebAuthn unavailable");
            return;
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            callback.onError("platform WebAuthn requires Android 14 or newer");
            return;
        }
        byte[] commandAndCbor = request.cbor();
        if (commandAndCbor.length < 2) {
            callback.onError("unsupported WebAuthn payload");
            return;
        }
        int command = commandAndCbor[0] & 0xFF;
        if (command != CTAP2_MAKE_CREDENTIAL && command != CTAP2_GET_ASSERTION) {
            callback.onError("unsupported CTAP2 command");
            return;
        }
        String requestJson;
        String rpId;
        try {
            Map<Object, Object> params = Cbor.decodeMap(commandAndCbor, 1);
            rpId = resolveRpId(params, request.rpId());
            requestJson = buildWebAuthnRequestJson(command, params, rpId, request.timeoutMs());
        } catch (RuntimeException | JSONException invalid) {
            callback.onError("unsupported CTAP2 request");
            return;
        }
        try {
            Api34.perform(context, requestJson, rpId, command, callback);
        } catch (RuntimeException | LinkageError unavailable) {
            callback.onError(unavailable.getClass().getSimpleName());
        }
    }

    static void cancel() {
        synchronized (LOCK) {
            activeId++;
            CancellationSignal signal = activeSignal;
            activeSignal = null;
            if (signal != null) {
                try {
                    signal.cancel();
                } catch (RuntimeException ignored) {
                }
            }
        }
    }

    private static long beginOperation(CancellationSignal signal) {
        synchronized (LOCK) {
            activeId++;
            activeSignal = signal;
            return activeId;
        }
    }

    private static boolean finishOperation(long id) {
        synchronized (LOCK) {
            if (id != activeId) return false;
            activeSignal = null;
            return true;
        }
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private static final class Api34 {
        static void perform(@NonNull Context context, @NonNull String requestJson,
                            @NonNull String rpId, int command,
                            @NonNull WorkWebAuthnBridge.Authenticator.Callback callback) {
            CredentialManager manager = context.getSystemService(CredentialManager.class);
            if (manager == null) {
                callback.onError("platform credential provider unavailable");
                return;
            }
            CancellationSignal signal = new CancellationSignal();
            long id = beginOperation(signal);
            try {
                if (command == CTAP2_MAKE_CREDENTIAL) {
                    Bundle requestData = new Bundle();
                    requestData.putString(BUNDLE_KEY_REQUEST_JSON, requestJson);
                    Bundle candidateQuery = new Bundle();
                    candidateQuery.putString(BUNDLE_KEY_TYPE, TYPE_PUBLIC_KEY_CREDENTIAL);
                    // Non-browser apps cannot hold the privileged CREDENTIAL_MANAGER_SET_ORIGIN
                    // permission; pass rpId in requestJson and let the platform enforce origin policy.
                    CreateCredentialRequest create =
                            new CreateCredentialRequest.Builder(
                                    TYPE_PUBLIC_KEY_CREDENTIAL, requestData, candidateQuery)
                                    .build();
                    manager.createCredential(context, create, signal, Runnable::run,
                            new OutcomeReceiver<CreateCredentialResponse,
                                    CreateCredentialException>() {
                                @Override
                                public void onResult(@NonNull CreateCredentialResponse response) {
                                    if (!finishOperation(id)) return;
                                    deliverResponse(command, response.getData(), callback);
                                }

                                @Override
                                public void onError(@NonNull CreateCredentialException error) {
                                    if (!finishOperation(id)) return;
                                    callback.onError("platform WebAuthn cancelled or unavailable");
                                }
                            });
                } else {
                    Bundle requestData = new Bundle();
                    requestData.putString(BUNDLE_KEY_REQUEST_JSON, requestJson);
                    Bundle candidateQuery = new Bundle();
                    candidateQuery.putString(BUNDLE_KEY_TYPE, TYPE_PUBLIC_KEY_CREDENTIAL);
                    CredentialOption option = new CredentialOption.Builder(
                            TYPE_PUBLIC_KEY_CREDENTIAL, requestData, candidateQuery).build();
                    GetCredentialRequest get = new GetCredentialRequest.Builder(new Bundle())
                            .addCredentialOption(option)
                            .build();
                    manager.getCredential(context, get, signal, Runnable::run,
                            new OutcomeReceiver<GetCredentialResponse, GetCredentialException>() {
                                @Override
                                public void onResult(@NonNull GetCredentialResponse response) {
                                    if (!finishOperation(id)) return;
                                    Credential credential = response.getCredential();
                                    Bundle data = credential == null ? null : credential.getData();
                                    deliverResponse(command, data, callback);
                                }

                                @Override
                                public void onError(@NonNull GetCredentialException error) {
                                    if (!finishOperation(id)) return;
                                    callback.onError("platform WebAuthn cancelled or unavailable");
                                }
                            });
                }
            } catch (RuntimeException unavailable) {
                finishOperation(id);
                callback.onError("platform WebAuthn unavailable");
            }
        }

        private static void deliverResponse(int command, @Nullable Bundle data,
                                            @NonNull WorkWebAuthnBridge.Authenticator.Callback cb) {
            String responseJson = extractResponseJson(data);
            if (responseJson == null) {
                cb.onError("platform WebAuthn returned no credential");
                return;
            }
            try {
                byte[] cbor = buildCtap2Response(command, responseJson);
                cb.onResponse(cbor);
            } catch (RuntimeException | JSONException invalid) {
                cb.onError("unsupported platform WebAuthn response");
            }
        }
    }

    @Nullable
    private static String extractResponseJson(@Nullable Bundle data) {
        if (data == null) return null;
        String direct = data.getString(BUNDLE_KEY_RESPONSE_JSON);
        if (direct != null && !direct.isEmpty()) return direct;
        for (String key : data.keySet()) {
            if (key == null) continue;
            String lower = key.toLowerCase(java.util.Locale.ROOT);
            if (lower.contains("json") || lower.contains("response")) {
                Object raw = data.get(key);
                if (raw instanceof String && !((String) raw).isEmpty()) {
                    return (String) raw;
                }
            }
        }
        return null;
    }

    // ------------------------------------------------------------------
    // CTAP2 CBOR <-> WebAuthn JSON adapter
    // ------------------------------------------------------------------

    @SuppressWarnings("unchecked")
    private static String resolveRpId(Map<Object, Object> params, String fallbackRpId)
            throws JSONException {
        Object rp = mapGet(params, 2);
        if (rp instanceof Map) {
            Object id = mapGet((Map<Object, Object>) rp, "id");
            if (id instanceof String && !((String) id).isEmpty()) return (String) id;
        }
        Object text = mapGet(params, "rpId");
        if (text instanceof String && !((String) text).isEmpty()) return (String) text;
        if (mapGet(params, "rp") instanceof Map) {
            Object id = mapGet((Map<Object, Object>) mapGet(params, "rp"), "id");
            if (id instanceof String && !((String) id).isEmpty()) return (String) id;
        }
        return fallbackRpId;
    }

    @SuppressWarnings("unchecked")
    private static String buildWebAuthnRequestJson(int command, Map<Object, Object> params,
                                                   String rpId, int timeoutMs) throws JSONException {
        JSONObject json = new JSONObject();
        if (command == CTAP2_GET_ASSERTION) {
            byte[] clientDataHash = firstBytes(mapGet(params, 2), mapGet(params, 1));
            byte[] hash = clientDataHash != null ? clientDataHash : new byte[0];
            json.put("rpId", rpId);
            json.put("challenge", base64Url(hash));
            json.put("timeout", Math.max(1, Math.min(timeoutMs, WorkWebAuthnBridge.MAX_TIMEOUT_MS)));
            json.put("userVerification", "preferred");
            Object allowList = mapGet(params, 3);
            if (allowList instanceof List && !((List<?>) allowList).isEmpty()) {
                JSONArray credentials = new JSONArray();
                for (Object entry : (List<?>) allowList) {
                    if (!(entry instanceof Map)) continue;
                    Object id = mapGet((Map<Object, Object>) entry, "id");
                    if (!(id instanceof byte[])) continue;
                    JSONObject descriptor = new JSONObject();
                    descriptor.put("type", "public-key");
                    descriptor.put("id", base64Url((byte[]) id));
                    credentials.put(descriptor);
                }
                if (credentials.length() > 0) json.put("allowCredentials", credentials);
            }
            return json.toString();
        }
        // makeCredential (0x01)
        byte[] clientDataHash = firstBytes(mapGet(params, 1), mapGet(params, "clientDataHash"));
        if (clientDataHash == null) clientDataHash = new byte[0];
        Object rpRaw = mapGet(params, 2);
        String rpName = rpId;
        if (rpRaw instanceof Map) {
            Object name = mapGet((Map<Object, Object>) rpRaw, "name");
            if (name instanceof String && !((String) name).isEmpty()) rpName = (String) name;
        }
        Object userRaw = mapGet(params, 3);
        byte[] userId = new byte[]{(byte) 0x01};
        String userName = "workstation";
        String userDisplay = "Workstation";
        if (userRaw instanceof Map) {
            Map<Object, Object> user = (Map<Object, Object>) userRaw;
            Object id = mapGet(user, "id");
            if (id instanceof byte[]) userId = (byte[]) id;
            Object name = mapGet(user, "name");
            if (name instanceof String) userName = (String) name;
            Object display = mapGet(user, "displayName");
            if (display instanceof String) userDisplay = (String) display;
        }
        JSONObject rp = new JSONObject();
        rp.put("id", rpId);
        rp.put("name", rpName);
        JSONObject user = new JSONObject();
        user.put("id", base64Url(userId));
        user.put("name", userName);
        user.put("displayName", userDisplay);
        JSONArray algorithms = new JSONArray();
        Object paramsRaw = mapGet(params, 4);
        if (paramsRaw instanceof List) {
            for (Object entry : (List<?>) paramsRaw) {
                if (!(entry instanceof Map)) continue;
                Object alg = mapGet((Map<Object, Object>) entry, "alg");
                if (alg instanceof Number) {
                    JSONObject param = new JSONObject();
                    param.put("type", "public-key");
                    param.put("alg", ((Number) alg).intValue());
                    algorithms.put(param);
                }
            }
        }
        if (algorithms.length() == 0) {
            JSONObject es256 = new JSONObject();
            es256.put("type", "public-key");
            es256.put("alg", -7);
            algorithms.put(es256);
        }
        json.put("challenge", base64Url(clientDataHash));
        json.put("rp", rp);
        json.put("user", user);
        json.put("pubKeyCredParams", algorithms);
        json.put("timeout", Math.max(1, Math.min(timeoutMs, WorkWebAuthnBridge.MAX_TIMEOUT_MS)));
        json.put("attestation", "none");
        return json.toString();
    }

    @Nullable
    private static byte[] firstBytes(@Nullable Object first, @Nullable Object second) {
        if (first instanceof byte[]) return (byte[]) first;
        if (second instanceof byte[]) return (byte[]) second;
        return null;
    }

    private static byte[] buildCtap2Response(int command, String responseJson)
            throws JSONException {
        JSONObject response = new JSONObject(responseJson);
        JSONObject inner = response.optJSONObject("response");
        if (inner == null) throw new JSONException("missing response");
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        out.write(CTAP2_OK);
        if (command == CTAP2_GET_ASSERTION) {
            String rawId = response.optString("rawId", response.optString("id", ""));
            byte[] credentialId = decodeBase64Url(rawId);
            if (credentialId.length == 0) throw new JSONException("missing credential id");
            byte[] authData = decodeBase64Url(inner.optString("authenticatorData", ""));
            byte[] clientDataJson = decodeBase64Url(inner.optString("clientDataJSON", ""));
            byte[] signature = decodeBase64Url(inner.optString("signature", ""));
            if (authData.length == 0 || signature.length == 0) {
                throw new JSONException("missing assertion fields");
            }
            byte[] clientDataHash = sha256(clientDataJson);
            byte[] fullAuthData = new byte[authData.length + clientDataHash.length];
            System.arraycopy(authData, 0, fullAuthData, 0, authData.length);
            System.arraycopy(clientDataHash, 0, fullAuthData, authData.length, clientDataHash.length);

            Map<Object, Object> credential = new LinkedHashMap<>();
            credential.put("id", credentialId);
            credential.put("type", "public-key");
            Map<Object, Object> map = new LinkedHashMap<>();
            map.put(1, credential);
            map.put(2, fullAuthData);
            map.put(3, signature);
            String userHandle = inner.optString("userHandle", "");
            if (!userHandle.isEmpty()) {
                Map<Object, Object> user = new LinkedHashMap<>();
                user.put("id", decodeBase64Url(userHandle));
                map.put(4, user);
            }
            Cbor.encode(out, map);
            return out.toByteArray();
        }
        String attestationObject = inner.optString("attestationObject", "");
        byte[] attestationBytes = decodeBase64Url(attestationObject);
        if (attestationBytes.length == 0) throw new JSONException("missing attestation object");
        Map<Object, Object> att = Cbor.decodeMap(attestationBytes, 0);
        Object fmt = mapGet(att, "fmt");
        Object authData = mapGet(att, "authData");
        Object attStmt = mapGet(att, "attStmt");
        if (!(fmt instanceof String) || !(authData instanceof byte[])) {
            throw new JSONException("invalid attestation object");
        }
        Map<Object, Object> map = new LinkedHashMap<>();
        map.put(1, fmt);
        map.put(2, authData);
        if (attStmt instanceof Map) map.put(3, attStmt);
        else map.put(3, new LinkedHashMap<Object, Object>());
        Cbor.encode(out, map);
        return out.toByteArray();
    }

    private static byte[] decodeBase64Url(@Nullable String text) {
        if (text == null || text.isEmpty()) return new byte[0];
        try {
            return Base64.decode(text, Base64.URL_SAFE | Base64.NO_WRAP | Base64.NO_PADDING);
        } catch (IllegalArgumentException invalid) {
            try {
                return Base64.decode(text, Base64.URL_SAFE | Base64.NO_WRAP);
            } catch (IllegalArgumentException stillInvalid) {
                return new byte[0];
            }
        }
    }

    private static String base64Url(@NonNull byte[] bytes) {
        return Base64.encodeToString(bytes, Base64.URL_SAFE | Base64.NO_WRAP | Base64.NO_PADDING);
    }

    private static byte[] sha256(@NonNull byte[] data) {
        try {
            return MessageDigest.getInstance("SHA-256").digest(data);
        } catch (java.security.NoSuchAlgorithmException impossible) {
            throw new IllegalStateException("SHA-256 unavailable");
        }
    }

    @Nullable
    private static Object mapGet(Map<Object, Object> map, int key) {
        if (map.containsKey(key)) return map.get(key);
        Object numeric = map.get((long) key);
        if (numeric != null) return numeric;
        return map.get(String.valueOf(key));
    }

    @Nullable
    private static Object mapGet(Map<Object, Object> map, String key) {
        if (map.containsKey(key)) return map.get(key);
        return null;
    }

    /** Minimal strict CBOR codec for CTAP2 maps carrying byte/text/integer values. */
    static final class Cbor {
        private Cbor() {
        }

        static Map<Object, Object> decodeMap(byte[] data, int offset) {
            Reader reader = new Reader(data, offset);
            Object value = reader.read(0);
            if (!(value instanceof Map)) throw new IllegalArgumentException("CBOR map expected");
            @SuppressWarnings("unchecked")
            Map<Object, Object> map = (Map<Object, Object>) value;
            return map;
        }

        static void encode(ByteArrayOutputStream out, Object value) {
            write(out, value, 0);
        }

        private static void write(ByteArrayOutputStream out, Object value, int depth) {
            if (depth > 16) throw new IllegalArgumentException("CBOR nesting too deep");
            if (value == null) {
                writeType(out, 7, 22);
            } else if (value instanceof Boolean) {
                writeType(out, 7, ((Boolean) value) ? 21 : 20);
            } else if (value instanceof Integer || value instanceof Long) {
                long number = ((Number) value).longValue();
                if (number >= 0) {
                    writeType(out, 0, number);
                } else {
                    writeType(out, 1, -1 - number);
                }
            } else if (value instanceof byte[]) {
                byte[] bytes = (byte[]) value;
                writeType(out, 2, bytes.length);
                out.write(bytes, 0, bytes.length);
            } else if (value instanceof String) {
                byte[] utf8 = ((String) value).getBytes(StandardCharsets.UTF_8);
                writeType(out, 3, utf8.length);
                out.write(utf8, 0, utf8.length);
            } else if (value instanceof List) {
                List<?> list = (List<?>) value;
                writeType(out, 4, list.size());
                for (Object item : list) write(out, item, depth + 1);
            } else if (value instanceof Map) {
                Map<?, ?> map = (Map<?, ?>) value;
                writeType(out, 5, map.size());
                for (Map.Entry<?, ?> entry : map.entrySet()) {
                    write(out, entry.getKey(), depth + 1);
                    write(out, entry.getValue(), depth + 1);
                }
            } else {
                throw new IllegalArgumentException("unsupported CBOR value");
            }
        }

        private static void writeType(ByteArrayOutputStream out, int major, long value) {
            if (value < 0) throw new IllegalArgumentException("negative CBOR length");
            int prefix = major << 5;
            if (value < 24) {
                out.write(prefix | (int) value);
            } else if (value <= 0xFF) {
                out.write(prefix | 24);
                out.write((int) value);
            } else if (value <= 0xFFFF) {
                out.write(prefix | 25);
                out.write((int) ((value >> 8) & 0xFF));
                out.write((int) (value & 0xFF));
            } else if (value <= 0xFFFFFFFFL) {
                out.write(prefix | 26);
                for (int shift = 24; shift >= 0; shift -= 8) {
                    out.write((int) ((value >> shift) & 0xFF));
                }
            } else {
                out.write(prefix | 27);
                for (int shift = 56; shift >= 0; shift -= 8) {
                    out.write((int) ((value >> shift) & 0xFF));
                }
            }
        }

        private static final class Reader {
            private final byte[] data;
            private int position;

            Reader(byte[] data, int offset) {
                if (data == null || offset < 0 || offset > data.length) {
                    throw new IllegalArgumentException("invalid CBOR buffer");
                }
                this.data = data;
                this.position = offset;
            }

            Object read(int depth) {
                if (depth > 16) throw new IllegalArgumentException("CBOR nesting too deep");
                if (position >= data.length) throw new IllegalArgumentException("truncated CBOR");
                int initial = data[position++] & 0xFF;
                int major = initial >>> 5;
                long value = readLength(initial & 0x1F);
                switch (major) {
                    case 0: return value;
                    case 1: return -1 - value;
                    case 2: {
                        int length = requireLength(value);
                        byte[] bytes = new byte[length];
                        System.arraycopy(data, position, bytes, 0, length);
                        position += length;
                        return bytes;
                    }
                    case 3: {
                        int length = requireLength(value);
                        String text = new String(data, position, length, StandardCharsets.UTF_8);
                        position += length;
                        return text;
                    }
                    case 4: {
                        int length = requireLength(value);
                        List<Object> list = new ArrayList<>(Math.min(length, 64));
                        for (int i = 0; i < length; i++) list.add(read(depth + 1));
                        return list;
                    }
                    case 5: {
                        int length = requireLength(value);
                        Map<Object, Object> map = new LinkedHashMap<>();
                        for (int i = 0; i < length; i++) {
                            Object key = read(depth + 1);
                            Object item = read(depth + 1);
                            map.put(key, item);
                        }
                        return map;
                    }
                    case 6:
                        return read(depth + 1);
                    case 7: {
                        if (value == 20) return Boolean.FALSE;
                        if (value == 21) return Boolean.TRUE;
                        if (value == 22 || value == 23) return null;
                        if (value == 25) {
                            if (position + 2 > data.length) throw new IllegalArgumentException("truncated CBOR");
                            position += 2;
                            return null;
                        }
                        if (value == 26) {
                            if (position + 4 > data.length) throw new IllegalArgumentException("truncated CBOR");
                            position += 4;
                            return null;
                        }
                        if (value == 27) {
                            if (position + 8 > data.length) throw new IllegalArgumentException("truncated CBOR");
                            position += 8;
                            return null;
                        }
                        return null;
                    }
                    default:
                        throw new IllegalArgumentException("invalid CBOR major type");
                }
            }

            private long readLength(int additional) {
                if (additional < 24) return additional;
                switch (additional) {
                    case 24: {
                        require(1);
                        return data[position++] & 0xFFL;
                    }
                    case 25: {
                        require(2);
                        long v = ((data[position] & 0xFFL) << 8) | (data[position + 1] & 0xFFL);
                        position += 2;
                        return v;
                    }
                    case 26: {
                        require(4);
                        long v = 0;
                        for (int i = 0; i < 4; i++) v = (v << 8) | (data[position++] & 0xFFL);
                        return v;
                    }
                    case 27: {
                        require(8);
                        long v = 0;
                        for (int i = 0; i < 8; i++) v = (v << 8) | (data[position++] & 0xFFL);
                        if (v < 0) throw new IllegalArgumentException("CBOR length too large");
                        return v;
                    }
                    default:
                        throw new IllegalArgumentException("indefinite CBOR not supported");
                }
            }

            private int requireLength(long length) {
                if (length < 0 || length > data.length - position) {
                    throw new IllegalArgumentException("CBOR length out of bounds");
                }
                return (int) length;
            }

            private void require(int count) {
                if (position + count > data.length) {
                    throw new IllegalArgumentException("truncated CBOR");
                }
            }
        }
    }
}
