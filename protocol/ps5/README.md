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

## Layout

| Path | What |
| --- | --- |
| `src/main.rs` | Phase 0 payload |
| `targets/x86_64-sie-ps5-std.json` | Rust target: FreeBSD `std` over the PS5 Payload SDK libc |
| `.cargo/config.toml` | Target, `build-std`, linker and SDK defaults |
| `build.sh` | Sets up env and builds `build/nightjar-ps5.elf` |
| `scripts/fix-sdk-crt.sh` | Rebuilds `crt1.o` from SDK master so payloads start on firmware 14.23/14.40/14.42 |
| `vendor/ps5-std-rt/` | Unmodified `neokuze/ps5-rust` std glue (FreeBSD 11 gaps); GPL-3.0-or-later, see its `NOTICE.md` |
