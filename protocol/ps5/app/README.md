# Nightjar PS5 app title (`PPSA99999`)

The on-console frontend for the PS5 port: a native PS5 app module built on
[`BlackBearRevived/ps5-native-app-boilerplate`](https://github.com/BlackBearRevived/ps5-native-app-boilerplate)
(Copyright (C) 2026 BlackBearReloaded, GPL-3.0-or-later), which supplies the
title runtime, clean-room `libc.prx`, VideoOut presenter and build tooling. The
files in `src/` here are Nightjar's overrides on top of that tree.

Two-process layout while the port is being brought up:

- `../src/main.rs` payload (phase 1 harness) runs the Nightjar engine, pairs,
  launches and owns the stream.
- This title owns what a payload cannot have: display, VideoDec2 decode,
  `sceAudioOut` playback and `scePad` input. The two talk over the loopback
  bridge on TCP 9956 (`../src/bridge.rs`): the title sends `PING`, the payload
  answers `PONG <n> PING`, after greeting `NJPS5-BRIDGE-1`.

Current state of `src/`:

- `main.cpp` - replaces the boilerplate demo scene with the bridge probe status
  (state, errno, lines received); redraws every frame via `run_frames`.
- `bridge_probe.{hpp,cpp}` - non-blocking PING/PONG loopback client.

Build (WSL): `scripts/build-app.sh` in the workspace copies these files into a
clone of the boilerplate at `~/ps5-app-src` and runs `tools/build.sh Folder`
with `PS5_CLANG=clang USE_CCACHE=0 LLVM_CONFIG=~/llvm-23/bin/llvm-config`.
Deploy: upload `dist/PPSA99999/*` to `/data/homebrew/PPSA99999` (files must be
0777, `eboot.bin` in particular) and launch the tile.
