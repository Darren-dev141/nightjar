# Nightjar for PS5 (homebrew) — port plan

Goal: a PlayStation 5 homebrew payload, `nightjar-ps5.elf`, that runs Nightjar's own
Rust streaming engine on the console: pair once with a PC running Sunshine, Apollo,
Vibepollo or Rubylight, browse its games, and stream them with the DualSense.

Fork branch: `ps5-port` on `Darren-dev141/nightjar`. Upstream: `RamazanKara/nightjar`
(GPL-3.0-only).

This document is the plan of record for the fork; `protocol/ps5/README.md` is the
build/deploy runbook.

## Status (2026-12-25)

- Fork `Darren-dev141/nightjar` created; branch `ps5-port` carries `docs/PS5-PORT.md`,
  `protocol/ps5/` (Phase 0 crate, target JSON, cargo config, `build.sh`, vendored
  `ps5-std-rt`) and the `ps5` workspace member.
- **Phase 0 builds and links**: `nightjar-core` (with `ring`, `rustls`, `rsa`,
  `rusty_enet`, the workspace crates and Rust's FreeBSD `std`) compiles for
  `x86_64-sie-ps5-std` and links through `prospero-clang` into
  `nightjar-ps5.elf` — ELF 64-bit LSB PIE, x86-64 FreeBSD, 1.42 MB, 3 LOAD segments,
  ~460 engine/crypto symbols — on WSL Ubuntu 26.04, rustc 1.103.0-nightly
  (2026-12-24), ps5-payload-sdk v0.50, LLVM 23.1.8.
- **Next**: get fresh payloads running on the 14.42 chain (see the console section
  below), then Phase 1 (host HTTPS + session with a counting decoder).

### First console run (2026-12-25, PS5 on firmware 14.42, ElNino jailbreak)

- Console found on the LAN with elfldr on 9021, Payload Manager 0.6.6 on 8084 and
  ShadowMountPlus on 10101. `nightjar-ps5.elf` (phase 0, and the toast + TCP 9955
  report version) uploads and the loader transfers it (`Loader transfer complete`,
  1.45 MB), then the kernel log shows `[NPTXO] proc_name: payload.elf, exit_time:
  ~2800 usec` plus a coredump for the payload. No stdout reached the sender's socket
  and nothing answered on 9955.
- The same happens with two known-good references pushed the same way: the SDK
  v0.50 `samples/hello_world` ELF (exit ~1300 usec) and `neokuze/ps5-rust`'s
  `hello_std` std payload (no 9955 listener, no toast seen from the PC).
  Payloads launched by the console's own Payload Manager earlier (`ps5upload`,
  `kstuff-mja00`, `shadowmountplus`) are alive, so the loader works for those.
- Open question: what breaks fresh payloads on this 14.42 chain — the loader
  version the ElNino chain injects, the 9021 push path, or SDK-v0.50 linkage
  against 14.42 modules. Next probes: launch a known-good repo payload (e.g.
  `ps5-smbd`) through PM and confirm it binds its port; compare the running
  `elfldr.elf` with repo elfldr v0.28; bisect a payload down to a bare `_exit(0)`
  and look for a marker file under `/data`.

## Why this is worth doing and can work

- **Nightjar already splits engine from frontend.** `nightjar-core` (Rust, `std`) owns
  pairing, host HTTP/TLS, RTSP/SDP, the ENet control stream, input queues, video and
  audio receive with FEC, timing. A frontend implements three traits and nothing more:
  `session::VideoDecoder`, `session::AudioRenderer`, `session::Listener`, and feeds
  `session::InputQueue`. The Android app (Kotlin UI + JNI), the desktop app
  (SDL3/egui/FFmpeg) and the TV app are three such frontends.
- **The engine has no platform C.** `nightjar-core` and its workspace crates contain no
  `.c`/`.cpp`/asm of their own; the only C is `ring`'s. Its Linux/Android-only paths
  (`recvmmsg` batching, `usbfs`, `SO_PRIORITY`) are already behind
  `cfg(target_os = "linux" | "android")`, so a FreeBSD-family target naturally takes the
  plain-recv, no-USB, no-QoS path.
- **PS5 already runs Rust with `std`.** `neokuze/ps5-rust` provides the
  `x86_64-sie-ps5-std` target (FreeBSD `std` over the PS5 Payload SDK, built with
  nightly `build-std`) plus `ps5-std-rt`, a glue crate that bridges the FreeBSD 11
  kernel's gaps (getrandom over `arc4random_buf`, `stat`/`dirent`/`kevent` struct
  layouts, `accept4`, `fcntl(F_DUPFD_CLOEXEC)`, rest-mode-safe blocking `recv`).
  `ring`, `rustls` HTTPS and `tokio` are reported working on firmware 13.60.
