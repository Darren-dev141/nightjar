# Nightjar for PS5 — the homebrew frontend

`nightjar-ps5` is the PS5 frontend crate for Nightjar's streaming engine
(`nightjar-core`): the same Rust engine the Android, desktop and TV clients use,
built as a PS5 payload for `x86_64-sie-ps5-std`. Phase 0 (this crate as it stands)
links the engine and proves it runs on the console; the roadmap is in
[`docs/PS5-PORT.md`](../../docs/PS5-PORT.md).

It is not in the workspace's `default-members`: host builds and tests never touch it.
Build it from this directory so `protocol/ps5/rust-toolchain.toml` (nightly +
`rust-src`) and `.cargo/config.toml` (target JSON, `build-std`) apply.

## Build (Linux or WSL)

```sh
# one-time
curl -fsSL -o sdk.zip https://github.com/ps5-payload-dev/sdk/releases/latest/download/ps5-payload-sdk.zip
unzip -q sdk.zip -d ~                  # -> ~/ps5-payload-sdk
export PS5_PAYLOAD_SDK=~/ps5-payload-sdk
export LLVM_CONFIG=~/llvm-23/bin/llvm-config   # any LLVM 18-23 install
rustup toolchain install nightly --component rust-src

# every time
protocol/ps5/build.sh                  # -> protocol/ps5/build/nightjar-ps5.elf
```

## Firmware 14.23 / 14.40 / 14.42: fix the SDK's `crt1.o` first

The v0.50 release ZIP's `target/lib/crt1.o` has no `__kernel_init` case for firmware
14.23, 14.40 or 14.42. On those consoles `__kernel_init` returns `-ENOSYS`
(`rbx=0xffffffb2`), the CRT calls `__builtin_trap()` (`ud2`), and the payload dies
~3 ms after launch with `SIGILL / privileged instruction fault` before `main()` —
nothing on stdout, no toast. SDK master has the cases; rebuild `crt1.o` from it:

```sh
PS5_PAYLOAD_SDK=~/ps5-payload-sdk LLVM_CONFIG=~/llvm-23/bin/llvm-config \
    protocol/ps5/scripts/fix-sdk-crt.sh
cargo clean -p nightjar-ps5     # cargo does not track crt1.o; force the relink
protocol/ps5/build.sh
```

(`fix-sdk-crt.sh` prints the new `__kernel_init` size: 0xb80 with the 14.42 case,
0xb68 for the shipped v0.50 one.)

## Run on the console

The console needs a working ELF loader (elfldr on port 9021, etaHEN, Payload Manager,
...). Phase 0 prints to the loader socket, so send it the way `prospero-deploy` or an
elfldr send does:

```sh
python3 "$PS5_PAYLOAD_SDK/samples/hello_world/test.py" ...   # or any 9021 sender
```

Expected output:

```
nightjar-ps5 0.1.0 (phase 0)
std ok: sum=499999500000
ring SystemRandom ok: ...
rustls client config ok
nightjar-core ok: now_us=...
phase 0 done
```

The payload also shows the same report as a system toast, and serves it for 60 s on
`http://<ps5-ip>:9955` so it can be read from a PC when the loader gives it no stdout
socket:

```sh
curl http://<ps5-ip>:9955
```

## Phase 1: stream from a host (counting decoder, no picture)

`phase1.rs` reads `<dir>/host.json`, pairs if needed, lists the host's apps, launches
one, and runs a `Session` with a counting `VideoDecoder` and `AudioRenderer` that only
counts frames, IDR frames and audio packets. Pairing uses the engine's PIN flow: the
client picks the PIN, the host shows its dialog, enter the same PIN there while the
payload waits.

```json
{
  "address": "192.168.1.10",
  "pin": "1234",
  "app": "desktop",
  "duration_s": 8
}
```

| Field | Default | Meaning |
| --- | --- | --- |
| `address` | (required) | host name or IP |
| `http_port` | 47989 | plain-HTTP port of the host |
| `pin` | none | PIN for the first pairing (enter the same on the host) |
| `app` | first app | app name fragment, case-insensitive |
| `width`, `height` | 1280, 720 | stream size |
| `fps` | 30 | stream fps |
| `bitrate_kbps` | 4000 | target bitrate |
| `duration_s` | 8 | counting session length |

State next to `host.json` (all in `/data/nightjar` on the console):

- `identity.json`: client unique ID, certificate and private key (RSA-2048 generated on
  first run, one time)
- `host_cert.pem`: the pinned host certificate, saved after pairing

Every line goes to stdout (the loader socket), the report server on
`http://<ps5-ip>:9955` (serve while the payload runs, so pairing progress can be read
from a PC), and a toast at the end.

On the console, if `/data/nightjar/host.json` is missing the payload waits up to 3
minutes for the config to arrive over LAN, so no file tool on the console is needed:

```sh
curl -s --data-binary '{"address":"192.168.1.183","pin":"1234","app":"desktop","duration_s":8}' \
    http://<ps5-ip>:9955/config
```

It writes the file, generates `identity.json` on the console, and starts pairing.
Verified on a retail PS5 (fw 14.42) against Sunshine portable 2026.914 on 2026-12-25:
paired, launched Desktop, all stages ok, 8 s at 1280x720x30 = 226 frames, 1 IDR, 318
audio packets, `need_idr 0`, RTT 1.0 ms. Warnings seen and harmless: video receive
buffer granted 512 KiB of 4160 KiB asked, thread nice not supported on this platform.

Same code on a PC, no PS5 involved:

```sh
NIGHTJAR_PS5_DIR=/path/to/cfg cargo run -p nightjar-ps5   # from protocol/
cargo test -p nightjar-ps5                                 # config, app pick, identity
```

Verified end to end on a PC against Sunshine (portable 2026.914, NVENC, 127.0.0.1) on
2026-12-25: pairing through `/api/pin` with the `pairing_id` Sunshine now requires, the
pinned revisit, app list (Desktop, Steam Big Picture), launch, every session stage
through `connected`, and 8 s at 30 fps (229 frames, 1 IDR, 318 audio packets, RTT
1.0 ms). Pairing by hand: run the client, read the pending request with
`curl -sk -u user:pass https://127.0.0.1:47990/api/pin`, then POST the same pin and
`pairing_id` back to `/api/pin`.

## Layout

| Path | What |
| --- | --- |
| `src/main.rs` | Payload entry: phase 0 checks, report server, toast |
| `src/phase1.rs` | Host config, pairing, launch, counting session, tests |
| `targets/x86_64-sie-ps5-std.json` | Rust target: FreeBSD `std` over the PS5 Payload SDK libc |
| `.cargo/config.toml` | Target, `build-std`, linker and SDK defaults |
| `build.sh` | Sets up env and builds `build/nightjar-ps5.elf` |
| `scripts/fix-sdk-crt.sh` | Rebuilds `crt1.o` from SDK master so payloads start on firmware 14.23/14.40/14.42 |
| `vendor/ps5-std-rt/` | Unmodified `neokuze/ps5-rust` std glue (FreeBSD 11 gaps); GPL-3.0-or-later, see its `NOTICE.md` |
