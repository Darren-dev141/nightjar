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
- **Phase 0 builds, links and runs on the console.** `nightjar-core` (with `ring`,
  `rustls`, `rsa`, `rusty_enet`, the workspace crates and Rust's FreeBSD `std`)
  compiles for `x86_64-sie-ps5-std` and links through `prospero-clang` into
  `nightjar-ps5.elf` (ELF 64-bit LSB PIE, x86-64 FreeBSD, 1.45 MB) on WSL Ubuntu
  26.04, rustc 1.103.0-nightly (2026-12-24), ps5-payload-sdk v0.50, LLVM 23.1.8.
- **On the PS5 (firmware 14.42, ElNino jailbreak) it prints over the loader socket and
  answers `http://<ps5-ip>:9955`:**
  ```
  nightjar-ps5 0.1.0 (phase 0)
  std ok: sum=499999500000
  ring SystemRandom ok: 0a683309...
  rustls client config ok
  nightjar-core ok: now_us=0
  phase 0 done
  ```
  `ring::SystemRandom` fills through ps5-std-rt's `getrandom`, a rustls client config
  with the webpki roots builds, and `std`'s TCP listener serves LAN clients.
- **Phase 1 (verified on a PC and on the console)**:
  `protocol/ps5/src/phase1.rs` reads `/data/nightjar/host.json`, pairs through the
  engine's PIN flow, lists apps, launches one, and runs a `Session` with a counting
  decoder, counting audio renderer and logging listener; the report streams over
  `http://<ps5-ip>:9955`. The crate is platform-neutral outside
  `cfg(target_os = "freebsd")`, so it passes `cargo test -p nightjar-ps5` and runs as a
  PC binary against the same config.
  - PC run against Sunshine portable 2026.914 (NVENC, 127.0.0.1): pair via
    `/api/pin` (`pairing_id`), pinned revisit, apps (Desktop, Steam Big Picture),
    launch, all stages to `connected`, 8 s at 30 fps: 229 frames, 1 IDR, 318 audio
    packets, RTT 1.0 ms, `need_idr 0`.
  - Fix found by that run: `StreamConfig` must carry the launch's
    `remote_input_aes_key` / `remote_input_aes_iv` (key id big-endian, then zeros);
    without them encrypted RTSP failed at stage `rtsp handshake` (-110).
  - Payload links to a 3.98 MB ELF (target JSON now links `-lunwind` for std's
    backtrace).
  - **Console run, 2026-12-25, PS5 fw 14.42 at 192.168.1.179 against Sunshine
    portable 2026.914 on the PC at 192.168.1.183**: ELF pushed to 9021; `host.json`
    POSTed to `http://192.168.1.179:9955/config` (LAN config bootstrap in `main.rs`,
    writes `/data/nightjar/host.json`); identity generated on the console
    (`F12A8024F24C5842`); serverinfo over LAN HTTPS; PIN `1234` approved via
    Sunshine `/api/pin`; paired and verified `Pinned`; apps listed; Desktop launched;
    every stage `ok`; 8 s at 1280x720x30 = **226 frames, 1 IDR, 318 audio packets,
    `need_idr 0`, RTT 1.0 ms, status Okay**. Two harmless warnings: video receive
    buffer granted 512 KiB of 4160 KiB asked, thread nice not supported on this
    platform (priority.rs).
- **Next**: Phase 2 (VideoDec2 decode + AGC present, `sceAudioOut`, `scePad` input).

### Phase 2 finding: a payload cannot own the display or the decoder (2026-12-25)

- First display test on the console (post-payload `POST /display`, VideoOut directly):
  `sceSystemServiceHideSplashScreen` returned `0x80940004` and
  `sceVideoOutOpen(0xFF, 0, 0, NULL)` returned `0x80290009` (`RESOURCE_BUSY`).
  The payload never got a handle, so no buffers were registered.
- Matching writeups: EVO Player's app-module doc states a payload gets a borrowed
  process and fails at the driver (`sceVideodec2` errno 5200, no AGC graphics
  path); ps5-moonlight's payload VideoOut path was never hardware-verified.
  Real PS5 streaming clients run as fake-signed, game-category **app modules**
  (title id `PPSA99xxx`) installed under `/data/homebrew` and mounted by
  ShadowMountPlus: ProsperoLight (`PPSA99002`), EVO (`PPSA99039`).
- An app module needs `sce_sys/param.json` (game category, `attribute`
  0x62000000 for HDR VideoOut, `kernel.flexibleMemorySize`, `downloadDataSize`)
  and an `eboot.bin` produced by a PIE-to-PS5-module converter plus signing
  (`ps5-native-app-boilerplate`, GPL-3.0-or-later, vendored by both EVO and
  ProsperoLight). In that sandbox `/data` is absent until a jailbreak daemon
  (etaHEN / LAPY-JB) lifts the process, the GPU runtime must come up before the
  lift, and `getenv()` returns NULL.
- Decision: nightjar-ps5 ships as an app module (this is also the only shape a
  homebrew store lists as an app). The payload build stays as the bring-up
  harness, since the engine, pairing and network path are already proven there.
- Next unit: build a minimal Rust app module (`PPSA99xxx` folder, `sce_sys/param.json`,
  `eboot.bin` through the native-app converter) and prove the title context with the
  VideoOut colour test (launched from the home screen), then port VideoDec2 decode,
  `sceAudioOut` and `scePad`. Platform reference for those units is
  `docs/PS5-PLATFORM-NOTES.md` (extracted 2026-12-25 from ProsperoLight,
  ps5-moonlight, EVO docs and the engine source).

### Phase 2 milestone: native app module runs on firmware 14.42 (2026-12-25)

- Base: `BlackBearRevived/ps5-native-app-boilerplate` (C++20, GPL-3.0-or-later, the
  same tooling EVO ships), cloned to WSL `~/ps5-app-src`. Title `PPSA99999`.
- WSL build needs: `PS5_CLANG=clang` (the script defaults to `clang-18`, otherwise
  `app.ninja` comes out empty and ninja reports "no work to do"), `USE_CCACHE=0`,
  `LLVM_CONFIG=~/llvm-23/bin/llvm-config`, and `ninja` on PATH (`~/.local/bin`).
  Output: `dist/PPSA99999/` (signed `eboot.bin` 16.7 KB, `sce_module/libc.prx`,
  `sce_sys/*`) and `dist/PPSA99999.zip`.
- Deploy: uploaded to `/data/homebrew/PPSA99999` with the payload's `POST /put/`
  (9955; files chmod 0777). ftpsrv v0.23 died on 14.42 with the old-`crt1.o` SIGILL.
  First launch gave "Can't start game or app": `launchApp 0x80aa001a`, `errno=13` —
  the folder is mounted as-is and `eboot.bin` must be executable (same cause as
  playden-ps5 issue 590). After chmod 0777, **the home-screen tile "Native Hello
  World" starts and draws the Hello World shapes**: the game-category title context,
  ShadowMountPlus mount and boilerplate AGC present all work on 14.42.
- Next: put the streaming frontend into this title (engine -> decoder -> present),
  keeping the boilerplate's runtime/present layer.

### Console bring-up notes (2026-12-25, firmware 14.42, ElNino jailbreak)

- The console runs elfldr on 9021, Payload Manager 0.6.6 on 8084 and ShadowMountPlus on
  10101. Pushing `nightjar-ps5.elf` to 9021 or launching it through PM reaches the
  loader, but at first every new payload — ours, the SDK v0.50 `samples/hello_world`
  ELF, `neokuze/ps5-rust`'s `hello_std` and even repo payloads like `ps5-smbd` — died
  after ~1–10 ms with no output.
- Kernel log (`/api/v1/kernel-log` on 10101): `signal: 4 (SIGILL)`, `reason:
  privileged instruction fault`, `rbx: 0xffffffb2`, thread `SceSpZeroConfMain`, a
  coredump for the payload. `0xffffffb2` is `-78` = `-ENOSYS`.
- Root cause (also written up in `ps5-payload-dev/sdk#96` and
  `Fenix46/kstuff-ng-14.23#2`): the **v0.50 release ZIP's `target/lib/crt1.o` has no
  `__kernel_init` case for 14.23/14.40/14.42**, so the CRT's `__kernel_init` returns
  `-ENOSYS`, `payload_init` fails and `payload_terminate` executes `ud2` before
  `main()`. SDK master (`dfcd88c "Added 14.42 Support"`, 2026-12-23) has the cases.
- Fix (shipped as `protocol/ps5/scripts/fix-sdk-crt.sh`): build `crt1.o` from SDK
  master (`make -C crt DESTDIR=…`), install it as
  `$PS5_PAYLOAD_SDK/target/lib/crt1.o`, then **force a relink** — cargo does not track
  `crt1.o`, so `cargo clean -p nightjar-ps5` or touching a source file is required.
  `__kernel_init` grows from `0xb68` to `0xb80` bytes and the payload runs.
- Host toolchain for reference: WSL Ubuntu 26.04 with the SDK at `~/ps5-payload-sdk`,
  LLVM 23.1.8 at `~/llvm-23` (`LLVM_CONFIG=~/llvm-23/bin/llvm-config`), rustup nightly
  + `rust-src`; the SDK wrapper scripts need `llvm-config` (LLVM 18–23).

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
