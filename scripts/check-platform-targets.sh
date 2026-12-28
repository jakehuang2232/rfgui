#!/usr/bin/env bash
# Run on a host with the requested Rust targets and the iOS SDK installed.
set -euo pipefail
cd "$(dirname "$0")/.."

python3 scripts/check-platform-boundary.py

# There is no mobile host, but the engine itself builds for phones.
cargo check --locked -p rfgui -p rfgui-components --lib \
  --target aarch64-apple-ios --target aarch64-linux-android
cargo check --locked -p rfgui-platform --lib -p examples --bin 00_hello_world \
  --target x86_64-pc-windows-msvc --target wasm32-unknown-unknown
cargo check --locked -p rfgui-platform --lib -p examples --bin 00_hello_world

# macOS and Windows have windows of their own, and a browser its own clipboard.
forbid() {
  local target=$1 names=$2
  shift 2
  local tree
  tree=$(cargo tree --locked "$@" --target "$target" --edges normal --prefix none)
  if grep -E "^($names) " <<<"$tree"; then
    echo "Unexpected dependency of $* on $target" >&2
    exit 1
  fi
}
forbid aarch64-apple-darwin 'winit|arboard|accesskit_winit' -p examples --features accessibility
forbid x86_64-pc-windows-msvc 'winit|accesskit_winit' -p examples --features accessibility
forbid wasm32-unknown-unknown arboard -p examples

# Exercise the consumer edge too. An implicit rfgui/default in components
# would pull system font discovery back into these builds.
linux=(--target aarch64-unknown-linux-gnu --target x86_64-unknown-linux-gnu)
cargo check --locked -p rfgui-platform --lib -p examples --bin 00_hello_world "${linux[@]}"
cargo check --locked --no-default-features -p rfgui -p rfgui-components --lib "${linux[@]}"
cargo check --locked --no-default-features -p rfgui-platform --lib -p examples --bin 00_hello_world "${linux[@]}"
forbid aarch64-unknown-linux-gnu 'arboard|yeslogic-fontconfig-sys|rayon|ravif' -p examples --no-default-features

# An app that decodes its own images needs neither decoders nor the other
# graphics APIs.
slim=(--no-default-features -p rfgui -p rfgui-components -p rfgui-platform
  --features rfgui/dx12,rfgui-platform/system-fonts,rfgui-platform/desktop-clipboard,rfgui-platform/file-dialogs)
cargo check --locked "${slim[@]}" --lib --target x86_64-pc-windows-msvc
forbid x86_64-pc-windows-msvc 'image|resvg|usvg|tiny-skia|zune-jpeg|png|gif|image-webp|ash|glow' "${slim[@]}"

cargo test --locked --no-default-features -p rfgui --lib --test bundled_font \
  --features renderer-test-support,image-codecs,svg,dx12,vulkan,gles,metal -- --test-threads=1
cargo test --locked -p rfgui-platform
