package com.limelight.binding.input.haptics;

import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbEndpoint;
import android.hardware.usb.UsbInterface;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

/**
 * Passive USB descriptor registry, activation policy, and monotonic-token route catalog for
 * hardware waveform haptics controllers (Sony DualSense USB UAC and Razer Kishi V2 / Ultra Sensa HD).
 *
 * <p>Matching is strictly descriptor-based and side-effect-free: no USB devices are opened or
 * claimed during discovery. Protocol architecture and conservative Kishi PID/interface matching
 * follow {@code qiin2333/moonlight-vplus} ({@code docs/controller-waveform-haptics.md},
 * {@code HapticBackendRegistry.kt}, GPL-3.0) with Razer Kishi wire-format facts originally
 * documented by {@code Geocld/PeaSyo} (AGPL-3.0).
 */
public final class WaveformBackendRegistry {
    public static final int VID_SONY = 0x054C;
    public static final int PID_DUALSENSE = 0x0CE6;
    public static final int PID_DUALSENSE_EDGE = 0x0DF2;

    public static final int VID_RAZER = 0x1532;
    public static final int PID_KISHI_V2_USB_C = 0x0719;
    public static final int PID_KISHI_ULTRA = 0x071A;
    public static final int PID_KISHI_V3 = 0x0721;
    public static final int PID_KISHI_V3_PRO = 0x0724;
    /** In HID mode. */
    public static final int PID_KISHI_V3_PRO_XL_HID = 0x0727;
    public static final int PID_KISHI_V3_PRO_XL = 0x0729;
    /** Shared Razer product ID explicitly excluded from automatic Kishi matching. */
    public static final int PID_RAZER_SHARED_EXCLUDED = 0x0037;

    public static final String PROFILE_DUALSENSE_USB = "dualsense-usb-uac";
    public static final String PROFILE_RAZER_KISHI_USB = "razer-kishi-usb-pcm";
    /** Vibration frames on interface 4 ({@link KishiFrames}). */
    public static final String PROFILE_RAZER_KISHI_FRAMES = "razer-kishi-usb-frames";

    public static final String TRANSPORT_KISHI_HID_PCM = "HID-PCM (4 kHz)";
    public static final String TRANSPORT_KISHI_FRAMES = "HD Haptics";
    public static final String TRANSPORT_KISHI_UAC = "USB Audio (UAC)";
    public static final String TRANSPORT_DUALSENSE_UAC = "USB Audio (48 kHz)";

    private static final Set<Integer> KISHI_PIDS = Collections.unmodifiableSet(new HashSet<>(Arrays.asList(
            PID_KISHI_V2_USB_C,
            PID_KISHI_ULTRA,
            PID_KISHI_V3,
            PID_KISHI_V3_PRO)));

    /** The models with vibration frames on interface 4. */
    private static final Set<Integer> KISHI_FRAME_PIDS = Collections.unmodifiableSet(new HashSet<>(Arrays.asList(
            PID_KISHI_ULTRA,
            PID_KISHI_V3_PRO,
            PID_KISHI_V3_PRO_XL_HID,
            PID_KISHI_V3_PRO_XL)));

    private static final Set<Integer> DUALSENSE_PIDS = Collections.unmodifiableSet(new HashSet<>(Arrays.asList(
            PID_DUALSENSE,
            PID_DUALSENSE_EDGE)));

    private static final List<ProtocolProfile> DEFAULT_PROFILES = Collections.unmodifiableList(Arrays.asList(
            new DualSenseUsbHapticProfile(),
            new KishiFrameHapticProfile(),
            new KishiUsbHapticProfile()));

    public enum Transport {
        USB,
        BLUETOOTH,
        ANDROID_INPUT
    }

    public enum Ownership {
        /** Output-only USB companion; Android InputDevice keeps controller input ownership. */
        OUTPUT_COMPANION,
        /** Full USB input driver (DualSenseController) owns input + audio waveform sink. */
        INPUT_DRIVER
    }

    public enum Availability {
        READY,
        INITIALIZING,
        NEEDS_PERMISSION,
        NEEDS_ASSOCIATION,
        BUSY,
        UNSUPPORTED_PATH,
        FAILED
    }

    public enum Evidence {
        CONFIRMED,
        PROVISIONAL
    }

    /** Immutable snapshot of a USB endpoint descriptor for pure unit-testable matching. */
    public static final class UsbEndpointDesc {
        public final int address;
        public final int attributes;
        public final int maxPacketSize;

        public UsbEndpointDesc(int address, int attributes, int maxPacketSize) {
            this.address = address;
            this.attributes = attributes;
            this.maxPacketSize = maxPacketSize;
        }

