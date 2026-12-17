#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
python3 scripts/check-platform-boundary.py
acceptance_dir="${RFGUI_ACCEPTANCE_OUTPUT:-$repo_root/target/browser-renderer-acceptance}"
mkdir -p "$acceptance_dir"
# Use the CLI matching Cargo.lock; a version mismatch must fail, not silently
# regenerate a different lockfile or fetch an unrelated compiler.
bindgen_version="$(python3 -c 'import tomllib; print(next(p["version"] for p in tomllib.load(open("Cargo.lock","rb"))["package"] if p["name"]=="wasm-bindgen"))')"
if [[ -n "${WASM_BINDGEN:-}" ]]; then
  bindgen_cli="$WASM_BINDGEN"
elif command -v wasm-bindgen >/dev/null; then
  bindgen_cli="$(command -v wasm-bindgen)"
else
  bindgen_cli="$HOME/Library/Caches/dev.trunkrs.trunk/wasm-bindgen-$bindgen_version/wasm-bindgen"
fi
[[ -x "$bindgen_cli" ]] || { echo "Set WASM_BINDGEN to wasm-bindgen $bindgen_version" >&2; exit 1; }
[[ "$("$bindgen_cli" --version)" == "wasm-bindgen $bindgen_version" ]]
# Build the private test corpus without starting libtest. Only the host
# cdylib links the JS entry point. Use the exact artifacts from this build.
cargo rustc --locked -p rfgui --target wasm32-unknown-unknown --lib --message-format=json -- --cfg test \
  > "$acceptance_dir/build.jsonl" 2> "$acceptance_dir/build.log"
python3 - "$acceptance_dir" <<'LINK_HOST'
import json, os, pathlib, subprocess, sys, tomllib
out = pathlib.Path(sys.argv[1])
libs = {}
search = set()
for line in (out / "build.jsonl").read_text().splitlines():
    item = json.loads(line)
    if item.get("reason") != "compiler-artifact":
        continue
    for filename in item["filenames"]:
        path = pathlib.Path(filename)
        if path.suffix in {".rlib", ".so", ".dll", ".dylib"}:
            search.add(path.parent)
        if path.suffix == ".rlib" and "wasm32-unknown-unknown" in path.parts:
            libs.setdefault(item["target"]["name"], set()).add(path)
args = ["rustc", "--edition=2024", "--target=wasm32-unknown-unknown", "--crate-type=cdylib",
        "examples/test_support/browser_renderer.rs", "-o", str(out / "rfgui.wasm")]
for name in ["rfgui", "wasm_bindgen", "wasm_bindgen_futures", "js_sys"]:
    path, = libs[name]
    args.extend(["--extern", f"{name}={path}"])
for directory in sorted(search):
    args.extend(["-L", f"dependency={directory}"])
# wasm-bindgen uses the host manifest for package identity and local paths.
host = pathlib.Path("examples").resolve()
package = tomllib.loads((host / "Cargo.toml").read_text())["package"]
os.environ.update(CARGO_MANIFEST_DIR=str(host), CARGO_PKG_NAME=package["name"],
                  CARGO_PKG_VERSION=package["version"])
sys.exit(subprocess.call(args))
LINK_HOST
"$bindgen_cli" "$acceptance_dir/rfgui.wasm" --target web --out-dir "$acceptance_dir" --out-name rfgui
node scripts/test-browser-renderer-acceptance.mjs "$acceptance_dir" | tee "$acceptance_dir/run.log"
