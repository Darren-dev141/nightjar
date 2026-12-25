#!/usr/bin/env bash
# Builds nightjar-ps5.elf with the PS5 Payload SDK. Run on Linux or WSL.
#
# Needs:
#   - PS5 Payload SDK (v0.50 or later): https://github.com/ps5-payload-dev/sdk/releases
#       export PS5_PAYLOAD_SDK=/path/to/ps5-payload-sdk   (default /opt/ps5-payload-sdk)
#   - An LLVM 18-23 install for the SDK's wrapper scripts (llvm-config, lld, llvm-objcopy):
#       export LLVM_CONFIG=/path/to/llvm/bin/llvm-config   (default /opt/llvm-23/bin/llvm-config)
#   - Rust nightly with rust-src (rust-toolchain.toml asks rustup for it)
#
# Output: protocol/ps5/build/nightjar-ps5.elf
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
export PS5_PAYLOAD_SDK="${PS5_PAYLOAD_SDK:-/opt/ps5-payload-sdk}"
export LLVM_CONFIG="${LLVM_CONFIG:-/opt/llvm-23/bin/llvm-config}"

if [ ! -x "$PS5_PAYLOAD_SDK/bin/prospero-clang" ]; then
    echo "PS5_PAYLOAD_SDK does not look like the payload SDK: $PS5_PAYLOAD_SDK" >&2
    exit 1
fi
if [ ! -x "$LLVM_CONFIG" ]; then
    echo "LLVM_CONFIG not found: $LLVM_CONFIG (need an LLVM 18-23 bin/llvm-config)" >&2
    exit 1
fi
llvm_bin="$(dirname "$LLVM_CONFIG")"
export PATH="$PS5_PAYLOAD_SDK/bin:$llvm_bin:$PATH"
# cc-rs reads these for the PS5 target; bash cannot export names with dashes, so they
# are passed to cargo through env(1). (The underscored spelling is equivalent.)
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/nightjar-ps5-target}"

cd "$here"
env \
    "CC_x86_64-sie-ps5-std=$PS5_PAYLOAD_SDK/bin/prospero-clang" \
    "AR_x86_64-sie-ps5-std=$PS5_PAYLOAD_SDK/bin/prospero-ar" \
    cargo build --release -p nightjar-ps5 "$@"

mkdir -p build
cp "$CARGO_TARGET_DIR/x86_64-sie-ps5-std/release/nightjar-ps5" build/nightjar-ps5.elf
echo "built: $here/build/nightjar-ps5.elf"
echo "deploy: HOST=192.168.x.y; curl -s --data-binary @build/nightjar-ps5.elf http://\$HOST:9021   (or prospero-deploy)"