        public boolean isOut() {
            return (address & UsbConstants.USB_ENDPOINT_DIR_MASK) == UsbConstants.USB_DIR_OUT;
        }

        public boolean isInterrupt() {
            return (attributes & UsbConstants.USB_ENDPOINT_XFERTYPE_MASK) == UsbConstants.USB_ENDPOINT_XFER_INT;
        }

        public boolean isIsochronous() {
            return (attributes & UsbConstants.USB_ENDPOINT_XFERTYPE_MASK) == UsbConstants.USB_ENDPOINT_XFER_ISOC;
        }
    }

    /** Immutable snapshot of a USB interface descriptor. */
    public static final class UsbInterfaceDesc {
        public final int id;
        public final int alternateSetting;
        public final int interfaceClass;
        public final int interfaceSubclass;
        public final int interfaceProtocol;
        public final List<UsbEndpointDesc> endpoints;

        public UsbInterfaceDesc(
                int id,
                int alternateSetting,
                int interfaceClass,
                int interfaceSubclass,
                int interfaceProtocol,
                List<UsbEndpointDesc> endpoints) {
            this.id = id;
            this.alternateSetting = alternateSetting;
            this.interfaceClass = interfaceClass;
            this.interfaceSubclass = interfaceSubclass;
            this.interfaceProtocol = interfaceProtocol;
            this.endpoints = endpoints == null
                    ? Collections.emptyList()
                    : Collections.unmodifiableList(new ArrayList<>(endpoints));
        }
    }

    /** Passive identity + interface descriptor snapshot of a physical device. */
    public static final class DeviceIdentity {
        public final Transport transport;
        public final int vendorId;
        public final int productId;
        public final String deviceKey;
        public final String productName;
        public final List<UsbInterfaceDesc> interfaces;

        public DeviceIdentity(
                Transport transport,
                int vendorId,
                int productId,
                String deviceKey,
                String productName,
                List<UsbInterfaceDesc> interfaces) {
            this.transport = Objects.requireNonNull(transport);
            this.vendorId = vendorId;
            this.productId = productId;
            this.deviceKey = deviceKey != null ? deviceKey : "";
            this.productName = productName != null ? productName : "";
            this.interfaces = interfaces == null
                    ? Collections.emptyList()
                    : Collections.unmodifiableList(new ArrayList<>(interfaces));
        }

        /** Captures a passive descriptor snapshot from an Android {@link UsbDevice}. */
        public static DeviceIdentity fromUsbDevice(UsbDevice device) {
            List<UsbInterfaceDesc> ifaces = new ArrayList<>(device.getInterfaceCount());
            for (int i = 0; i < device.getInterfaceCount(); i++) {
                UsbInterface iface = device.getInterface(i);
                List<UsbEndpointDesc> eps = new ArrayList<>(iface.getEndpointCount());
                for (int j = 0; j < iface.getEndpointCount(); j++) {
                    UsbEndpoint ep = iface.getEndpoint(j);
                    eps.add(new UsbEndpointDesc(ep.getAddress(), ep.getAttributes(), ep.getMaxPacketSize()));
                }
                ifaces.add(new UsbInterfaceDesc(
                        iface.getId(),
                        iface.getAlternateSetting(),
                        iface.getInterfaceClass(),
                        iface.getInterfaceSubclass(),
                        iface.getInterfaceProtocol(),
                        eps));
            }
            String product = device.getProductName();
            if (product == null || product.trim().isEmpty()) {
                product = device.getDeviceName();
            }
            return new DeviceIdentity(
                    Transport.USB,
                    device.getVendorId(),
                    device.getProductId(),
                    device.getDeviceName(),
                    product,
                    ifaces);
        }
    }

    /** Output PCM format expected by a hardware waveform sink. */
    public static final class WaveformFormat {
        public final int sampleRateHz;
        public final int channelCount;
        public final int frameSamples;

        public WaveformFormat(int sampleRateHz, int channelCount, int frameSamples) {
            this.sampleRateHz = sampleRateHz;
            this.channelCount = channelCount;
            this.frameSamples = frameSamples;
        }
    }

    /** Matched waveform capability for a device. */
    public static final class Capability {
        public final String profileId;
        public final String displayName;
        public final Ownership ownership;
        public final Evidence evidence;
        public final int minApiLevel;
        public final WaveformFormat outputFormat;
        public final int matchedInterfaceId;
        public final String transportDetail;
        public final boolean sinkSupported;

