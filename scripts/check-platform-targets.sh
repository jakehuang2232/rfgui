#!/usr/bin/env bash
# Run on a host with the requested Rust targets and the iOS SDK installed.
set -euo pipefail
cd "$(dirname "$0")/.."

python3 scripts/check-platform-boundary.py

# Desktop defaults and mobile hosts. Android receives its Activity from android_main.
cargo check --locked -p examples --lib --target x86_64-pc-windows-msvc \
  --target aarch64-apple-ios --target aarch64-linux-android --target wasm32-unknown-unknown
cargo check --locked -p examples --lib --bin 00_hello_world
for target in aarch64-linux-android aarch64-apple-ios wasm32-unknown-unknown; do
  tree=$(cargo tree --locked -p examples --target "$target" --edges normal --prefix none)
  if grep -E '^arboard ' <<<"$tree"; then
    echo "Unexpected desktop clipboard on $target" >&2
    exit 1
  fi
done

# Exercise the consumer edge too. An implicit rfgui/default in components
# would pull system font discovery back into these builds.
linux=(--target aarch64-unknown-linux-gnu --target x86_64-unknown-linux-gnu)
cargo check --locked -p examples --lib --bin 00_hello_world "${linux[@]}"
cargo check --locked --no-default-features -p rfgui -p rfgui-components --lib "${linux[@]}"
cargo check --locked --no-default-features -p examples --lib --bin 00_hello_world "${linux[@]}"
tree=$(cargo tree --locked -p examples --no-default-features --target aarch64-unknown-linux-gnu --edges normal --prefix none)
if grep -E '^(arboard|yeslogic-fontconfig-sys|rayon|ravif) ' <<<"$tree"; then
  echo "Unexpected desktop dependency in the reduced ARM Linux build" >&2
  exit 1
fi

cargo test --locked --no-default-features -p rfgui --lib --test bundled_font -- --test-threads=1
cargo test --locked -p examples --lib -- --test-threads=1
