# Examples

Runnable demos of RFGUI. [`rfgui-platform`](../lib/rfgui-platform/src/lib.rs) opens their windows. Run every command from the repository root.

| Command | Shows |
| --- | --- |
| `cargo run -r -p examples --bin 01_window` | The guide to the framework, with live examples |
| `cargo run -r -p examples --bin 00_hello_world` | A minimal app |
| `cargo run -r -p examples --example multi_window` | Two windows on one event loop |
| `cargo run -r -p examples --example focus_navigation` | Tab traversal between fields |
| `cargo run -r -p examples --example virtual_list` | A list of 100,000 rows |

## 01_window

A guide to the framework with live examples. The sidebar has a chapter each for components, layout, style, interaction, motion, rendering and the component library. A page says what a feature is for, lets you change its properties, and ends with what to watch for.

Search with Cmd+K or Ctrl+K. It finds pages and sections by topic or by the name of a property, such as `box_shadow` or `use_timeout`. The arrow keys choose a result and Enter opens it.

The floating Inspector toggles dark mode, animations, render-time tracing and the debug overlays.

To run it in a browser, install [Trunk](https://trunkrs.dev/) and serve it:

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cd examples/bin/01_window
trunk serve --release
```

On the Web, add `data-rfgui-semantics` to the app canvas to enable the DOM accessibility mirror.

## multi_window

Uses `rfgui_platform::run_windows` with two independent counters. Click the top of a window to increment it, or use Tab to choose a button and Enter or Space to activate it. Closing either window leaves the other running. The `run(app, config)` entry point uses the same event loop with a single window.

To check the winit event loop on a visible Windows or Linux desktop, run the following command. macOS windows do not use winit; `cargo test -p rfgui-platform` covers them with AppKit events.

```bash
cargo run --locked -p examples --example multi_window --features renderer-perf -- --verify
```

The check injects winit focus, mouse, touch and suspend/resume events. It verifies focus restoration, surface recreation, independent counters and presentation counts, then closes the first window and updates the second. `--verify-routing` runs just the event and lifetime checks when the desktop is locked. It permits zero presented frames.

## focus_navigation

Uses Tab and Shift+Tab to move between editable fields and skip disabled controls. The desktop wraps at either end. The Web runner returns focus to the surrounding page. See the [focus and keyboard guide](../src/view/viewport/FOCUS.md) (Traditional Chinese) for editor settings, custom navigation and the Chrome check.

Run `cargo run --locked -p examples --features accessibility --example focus_navigation` for the native AccessKit adapter. The [accessibility guide](../src/view/viewport/SEMANTICS.md) (Traditional Chinese) covers semantic roles, names, actions and host integration.

## virtual_list

Scrolls through 100,000 rows. Append `-- --dynamic` to measure variable-height rows on desktop. The Web demo uses measured heights by default. Use Tab to focus the list, then the arrow keys, Page Up, Page Down, Home or End to navigate. The [virtualization guide](../lib/rfgui-components/src/layout/VIRTUAL_LIST.md) (Traditional Chinese) covers row identity, overscan, TreeView, Select and measurement results.