        public Capability(
                String profileId,
                String displayName,
                Ownership ownership,
                Evidence evidence,
                int minApiLevel,
                WaveformFormat outputFormat,
                int matchedInterfaceId,
                String transportDetail,
                boolean sinkSupported) {
            this.profileId = profileId;
            this.displayName = displayName;
            this.ownership = ownership;
            this.evidence = evidence;
            this.minApiLevel = minApiLevel;
            this.outputFormat = outputFormat;
            this.matchedInterfaceId = matchedInterfaceId;
            this.transportDetail = transportDetail;
            this.sinkSupported = sinkSupported;
        }
    }

    /** Matched (device, capability) pair produced by passive discovery. */
    public static final class Candidate {
        public final DeviceIdentity device;
        public final Capability capability;

        public Candidate(DeviceIdentity device, Capability capability) {
            this.device = device;
            this.capability = capability;
        }
    }

    /** Stateless protocol profile matcher. */
    public interface ProtocolProfile {
        String id();
        Capability match(DeviceIdentity device);
    }

    /** Sony DualSense / DualSense Edge USB Audio Class waveform profile. */
    public static final class DualSenseUsbHapticProfile implements ProtocolProfile {
        @Override
        public String id() {
            return PROFILE_DUALSENSE_USB;
        }

        @Override
        public Capability match(DeviceIdentity device) {
            if (device.transport != Transport.USB
                    || device.vendorId != VID_SONY
                    || !DUALSENSE_PIDS.contains(device.productId)) {
                return null;
            }
            for (UsbInterfaceDesc iface : device.interfaces) {
                if (iface.interfaceClass != UsbConstants.USB_CLASS_AUDIO || iface.interfaceSubclass != 2) {
                    continue;
                }
                for (UsbEndpointDesc ep : iface.endpoints) {
                    if (ep.isOut() && ep.isIsochronous()) {
                        String name = device.productId == PID_DUALSENSE_EDGE ? "DualSense Edge" : "DualSense";
                        return new Capability(
                                PROFILE_DUALSENSE_USB,
                                name,
                                Ownership.INPUT_DRIVER,
                                Evidence.CONFIRMED,
                                22,
                                new WaveformFormat(48_000, 2, 192),
                                iface.id,
                                TRANSPORT_DUALSENSE_UAC,
                                true);
                    }
                }
            }
            return null;
        }
    }

    /**
     * Razer Kishi V2 / Ultra Sensa HD USB waveform profile.
     *
     * <p>Matches strictly by VID {@code 0x1532} and verified Kishi PIDs plus either the HID-PCM
     * haptics interface (interface 3, alt 0, class 3, single 64-byte OUT interrupt endpoint) or
     * a UAC Audio Streaming OUT interface descriptor. Shared PID {@code 0x0037} and name-only
     * heuristics are never matched.
     */
    public static final class KishiUsbHapticProfile implements ProtocolProfile {
        public static final int HAPTICS_INTERFACE_ID = 3;
        public static final int HAPTICS_MAX_PACKET_SIZE = 64;

        @Override
        public String id() {
            return PROFILE_RAZER_KISHI_USB;
        }

        @Override
        public Capability match(DeviceIdentity device) {
            if (device.transport != Transport.USB
                    || device.vendorId != VID_RAZER
                    || !KISHI_PIDS.contains(device.productId)) {
                return null;
            }
            String displayName = kishiDisplayName(device.productId, device.productName);
            // Primary path: verified HID-PCM haptics interface (interface 3, alt 0, HID, 1x 64B INT OUT).
            for (UsbInterfaceDesc iface : device.interfaces) {
                if (isKishiHidPcmInterface(iface)) {
                    return new Capability(
                            PROFILE_RAZER_KISHI_USB,
                            displayName,
                            Ownership.OUTPUT_COMPANION,
                            Evidence.PROVISIONAL,
                            26,
                            new WaveformFormat(4_000, 2, 12),
                            iface.id,
                            TRANSPORT_KISHI_HID_PCM,
                            true);
                }
            }
            // Secondary passive detection: UAC audio streaming OUT interface (reported clearly as unsupported sink layout until verified).
            for (UsbInterfaceDesc iface : device.interfaces) {
                if (iface.interfaceClass == UsbConstants.USB_CLASS_AUDIO && iface.interfaceSubclass == 2) {
                    for (UsbEndpointDesc ep : iface.endpoints) {
                        if (ep.isOut() && ep.isIsochronous()) {
                            return new Capability(
                                    PROFILE_RAZER_KISHI_USB,
                                    displayName,
                                    Ownership.OUTPUT_COMPANION,
                                    Evidence.PROVISIONAL,
                                    26,
                                    new WaveformFormat(48_000, 2, 192),
                                    iface.id,
                                    TRANSPORT_KISHI_UAC,
                                    false);
                        }
                    }
                }
            }
            return null;
        }

