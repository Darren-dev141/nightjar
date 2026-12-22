#!/bin/sh
# Nightjar Flatpak launcher for x86_64: prefers a working host Gamescope WSI
# Vulkan layer over the Flatpak runtime extension so SteamOS Gaming Mode HDR
# and VRR swapchains use the host compositor's matching layer, falling back
# cleanly to the runtime extension whenever the host layer is absent or fails
# its dlopen probe.
#
# Adapted from Nonary/moonlight-qt (`packaging/flatpak/moonlight-gamescope-launcher.sh`,
# GPL-3.0, commits 505f4a75450c, 409a0d7bfdbc, aba1c92c66fe).

nightjar=/app/lib/nightjar/nightjar
layer=/var/run/host/usr/lib/libVkLayer_FROG_gamescope_wsi_x86_64.so
host_cxx=/var/run/host/usr/lib/libstdc++.so.6
loader=/lib64/ld-linux-x86-64.so.2
probe=/app/libexec/probe-gamescope-wsi
host_layer_dir=/app/share/nightjar/vulkan/implicit_layer.d

# `nightjar json` answers other programs and never opens a window: nothing to probe for.
[ "${1:-}" = json ] && exec "$nightjar" "$@"

# Returns 0 on SteamOS 3.10+ (where the host Gamescope WSI layer may require
# the host C++ runtime). Older SteamOS releases and non-SteamOS hosts never
# preload host libstdc++.so.6 so an older host library cannot shadow the
# Freedesktop runtime's newer C++ ABI.
is_steamos_preload_safe()
{
    id=
    version=
    # Flatpak exposes the real host release at /run/host/os-release (--filesystem=host-os:ro).
    [ -r /run/host/os-release ] || return 1
    while IFS='=' read -r key value; do
        case "$value" in
            \"*\"|\'*\') value=${value#?}; value=${value%?} ;;
        esac
        case "$key" in
            ID) id=$value ;;
            VERSION_ID) version=$value ;;
        esac
    done < /run/host/os-release

    [ "$id" = steamos ] || return 1
    case "$version" in
        *.*)
            major=${version%%.*}
            rest=${version#*.}
            minor=${rest%%.*}
            ;;
        *) return 1 ;;
    esac
    case "$major" in
        ''|*[!0-9]*) return 1 ;;
    esac
    case "$minor" in
        ''|*[!0-9]*) return 1 ;;
    esac
    if [ "$major" -gt 3 ] || { [ "$major" -eq 3 ] && [ "$minor" -ge 10 ]; }; then
        return 0
    fi
    return 1
}

prefer_host_wsi()
{
    # Keep the host-layer manifest outside XDG_DATA_DIRS/vulkan so the runtime
    # extension stays the untouched fallback unless our probe succeeds; the
    # Vulkan loader searches VK_ADD_IMPLICIT_LAYER_PATH ahead of XDG_DATA_DIRS.
    # Respect an explicit user VK_IMPLICIT_LAYER_PATH override.
    if [ -z "${VK_IMPLICIT_LAYER_PATH:-}" ] && [ -d "$host_layer_dir" ]; then
        export VK_ADD_IMPLICIT_LAYER_PATH="$host_layer_dir${VK_ADD_IMPLICIT_LAYER_PATH:+:$VK_ADD_IMPLICIT_LAYER_PATH}"
    fi
}

if [ "${ENABLE_GAMESCOPE_WSI:-}" = 1 ] && [ "${DISABLE_GAMESCOPE_WSI:-}" != 1 ] &&
   [ -r "$layer" ] && [ -x "$probe" ]; then
    if "$probe"; then
        prefer_host_wsi
    elif is_steamos_preload_safe && [ -r "$host_cxx" ] &&
         "$loader" --preload "$host_cxx" "$probe"; then
        prefer_host_wsi
        # Keep the sandbox runtime intact and preserve Nightjar's executable
        # identity. Nightjar restores LD_PRELOAD from NIGHTJAR_FLATPAK_SAVED_PRELOAD
        # during startup before spawning any child processes.
        NIGHTJAR_FLATPAK_SAVED_PRELOAD="${LD_PRELOAD+x$LD_PRELOAD}" \
        LD_PRELOAD="$host_cxx${LD_PRELOAD:+:$LD_PRELOAD}" exec "$nightjar" "$@"
    fi
fi

exec "$nightjar" "$@"
