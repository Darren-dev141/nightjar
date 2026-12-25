# PS5 platform notes for the Nightjar frontend

Working reference for `protocol/ps5`, assembled on 2026-12-25 from the open PS5
streaming clients (ProsperoLight `BlackBearRevived/ProsperoLight`, ps5-moonlight
`br1cks4t1ts/ps5-moonlight`, EVO Player `sainsaji/EVO-PLAYER-PS5` docs) and the
Nightjar engine source (`protocol/`, release 8.1.3). Everything here is from code or
repo docs, not guessed, unless marked (guess). Re-verify on hardware when a value is
marked unverified.

## Execution context: app module, not payload

- A 9021 ELF payload cannot use VideoOut, VideoDec2 or AGC. Measured 2026-12-25 on
  fw 14.42: `sceVideoOutOpen(0xFF,0,0,NULL)` returns `0x80290009` (`RESOURCE_BUSY`);
  EVO reports payload VideoDec2 failing with errno 5200. Real clients ship as
  fake-signed game-category app modules.
- App module shape (EVO docs): title id `PPSA99xxx`, `sce_sys/param.json` with
  `applicationCategoryType 0`, `contentBadgeType 1`, `attribute 0x62000000`,
  `attribute3 0x480040` (PS5 Pro memory bit 22), `kernel.flexibleMemorySize`
  1073741824, `downloadDataSize 256`, `gameIntent.permittedIntents [launchActivity]`;
  `eboot.bin` through `ps5-native-app-boilerplate` (PIE to PS5 module, imports to
  SCE stubs, FSELF sign; GPL-3.0-or-later). Installed under `/data/homebrew/<title>/`,
  mounted by ShadowMountPlus, launched from the home screen.
- App sandbox: `/app0` + `/download0` only at first, no `/data`; a jailbreak daemon
  (etaHEN / LAPY-JB-Daemon) lifts the process by writing `/download0/etahen_jailbreak`
  with `{"PID":"<pid>"}`. Start GPU and decoder before the lift; `getenv()` returns
  NULL; no stdout.
- The payload build stays as the bring-up harness: engine, pairing and network are
  proven there.

## Display (VideoOut + AGC present)

- VideoOut library: `libSceVideoOut`; system service `libSceSystemService`
  (`sceSystemServiceHideSplashScreen`); flip events on `libkernel` equeues.
- Prototypes and structs: `video_buffer_t` = 4 pointers (data, meta, 0, 0), 32 bytes;
  `video_attribute_t` = opaque 80 bytes filled by
  `sceVideoOutSetBufferAttribute2(attr, pixel_format, tiling, w, h, option, dcc, dcc_clear)`.
  Resolution is width/height only; output mode via `sceVideoOutConfigureOutput`
  (1 = default, 15 = 120 Hz). Refresh rate codes 3/13/35 = 59.94/119.88/89.91.
- Pixel format words: SDR GPU-rendered `0x8000000000000000`; HDR10 packed
  `0x8100070422000000` (ProsperoLight); payload/direct variant
  `0x8000000022000000` (ps5-moonlight, untested on hardware). Tiling 0.
- Memory: direct memory via `sceKernelAllocateDirectMemory` (ProsperoLight: type 12,
  align 0x200000, 10 MiB per 1080p buffer) or `sceKernelAllocateMainDirectMemory`
  (ps5-moonlight: type 3, align 0x20000), then `sceKernelMapDirectMemory` prot 0x33.
  Frame sizes: 1080p 0x0a00000, 1440p 0x1000000, 2160p 0x2000000.
- Present path (ProsperoLight): `sceAgcInit(8)`, open VideoOut, register two buffers
  with `sceVideoOutRegisterBuffers2(h, 0, 0, bufs, 2, &attr, 0, NULL)`, per frame
  draw the decoded NV12/P010 surface with an AGC shader pass (recovered shader blobs
  live in `src/native_agc_present.cpp`), release-memory cache barrier, then
  `sceAgcDcbSetFlip` + `sceAgcDriverSubmitDcb` + `sceAgcSuspendPoint`. One AGC
  submission outstanding at a time; wait for flip completion before reusing a slot.
  The decoded surface is never scanned out directly.
- `sceVideoOutOpen` with a compute queue already created panics the console (EVO).
  Never call it after AGC init; the AGC runtime owns it.
- Pitfalls: monotonically increasing flip argument; wait with `GetFlipStatus`
  (status[3] >= flip_arg) with a bounded timeout, not unbounded WaitEqueue; HSYNC
  flips may be refused (fall back to VSYNC); 0x80290009 on UnregisterBuffers is the
  normal busy answer; 120 Hz/HDR may depend on param.json attributes.

## VideoDec2 hardware decode