        public static boolean isKishiHidPcmInterface(UsbInterfaceDesc iface) {
            if (iface.id != HAPTICS_INTERFACE_ID
                    || iface.alternateSetting != 0
                    || iface.interfaceClass != UsbConstants.USB_CLASS_HID
                    || iface.endpoints.size() != 1) {
                return false;
            }
            UsbEndpointDesc ep = iface.endpoints.get(0);
            return ep.isOut() && ep.isInterrupt() && ep.maxPacketSize == HAPTICS_MAX_PACKET_SIZE;
        }

        private static String kishiDisplayName(int productId, String fallbackName) {
            if (fallbackName != null && !fallbackName.trim().isEmpty() && !fallbackName.startsWith("/dev/")) {
                return fallbackName.trim();
            }
            switch (productId) {
                case PID_KISHI_ULTRA:
                    return "Razer Kishi Ultra";
                case PID_KISHI_V3:
                    return "Razer Kishi V3";
                case PID_KISHI_V3_PRO:
                    return "Razer Kishi V3 Pro";
                case PID_KISHI_V3_PRO_XL_HID:
                case PID_KISHI_V3_PRO_XL:
                    return "Razer Kishi V3 Pro XL";
                case PID_KISHI_V2_USB_C:
                default:
                    return "Razer Kishi V2";
            }
        }
    }

    /**
     * The vibration interface of the Kishi Ultra and the V3 Pro models: number 4, HID, with an interrupt endpoint in each
     * direction. Their interface 3 takes settings, so {@link KishiUsbHapticProfile} never fits them.
     */
    public static final class KishiFrameHapticProfile implements ProtocolProfile {
        public static final int INTERFACE_ID = 4;

        /** Whether {@code device} is one of them, with that interface. */
        public static boolean matches(UsbDevice device) {
            return device != null && new KishiFrameHapticProfile().match(DeviceIdentity.fromUsbDevice(device)) != null;
        }

        @Override
        public String id() {
            return PROFILE_RAZER_KISHI_FRAMES;
        }

        @Override
        public Capability match(DeviceIdentity device) {
            if (device.transport != Transport.USB
                    || device.vendorId != VID_RAZER
                    || !KISHI_FRAME_PIDS.contains(device.productId)) {
                return null;
            }
            for (UsbInterfaceDesc iface : device.interfaces) {
                if (takesFrames(iface)) {
                    return new Capability(
                            PROFILE_RAZER_KISHI_FRAMES,
                            KishiUsbHapticProfile.kishiDisplayName(device.productId, device.productName),
                            Ownership.OUTPUT_COMPANION,
                            Evidence.PROVISIONAL,
                            26,
                            null,
                            iface.id,
                            TRANSPORT_KISHI_FRAMES,
                            true);
                }
            }
            return null;
        }

        private static boolean takesFrames(UsbInterfaceDesc iface) {
            if (iface.id != INTERFACE_ID
                    || iface.alternateSetting != 0
                    || iface.interfaceClass != UsbConstants.USB_CLASS_HID) {
                return false;
            }
            boolean out = false;
            boolean in = false;
            for (UsbEndpointDesc ep : iface.endpoints) {
                if (ep.isInterrupt()) {
                    out |= ep.isOut() && ep.maxPacketSize >= KishiFrames.REPORT_BYTES;
                    in |= !ep.isOut();
                }
            }
            return out && in;
        }
    }

    /** Pure activation decision table for a matched hardware waveform candidate. */
    public static final class ActivationPolicy {
        private ActivationPolicy() {}

        public static Availability evaluate(
                Candidate candidate,
                int apiLevel,
                boolean hasPermission,
                boolean uniquelyAssociated,
                boolean reservedByForwarding) {
            if (reservedByForwarding) {
                return Availability.BUSY;
            }
            if (apiLevel < candidate.capability.minApiLevel || !candidate.capability.sinkSupported) {
                return Availability.UNSUPPORTED_PATH;
            }
            if (candidate.capability.ownership == Ownership.OUTPUT_COMPANION && !uniquelyAssociated) {
                return Availability.NEEDS_ASSOCIATION;
            }
            if (!hasPermission) {
                return Availability.NEEDS_PERMISSION;
            }
            return Availability.INITIALIZING;
        }
    }

