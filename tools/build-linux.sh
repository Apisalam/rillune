#!/usr/bin/env bash
# Rillune — build + test on Linux.
# The repo lives on an NTFS mount, which is slow for cargo and cannot preserve
# permissions, so build artefacts go to a native ext4 target dir by default.
# Usage: bash tools/build-linux.sh [--release]
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$here"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}"
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p "$CARGO_TARGET_DIR"

profile="debug"
args=()
if [ "${1:-}" = "--release" ]; then profile="release"; args+=(--release); fi

echo "== toolchain =="
cargo --version && rustc --version
echo "== target: $CARGO_TARGET_DIR =="

echo "== check =="
cargo check --all-targets ${args[@]+"${args[@]}"}

echo "== build =="
cargo build ${args[@]+"${args[@]}"}

echo "== test (headless: pure logic only, no display needed) =="
cargo test ${args[@]+"${args[@]}"}

echo
echo "Binary: $CARGO_TARGET_DIR/$profile/rillune"
echo "Run it on your Wayland session with:  bash tools/run-linux.sh $profile"
