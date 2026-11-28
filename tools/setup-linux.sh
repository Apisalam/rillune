#!/usr/bin/env bash
# Rillune — Linux build dependencies.
# Installs the C toolchain and the system headers that GPUI (Vulkan/Wayland/X11),
# rodio (ALSA) and the SQLite/crypto backends need, plus a userspace Rust toolchain.
# Safe to re-run. Usage: bash tools/setup-linux.sh
set -uo pipefail

PKGS=(
  build-essential        # cc/ar: rusqlite bundled SQLite, ring/aws-lc
  pkg-config
  cmake                  # aws-lc-sys
  clang libclang-dev     # bindgen, called by gpui
  libasound2-dev         # cpal/rodio
  libxkbcommon-dev libxkbcommon-x11-dev
  libwayland-dev         # wayland-client / wayland-protocols
  libx11-dev libx11-xcb-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev
  libfreetype-dev        # text shaping
  libfontconfig-dev      # font lookup (font-kit and Slint's fontique link it)
  libvulkan-dev          # blade-graphics renderer
  libdbus-1-dev          # media controls
)

echo "== installing ${#PKGS[@]} packages =="
sudo apt-get update
sudo apt-get install -y "${PKGS[@]}"

if ! command -v cargo >/dev/null 2>&1 && [ ! -x "$HOME/.cargo/bin/cargo" ]; then
  echo "== installing Rust (userspace, no sudo) =="
  curl -sSfL https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init \
    -o /tmp/rustup-init && chmod +x /tmp/rustup-init
  /tmp/rustup-init -y --profile minimal --default-toolchain stable
fi

echo
echo "== result =="
missing=0
for tool in cc cmake; do
  found=$(command -v "$tool" || true)
  printf '%-26s %s\n' "$tool" "${found:-MISSING}"
  [ -n "$found" ] || missing=1
done
for p in alsa xkbcommon xkbcommon-x11 wayland-client x11 xcb freetype2 vulkan; do
  if pkg-config --exists "$p" 2>/dev/null; then s="ok"; else s="MISSING"; missing=1; fi
  printf '%-26s %s\n' "$p" "$s"
done
clang_lib=$(ls /usr/lib/*/libclang-*.so /usr/lib/llvm-*/lib/libclang.so 2>/dev/null | head -1)
printf '%-26s %s\n' "libclang" "${clang_lib:-MISSING}"
[ -n "$clang_lib" ] || missing=1
cargo_bin="$HOME/.cargo/bin/cargo"
[ -x "$cargo_bin" ] && printf '%-26s %s\n' "cargo" "$($cargo_bin --version 2>/dev/null)"

if [ "$missing" = 1 ]; then
  echo
  echo "STILL MISSING: something above. Paste the apt output if a package failed."
  exit 1
fi
echo
echo "READY. Next: bash tools/build-linux.sh"
