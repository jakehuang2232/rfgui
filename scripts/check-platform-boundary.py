"""Check declared packages, including target-specific, renamed and optional deps."""
import json
import pathlib
import subprocess

root = pathlib.Path(__file__).resolve().parents[1]
metadata = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version=1", "--no-deps", "--locked", "--offline"],
    cwd=root,
))
backends = {
    "winit", "arboard", "web-sys", "js-sys", "wasm-bindgen", "wasm-bindgen-futures",
    "accesskit_winit", "accesskit_macos", "accesskit_windows", "accesskit_unix",
    "rfgui-platform", "objc2", "objc2-app-kit", "windows", "windows-core", "windows-sys", "rfd",
    "x11-dl",
}
packages = {pkg["name"]: pkg for pkg in metadata["packages"]}
violations = []
for name in ("rfgui", "rfgui-components"):
    for dep in packages[name]["dependencies"]:
        if dep["name"] in backends:
            violations.append(f"{name} -> {dep['name']} ({dep['target'] or 'all targets'})")
if violations:
    raise SystemExit("Move platform dependencies to the host:\n" + "\n".join(violations))
print("Core and components have no direct dependencies on the checked host adapters.")