- **PS5 homebrew already has every frontend primitive.** Other Moonlight clients on the
  same SDK prove the pieces on real hardware:
  - unsigned-payload display: `sceSystemServiceHideSplashScreen()`,
    `sceVideoOutOpen(0xFF, 0, 0, NULL)`, `sceVideoOutSetBufferAttribute2` +
    `sceVideoOutRegisterBuffers2`, `sceVideoOutSubmitFlip` (ps5-payload-dev/SDL path used
    by RetroArch; `br1cks4t1ts/ps5-moonlight/docs/RESEARCH.md`);
  - hardware H.264/HEVC (incl. HDR10) decode through **VideoDec2 + AGC**, 1080p/1440p/4K,
    30–120 fps (`LedyBacer/ProsperoLight`, `Oliv3rmoon/Datura`);
  - audio out via `sceAudioOut`, DualSense via `scePad`;
  - OpenGL 4.6 + EGL (1080p/1440p/4K) and SDL2 if a GUI is wanted
    (`blackbearreloaded/ps5-opengl`), Vulkan 1.4 via `mihawk-99/PS5_Vulkan`.
- **Opus is already pure Rust** in the desktop client (`sonora`), so the audio path
  needs no libopus port.

## Architecture

```
                    +-----------------------------------+
                    |  nightjar-core  (unchanged)       |
  Moonlight host <->|  TLS/HTTP, RTSP, ENet, FEC,       |
  (UDP/TCP)         |  control, input queue, timing     |
                    +--------+-----------+--------------+
                             |           |
              impl VideoDecoder     impl AudioRenderer     impl Listener   -> InputQueue
                             |           |                      |
                    +--------v-----------v----------------------v--------+
                    |  nightjar-ps5  (protocol/ps5, this fork)           |
                    |  video: VideoDec2 -> AGC / VideoOut buffers        |
                    |  audio: sonora Opus -> sceAudioOut                 |
                    |  input: scePad (DualSense, touchpad, gyro)         |
                    |  store: /data/nightjar (config, keys, hosts)       |
                    |  ui:    phase 3 (egui_glow on ps5-opengl, or ImGui)|
                    +----------------------------------------------------+
```

New workspace member `protocol/ps5` (not in `default-members`, like `desktop`, so the
normal host build and tests are untouched). The fork keeps the desktop/Android/webOS
crates compiling as before; all PS5 code lives in `protocol/ps5/`.

What each desktop piece becomes on PS5:

| Nightjar desktop (`protocol/desktop*`) | PS5 frontend (`protocol/ps5`) |
| --- | --- |
| SDL3 GPU renderer + HLSL/SPIR-V shaders | AGC-drawn video planes presented via `sceVideoOutSubmitFlip` (phase 2); shader effects dropped until later |
| FFmpeg / VAAPI / VideoToolbox decode | VideoDec2 hardware decode (H.264 → HEVC → HDR10), phase 2 |
| PyroWave GPU decode (Vulkan interop) | deferred (stretch): needs a Vulkan/AGC path on PS5 (`PS5_Vulkan`) |
| sonora Opus + SDL audio | sonora Opus + `sceAudioOut` |
| SDL gamepad / DualSense HID | `scePad` DualSense (buttons, sticks, touchpad-as-mouse, gyro) |
| `mdns-sd` discovery, `directories` config store | host address in a config file first; mDNS over UDP multicast later; `/data/nightjar/` as the store (`HOME=/data/nightjar` lets `nightjar-desktop-config` reuse its settings/hosts store if the `directories` crate builds for the target) |
| egui 0.37 on SDL3 GPU | phase 3: egui_glow on `ps5-opengl` EGL, or ImGui + SDL2 fork; until then a config file and console output |

## Phases

**Phase 0 — toolchain and link proof (this branch).** `protocol/ps5` builds a payload
that links `nightjar-core` (plus `ring`, `rustls`, `webpki-roots`) for
`x86_64-sie-ps5-std` and runs on the console: `std` starts, `ring::SystemRandom` fills
through the emulated `getrandom`, a rustls `ClientConfig` with `webpki-roots`
constructs, `nightjar_core::session::now_us()` is callable. Output goes to the ELF
loader's socket. Exit criterion: the log lines on the console.