    /** Immutable UI/status snapshot of one discovered hardware waveform route. */
    public static final class RouteSnapshot {
        public final long token;
        public final String deviceKey;
        public final String profileId;
        public final String displayName;
        public final String transportDetail;
        public final Ownership ownership;
        public final Availability availability;
        public final short playerSlot;
        public final boolean playbackActive;
        public final boolean testing;
        public final boolean canRequestPermission;
        public final boolean canTest;

        public RouteSnapshot(
                long token,
                String deviceKey,
                String profileId,
                String displayName,
                String transportDetail,
                Ownership ownership,
                Availability availability,
                short playerSlot,
                boolean playbackActive,
                boolean testing,
                boolean canRequestPermission,
                boolean canTest) {
            this.token = token;
            this.deviceKey = deviceKey;
            this.profileId = profileId;
            this.displayName = displayName;
            this.transportDetail = transportDetail;
            this.ownership = ownership;
            this.availability = availability;
            this.playerSlot = playerSlot;
            this.playbackActive = playbackActive;
            this.testing = testing;
            this.canRequestPermission = canRequestPermission;
            this.canTest = canTest;
        }
    }

    /**
     * Thread-safe route table with monotonic session tokens per {@code deviceKey} so late async
     * USB open/permission callbacks from a detached or replaced route are cleanly ignored.
     */
    public static final class RouteCatalog {
        private final Map<String, RouteSnapshot> routes = new LinkedHashMap<>();
        private long nextToken = 1L;

        public synchronized long register(RouteSnapshot template) {
            long token = nextToken++;
            routes.put(template.deviceKey, new RouteSnapshot(
                    token,
                    template.deviceKey,
                    template.profileId,
                    template.displayName,
                    template.transportDetail,
                    template.ownership,
                    template.availability,
                    template.playerSlot,
                    template.playbackActive,
                    template.testing,
                    template.canRequestPermission,
                    template.canTest));
            return token;
        }

        public synchronized boolean updateAvailability(
                String deviceKey,
                long expectedToken,
                Availability availability,
                short playerSlot,
                boolean canRequestPermission,
                boolean canTest) {
            RouteSnapshot cur = routes.get(deviceKey);
            if (cur == null || cur.token != expectedToken) {
                return false;
            }
            routes.put(deviceKey, new RouteSnapshot(
                    cur.token,
                    cur.deviceKey,
                    cur.profileId,
                    cur.displayName,
                    cur.transportDetail,
                    cur.ownership,
                    availability,
                    playerSlot,
                    cur.playbackActive,
                    cur.testing,
                    canRequestPermission,
                    canTest));
            return true;
        }

        public synchronized boolean updateActivity(
                String deviceKey, long expectedToken, boolean playbackActive, boolean testing) {
            RouteSnapshot cur = routes.get(deviceKey);
            if (cur == null || cur.token != expectedToken) {
                return false;
            }
            routes.put(deviceKey, new RouteSnapshot(
                    cur.token,
                    cur.deviceKey,
                    cur.profileId,
                    cur.displayName,
                    cur.transportDetail,
                    cur.ownership,
                    cur.availability,
                    cur.playerSlot,
                    playbackActive,
                    testing,
                    cur.canRequestPermission,
                    cur.canTest));
            return true;
        }

        public synchronized RouteSnapshot get(String deviceKey) {
            return routes.get(deviceKey);
        }

        public synchronized boolean remove(String deviceKey) {
            return routes.remove(deviceKey) != null;
        }

        public synchronized void clear() {
            routes.clear();
        }

        public synchronized List<RouteSnapshot> snapshot() {
            return Collections.unmodifiableList(new ArrayList<>(routes.values()));
        }
    }

    private final List<ProtocolProfile> profiles;

    public WaveformBackendRegistry() {
        this(DEFAULT_PROFILES);
    }

    public WaveformBackendRegistry(List<ProtocolProfile> profiles) {
        this.profiles = Collections.unmodifiableList(new ArrayList<>(profiles));
    }

    /** Returns the first matching capability for a device, or null if unsupported. */
    public Candidate match(DeviceIdentity device) {
        if (device == null) {
            return null;
        }
        for (ProtocolProfile profile : profiles) {
            Capability cap = profile.match(device);
            if (cap != null) {
                return new Candidate(device, cap);
            }
        }
        return null;
    }

    /** Passively matches all eligible devices from a list of snapshots. */
    public List<Candidate> discover(Iterable<DeviceIdentity> devices) {
        List<Candidate> result = new ArrayList<>();
        if (devices == null) {
            return result;
        }
        for (DeviceIdentity dev : devices) {
            Candidate c = match(dev);
            if (c != null) {
                result.add(c);
            }
        }
        return result;
    }
}