- Module `libSceVideodec2` (`libSceVideodec2.prx`), sysmodule id 207, loaded with
  `sceSysmoduleLoadModule(207)` before the sandbox lift. The SDK ships no stub; add
  the functions as extern imports resolved at module load (EVO turns a `.syms` list
  into stub `.so` files).
- Functions: `sceVideodec2QueryComputeMemoryInfo`, `AllocateComputeQueue(config,
  memory, &queue)`, `ReleaseComputeQueue`, `QueryDecoderMemoryInfo(config, memory)`,
  `CreateDecoder(config, memory, &decoder)`, `DeleteDecoder`, `Reset`, `Decode(d,
  input, frame, output)`, `Flush(d, frame, output)`. NIDs (computed with
  ProsperoLight's formula, same as its own test vectors): see the subagent report in
  the console notes; resolve by name through the converter's import stubs.
- Sequence (ProsperoLight `src/moonlight_stream.cpp`):
  1. Compute queue: QueryComputeMemoryInfo, allocate `cpu_gpu_size` (direct memory,
     16 KiB aligned, prot 0x33), AllocateComputeQueue with `pipe_id 0, queue_id 0`.
  2. Decoder config: `size = sizeof`, `resource_type 1`, `codec_type` H.264 = 1,
     HEVC = 0x000ee049, `profile`, `max_level`, `max_width/height` (coded, from SPS),
     `max_dpb_frames`, `compute_queue`, `cpu_priority 700` (700..767), `optimize_progressive 1`,
     `pipeline_depth 1` (depth 3 gave no gain and slower first frame), `cpu_affinity 0x3f`.
  3. QueryDecoderMemoryInfo: CPU workspace through `sceKernelMapNamedFlexibleMemory`
     (prot 0x03), GPU workspace direct prot 0x32, optional cpu_gpu direct prot 0x33;
     all 16 KiB aligned. Then CreateDecoder.
  4. Pools: input slots 5 x 0x800000 bytes, frame slots 7 x 16 KiB-aligned
     `max_frame_size`, both direct memory prot 0x32. Then `Reset` (required before
     first Decode).
  5. Submit one Annex-B access unit: fill an input slot, `input {size, au, au_size,
     pts, dts = UINT64_MAX}`, `frame {size, buffer, buffer_size}`, `output {size}`;
     call Decode. If `!output.valid` at depth 1, call Flush with the same frame slot.
  6. Output: `output {codec, width, height, pitch, pitch_bytes, buffer, buffer_size,
     picture_count, valid, error}`. The picture may land in a different frame slot
     than the one offered; keep accepted slots held. Coded height can exceed the
     visible height (2160 -> 2176, 720 -> 736); crop when presenting.
  7. Present through AGC (above), then release the slot after the flip completes.
  8. Error, or after Reset: the next access unit must carry SPS + PPS + a real IDR
     slice (H.264 NAL 5, HEVC 19/20).
- Pitfalls: `0x811d0302` = DPB capacity, retry once with `std_dpb + 1` (max 17);
  never Decode between two Flushes of a drain; one Reset per error path; recreate the
  decoder on coded size/profile/DPB change; H.264 has no RFI so request IDR every 1 s
  up to 10 s; clflush + mfence after CPU writes into GPU memory.

## Audio out (sceAudioOut)

- `sceAudioOutInit` (accept 0 or `0x8026000e` already initialised), `sceAudioOutOpen(user,
  0 /*MAIN*/, 0, 256 /*grain*/, 48000, 1 /*S16 stereo*/)` (handle > 0 is valid),
  optional `sceAudioOutSetVolume(h, 0x3, [32768, 32768])`, loop `sceAudioOutOutput(h,
  ptr)` with exactly 256 interleaved s16le frames (1024 bytes stereo); the call
  blocks and paces playback. Teardown: `sceAudioOutOutput(h, NULL)` then
  `sceAudioOutClose(h)`.
- Formats: 0 = S16 mono, 1 = S16 stereo, 2 = S16 8ch (order L R C LFE sL sR bL bR).
  Ports: 0 main, 4 controller speaker (mono, real user id), 10 DualSense haptics
  (check `sceAudioOutGetPortState().channels == 2`). Opus 240-frame packets must be
  re-chunked into 256-frame grains. Output silence on underrun, drop oldest on
  overflow; never call the blocking output from a network receive callback.

## Input (scePad / DualSense)

- `sceUserServiceInitialize` (64 zero bytes), `sceUserServiceGetInitialUser(&user)`
  (0xFF works for system), `scePadInit`, `scePadOpen(user, 0, 0, NULL)` (retry 20 x
  50 ms; handle >= 0 valid), poll `scePadRead(h, samples, 64)` every 2 ms (stride
  exactly 120 bytes) or `scePadReadState` for latest only. Do not mix the two.
- `PadSample` (120 bytes, `static_assert` in ProsperoLight): 0x00 buttons u32;
  0x04 lx, 0x05 ly, 0x06 rx, 0x07 ry (u8, centre 128); 0x08 L2 analog, 0x09 R2 analog,
  0x0A pad; 0x0C orientation f32[4]; 0x1C acceleration f32[3] (g); 0x28 angular
  velocity f32[3] (rad/s); 0x34 touch_count; 0x3C touches[2] {x u16, y u16, id u8,
  3 pad}; 0x4C connected i32; 0x50 timestamp_us u64; 0x68 connected_count u8.
- Button bits: 0x1 Create, 0x2 L3, 0x4 R3, 0x8 Options, 0x10 up, 0x20 right, 0x40
  down, 0x80 left, 0x400 L1, 0x800 R1, 0x1000 triangle, 0x2000 circle, 0x4000 cross,
  0x8000 square, 0x100000 touchpad click, 0x80000000 intercepted (send neutral).
- Mapping to Moonlight (positional Xbox): cross=A, circle=B, square=X, triangle=Y,
  L1=LB, R1=RB, options=START, create=BACK, L3/R3 clicks, touchpad=TOUCHPAD.
  Sticks `(v - 128) * 256`, clamp 32767, Y axes inverted. Triggers raw 0..255.
  Arrival `send_controller_arrival(kind PS = 0x02, caps AnalogTriggers|Rumble|
  TriggerRumble|Touchpad|Accel|Gyro|RgbLed)`.
- Outputs from host `ControlEvent`s: `scePadSetVibrationMode(h, 2)` legacy rumble
  (1 = native haptics on AudioOut port 10), `scePadSetVibration(h, [lo, hi])`,
  `scePadSetLightBar(h, [r,g,b])`, `scePadSetTriggerEffect(h, TriggerParam)` (120
  bytes, mask bit0 L2 bit1 R2, modes 0 off, 1 feedback, 2 weapon, 3 vibration, 4/6
  multi-zone), `scePadSetMotionSensorState(h, true)` +
  `scePadSetAngularVelocityDeadbandState(h, false)`. On teardown reset outputs.
  `connected_count` change = reconnect; clear held buttons.

## Nightjar engine boundary (what the frontend implements)

- `VideoDecoder::submit(&Frame)`: `Frame::data()` is one Annex-B access unit with
  start codes kept (SPS, PPS, SEI, slices; 64 zero bytes of padding tail). IDR frames
  start with Sps/Pps buffers. `frame.frame_type == Idr`, `frame.presentation_time_us`,
  `enqueue_time_us`, `receive_time_us`, `hdr_active` are available. Return
  `DecodeStatus::NeedIdr` on any decode error or refusal; the engine then flushes
  and requests an IDR (paced 100 ms + 4 frame intervals). H.264 never uses RFI.
- `AudioRenderer::play(Option<&[u8]>)`: one Opus packet per call, or `None` for a
  lost packet (run PLC/silence); decode in the frontend with libopus multistream
  (`opus_multistream_decoder_create(48000, channels, streams, coupled, mapping)`,
  `opus_multistream_decode_float`), using `AudioSetup.opus`. PCM must be rechunked to
  the AudioOut 256-frame grain.
- Input: `Session::input(|q| ...)` or `input_handle()` from any thread. API:
  `send_controller_arrival(kind, caps...)`, `send_controller(number, active_mask,
  buttons, lt, rt, (lx, ly), (rx, ry))` (sticks -32767..32767, Y positive up; full
  state resent on change, keepalive 1 s), `send_controller_touch(idx, finger, x, y,
  pressure)`, `send_controller_motion(index, type, x, y, z)`,
  `send_mouse_move/position/button`, `send_keyboard`. `Listener::control_event` on
  the control thread delivers `Rumble`, `RumbleTriggers`, `SetControllerLed`,
  `AdaptiveTriggers`, `SetMotionEventState`, `ControllerHaptics`, `ControllerSpeaker`,
  `HdrMode`, `HostTiming`, `ConnectionStatus`; the frontend applies them to the pad
  and display.
- Frontend owns: decode, presentation and pacing (trait has no vsync/swap hook; use
  `presentation_time_us`), audio decode + AudioOut, the pad poll loop, listener
  reactions, and session lifecycle (`Session::start`, `stop`, `request_idr_frame`).
- Capability bits in `StreamConfig.video_capabilities`/`audio_capabilities`; leave
  the RFI bits off for H.264.

## Open items before coding Phase 2

- Build the Rust app module (`ps5-native-app-boilerplate` + `param.json`) and prove
  the title context with the colour test; the payload binary does not carry over
  unchanged (no stdio, sandbox paths, no getenv).
- Recover or replace ProsperoLight's AGC present shaders for NV12/P010 to VideoOut
  (Rust side) — the biggest unknown; alternative is Vulkan (PS5_Vulkan) or writing
  our own DCB packet emitter.
- Confirm VideoDec2 NIDs and module ID on fw 14.42 with a minimal decode probe.