**Phase 1 — engine on the console, no picture.** Reuse the headless shape of
`nightjar-cli`: read `/data/nightjar/host.json` (address), do the paired-host HTTPS
GET (`/serverinfo`) via nightjar-core, then start a `Session` against Sunshine with a
counting `VideoDecoder`, `SilentAudio` and a logging `Listener`; report frames/s,
audio packets and RTT over the loader socket. Proves TLS, ENet, UDP video, FEC and the
FreeBSD-11 socket gaps under real stream load before any hardware work.

**Phase 2 — first stream on screen.** Implement the PS5 frontend for real:
VideoDec2 decode of H.264 at 1080p60 presented through AGC/VideoOut buffers, stereo
audio on `sceAudioOut`, DualSense buttons/sticks into `InputQueue` (touchpad as mouse
later), stop/return to launcher on Back. This is the milestone that makes it a usable
client.

**Phase 3 — usability.** Persist the pairing identity and paired hosts under
`/data/nightjar` (reuse `nightjar-core::hosts` / `nightjar-desktop-config`), a pairing
flow with pad-driven PIN entry, host app list, a minimal launcher UI, and install as a
homebrew folder title (`/data/homebrew/...` via ShadowMountPlus) so it launches from
the PS5 home screen.

**Phase 4 — parity.** 1440p/4K, HEVC, HDR10, 120 fps, frame pacing (and Frame Warp
where the host advertises it), gamepad rumble and touchpad, waking the PC
(Wake-on-LAN), the Rubylight-specific surfaces (`HostCapabilities`-gated), and
possibly PyroWave GPU decode.

## Known unknowns and gates

- **Console.** Needs a jailbroken PS5 on a supported firmware with an ELF loader
  (elfldr on 9021, etaHEN, Payload Manager). Firmware of the target console is the one
  thing to pin first; the payload itself is firmware-agnostic.
- **`ring` for `x86_64-sie-ps5-std`.** Its x86_64 asm must assemble under
  `prospero-clang`. Phase 0 settles it; if it fails, build `ring` without asm or swap
  the crypto backend (the engine uses ring for TLS/AEAD and rsa for pairing identity).
- **VideoDec2 / AGC signatures** are not in the public Payload SDK headers; they are
  taken from the open PS5 Moonlight clients and community headers and re-verified on
  hardware. Expect the bulk of phase-2 effort here.
- **`nightjar-free` areas** that may misbehave on FreeBSD 11 and are only warnings in
  the engine: `setpriority` thread raising, socket priority/TOS, `if_addrs` (desktop
  only), mDNS.
- **First-run RSA key generation** for the client identity on the console's CPU: once,
  at pairing time; needs a timing check.
- **Rest mode / suspend** with stream threads: use the `ps5-std-rt` kevent-based
  blocking-recv wrappers (already what `std` uses) rather than raw `accept`/`recv`.

## Licensing

Nightjar is **GPL-3.0-only**; the fork keeps that for all Nightjar code. Every payload
built with `ps5-payload-sdk` statically links the SDK's GPLv3 runtime, so shipped ELFs
carry GPLv3 obligations (publish the corresponding source of any build you distribute),
and `ps5-std-rt` (vendored here unmodified from `neokuze/ps5-rust`) is GPL-3.0-or-later.
ProsperoLight/Datura are GPL-3.0-or-later: reference them for API knowledge, and if
code is ever copied in, put it in its own attributed file and keep the anatomy of
licenses honest — do not paste it into Nightjar's own files. No Sony code, keys or
firmware is included; none of this bypasses anything.

## References

- Nightjar: `RamazanKara/nightjar` — `protocol/README.md`, `internal/RUST_CORE.md`,
  `docs/CLIENT-PARITY.md`
- PS5 Payload SDK: `ps5-payload-dev/sdk` (v0.50)
- Rust on PS5: `neokuze/ps5-rust` (`targets/`, `crates/ps5-std-rt`, `std-examples/`)
- PS5 display from an unsigned payload: `br1cks4t1ts/ps5-moonlight` (`docs/RESEARCH.md`),
  `ps5-payload-dev/SDL` (`src/video/ps5/`)
- PS5 Moonlight clients: `LedyBacer/ProsperoLight`, `Oliv3rmoon/Datura`
- PS5 graphics: `blackbearreloaded/ps5-opengl`, `mihawk-99/PS5_Vulkan`
