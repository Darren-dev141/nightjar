#!/usr/bin/env bash
# Fix the PS5 Payload SDK's crt1.o so payloads start on firmware 14.23 / 14.40 / 14.42.
#
# The v0.50 release ZIP ships a crt1.o whose __kernel_init has no case for those
# firmware versions: it returns -ENOSYS (-78, rbx=0xffffffb2), payload_terminate()
# then hits __builtin_trap() (ud2) and the console kills the payload ~3 ms after launch
# with "SIGILL / privileged instruction fault", before main(). SDK master has the
# cases; build crt from master and install crt1.o into the release SDK.
#
# Usage: scripts/fix-sdk-crt.sh   (then rebuild nightjar-ps5; force a relink with
#        `cargo clean -p nightjar-ps5` because cargo does not track crt1.o)
set -euo pipefail

PS5_PAYLOAD_SDK="${PS5_PAYLOAD_SDK:-/opt/ps5-payload-sdk}"
LLVM_CONFIG="${LLVM_CONFIG:-$(command -v llvm-config-23 || command -v llvm-config)}"
SRC="${PS5_SDK_SRC:-$HOME/.cache/ps5-payload-sdk-src}"
OUT="$HOME/.cache/ps5-payload-sdk-crt-out"

if [ ! -d "$SRC/crt" ]; then
    git clone --depth=1 -q https://github.com/ps5-payload-dev/sdk "$SRC"
fi
echo "SDK source: $(git -C "$SRC" log --oneline -1)"
grep -n "case 0x14420000:" "$SRC/crt/kernel.c" >/dev/null || {
    echo "SDK source has no 14.42 case in crt/kernel.c; refusing" >&2
    exit 1
}

rm -rf "$OUT"
make -C "$SRC/crt" clean >/dev/null 2>&1 || true
make -C "$SRC/crt" install DESTDIR="$OUT" LLVM_CONFIG="$LLVM_CONFIG" >/dev/null
new_crt="$OUT/target/lib/crt1.o"
[ -f "$PS5_PAYLOAD_SDK/target/lib/crt1.o.orig" ] || cp "$PS5_PAYLOAD_SDK/target/lib/crt1.o" "$PS5_PAYLOAD_SDK/target/lib/crt1.o.orig"
cp "$new_crt" "$PS5_PAYLOAD_SDK/target/lib/crt1.o"

nm="$(dirname "$LLVM_CONFIG")/llvm-nm"
echo "installed crt1.o: __kernel_init = $("$nm" -S "$PS5_PAYLOAD_SDK/target/lib/crt1.o" | awk '/ T __kernel_init/{print $2}') bytes"
echo "now relink: cargo clean -p nightjar-ps5, then protocol/ps5/build.sh"
