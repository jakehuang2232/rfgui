# 🧩 RFGUI

<p align="center">
  <b>A retained-mode GUI framework for Rust that plans every frame like a game engine.</b>
</p>

<p align="center">
  <a href="https://jakehuang2232.github.io/rfgui/">Live demo</a> ·
  <a href="#rsx">RSX</a> ·
  <a href="#try-it">Try it</a> ·
  <a href="#documentation">Documentation</a> ·
  <a href="changelogs/">Changelog</a>
</p>

<p align="center">
  <a href="https://crates.io/crates/rfgui"><img src="https://img.shields.io/crates/v/rfgui.svg" alt="crates.io" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT license" /></a>
</p>

![The 01_window showcase, rendered by RFGUI](examples/screenshots/showcase.png)

**RFGUI draws only what changed.** Every node records what it paints. The engine keeps each raster that is still valid and compiles the rest into a frame graph of GPU passes on `wgpu`, the way a modern game engine plans a frame. You write the UI in [`rsx!`](#rsx), a JSX-like syntax checked by the Rust compiler, and the renderer works out what has to be drawn.

## Why RFGUI

- ✍️ **UI in typed RSX.** Components are functions that return `rsx!` trees, with hooks for state. Tags, props and style blocks are checked by the Rust compiler. See [RSX](#rsx) below.
- ♻️ **Unchanged content is not painted twice.** Painted content is grouped into surfaces, and a surface keeps its raster until something it depends on changes. The raster work in a frame follows what changed, not how much is on screen.
- 🎞 **Motion reuses rasters.** Transforms, clips, scrolling and opacity live in compositor property trees, apart from the painted content. A scroll, a fade or a moving panel can composite the raster it already has.
- 🧠 **A frame graph instead of a list of draw calls.** Each pass declares the textures and buffers it reads and writes. Execution order and resource lifetimes come from the graph, so rendering order is deterministic.
- 🛡 **The cache cannot break a frame.** Kept surfaces are only a cache. A miss draws the content again, and a surface the cache cannot keep is drawn into a frame-local texture. Nothing falls back to a second renderer or skips a frame.
- 🔍 **You can watch it decide.** A debug overlay outlines every surface in green (reused), orange (drawn again and kept) or red (drawn and not kept). Turn it on in the showcase's Inspector, or set `RFGUI_DEBUG_RETAINED_AUTO=1`.
- 🎨 **Your shader joins the scene.** A `GpuPaintSource` is one WGSL draw, or a set of your own render passes that read each other's textures. The frame graph orders them with the engine's passes, and the result is composited with the scene's transforms, clips and effects.
- 📉 **Work follows what is visible and what changed.** A component whose props, state and context did not change skips its render. Virtualized lists build only the rows in view. Frames are produced on demand, so an idle window does not redraw.

RFGUI is **not** an immediate-mode GUI like egui or imgui. It is closer in spirit to retained UI frameworks combined with engine-style render pipelines.

## RSX

UI is written in `rsx!`, a JSX-like syntax that the Rust compiler type-checks. A tag is a Rust type and a prop is a typed field, so a misspelled prop or a value of the wrong type fails to compile.

```rust
use rfgui::style::{Layout, Length};
use rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state};
use rfgui::view::{Element, Text};

#[component]
fn Counter(label: &str) -> RsxNode {
    let count = use_state(|| 0);
    let increment = {
        let count = count.clone();
        move |_: &mut ClickEvent| count.update(|n| *n += 1)
    };
    rsx! {
        <Element style={{ layout: Layout::flow().column(), width: Length::px(200.0) }} on_click={increment}>
            <Text>{format!("{label}: {}", count.get())}</Text>
        </Element>
    }
}
```

A component is a function: its parameters are its props, its state lives in hooks, and its events bubble up the tree as in the DOM.

### Styles, states and lists

`style={{ ... }}` is a typed block, not a string. A value is any Rust expression, including `if`. Hover styles nest inside it, and transitions are listed next to the styles they animate. A list is an iterator of `rsx!` nodes, each with a `key`.

```rust
use rfgui::style::{
    Align, BorderRadius, Color, Cursor, Layout, Length, Padding, Transition, TransitionProperty,
};
use rfgui::ui::{RsxNode, component, rsx, use_state};
use rfgui::view::{Element, Text};

#[component]
fn Tabs(labels: &[String]) -> RsxNode {
    let selected = use_state(|| 0);
    let current = selected.get();
    let tabs = labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let selected = selected.clone();
            rsx! {
                <Element
                    key={index}
                    style={{
                        padding: Padding::uniform(Length::px(8.0)),
                        border_radius: BorderRadius::uniform(Length::px(6.0)),
                        background: if index == current { Color::rgb(59, 130, 246) } else { Color::transparent() },
                        cursor: Cursor::Pointer,
                        hover: {
                            background: Color::rgb(96, 165, 250),
                        },
                        transition: [
                            Transition::new(TransitionProperty::BackgroundColor, 150).ease_in_out(),
                        ],
                    }}
                    on_click={move |_| selected.set(index)}
                >
                    <Text>{label.clone()}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();

    rsx! {
        <Element style={{ layout: Layout::flex().row().align(Align::Center), gap: Length::px(4.0) }}>
            {tabs}
        </Element>
    }
}
```

### Components as tags

Your components and the built-in elements are used the same way. A `children` parameter takes the nested content, a prop with no value is `true`, and a child can be text, an expression or another `rsx!` tree.

```rust
use rfgui::style::{Layout, Length, Padding};
use rfgui::ui::{RsxNode, component, rsx, use_state};
use rfgui::view::{Element, Text};
use rfgui_components::{Button, ButtonVariant, Switch};

#[component]
fn Panel(title: &str, children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Element style={{
            layout: Layout::flow().column(),
            gap: Length::px(8.0),
            padding: Padding::uniform(Length::px(12.0)),
        }}>
            <Text>{title}</Text>
            {children}
        </Element>
    }
}

#[component]
fn Settings() -> RsxNode {
    let dark_mode = use_state(|| false);
    let saved = use_state(|| false);
    let was_saved = saved.get();
    rsx! {
        <Panel title="Appearance">
            <Switch label="Dark mode" binding={dark_mode.binding()} />
            <Button variant={Some(ButtonVariant::Contained)} on_click={move |_| saved.set(true)}>Save</Button>
            <Button variant={Some(ButtonVariant::Text)} disabled>Reset</Button>
            {if was_saved {
                rsx! { <Text>Saved</Text> }
            } else {
                RsxNode::fragment(vec![])
            }}
        </Panel>
    }
}
```

`rsx!` only describes a tree, as React's `createElement` does: a component in it runs when the tree is rendered, and is skipped when its props, state and context did not change. The [components guide](guides/components.md) covers props, children and keys in full.

## What's included

**Authoring**

- RSX-style UI declaration via `rfgui-rsx`
- `#[component]` functions with typed props, children and hooks (`use_state`, `use_memo`, `use_callback`, `use_context`, `use_mount`, `use_timeout`, `use_node_ref`, …), with local and global keys
- Error boundaries that catch a panicking component (desktop)

**Layout**

- Flow, flex and inline formatting with baselines
- Absolute positioning anchored to other elements, with collision handling
- Scrolling, including nested scroll containers
- Custom layout algorithms as a `LayoutPolicy` on an ordinary `Element`, without writing a host element
- Virtualized lists, trees and select menus with fixed or measured row heights
- Menu bars and context menus, from the system where it has them

**Text**

- Text shaping and wrapping across scripts, and selection
- An editable `TextArea` with IME, clipboard and undo, in which ranges of the text can have styles and handlers of their own or be shown as elements

**Style and animation**

- Typed styles: per-side borders, per-corner radii, gradients, box shadows, group opacity, 2D and 3D transforms with back-face hiding
- Keyframe animations and style transitions, including size and position

**Input**

- Pointer, hover, wheel, keyboard and focus events that bubble up the tree as in the DOM
- Multi-touch contacts and gestures: tap, double tap, long press, pan, pinch and rotate, with pans handed to nested scrollers and continued with inertia
- Focus: Tab traversal, focus rings, modal focus scopes and roving focus inside composite controls
- Scoped keyboard shortcuts and application commands that respect modal boundaries and IME composition

**Accessibility**

- A semantic tree of roles, names and actions, exposed through opt-in AccessKit (native) and DOM (Web) adapters

**Hosting**

- Desktop (macOS / Linux / Windows) and the browser through WebAssembly
- No windowing dependency in the core: a host adapter feeds input and presents frames
- Several windows on one event loop, each `Viewport` with its own state, timers and focus
- Cargo features to build without system font discovery, filesystem access or worker threads

## Try it

The fastest way to see RFGUI is the showcase. It needs stable Rust and a GPU.

```bash
git clone https://github.com/jakehuang2232/rfgui
cd rfgui
cargo run -r -p examples --bin 01_window
```

The showcase is a guide to the framework that is itself an RFGUI app. Its pages explain components and state, layout, style, interaction, motion and rendering, each with an example to try and the mistakes to avoid. Search finds a page by its topic or by the name of a property, such as `box_shadow`. The floating Inspector toggles dark mode, animations, render-time tracing and the debug overlays.

| Command | Shows |
| --- | --- |
| `cargo run -r -p examples --bin 01_window` | The guide to the framework, with live examples |
| `cargo run -r -p examples --example multi_window` | Two windows with independent state on one event loop |
| `cargo run -r -p examples --example focus_navigation` | Tab traversal between fields; add `--features accessibility` for the AccessKit adapter |
| `cargo run -r -p examples --example virtual_list` | A list of 100,000 rows; append `-- --dynamic` for measured row heights |

The [examples README](examples/README.md) describes each demo.

### In a browser

The showcase also builds for the browser with [Trunk](https://trunkrs.dev/).

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cd examples/bin/01_window
trunk serve --release
```

WebAssembly cannot return freed memory to the OS, so prefer the desktop build for long-running use.

## Use it in a project

```bash
cargo add rfgui rfgui-platform rfgui-components
```

Use the same version of each. `rfgui-components` is optional.

An app implements `App`, whose `build` returns the tree to show:

```rust
use rfgui::app::{App, AppContext};
use rfgui::ui::{RsxNode, rsx};

struct CounterApp;

impl App for CounterApp {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Counter label="Clicks" /> }
    }
}
```

`rfgui` does not open windows itself. `rfgui-platform` does, with the same call on macOS, Windows, Linux and in a browser:

```rust
fn main() {
    rfgui_platform::run(CounterApp, rfgui_platform::AppConfig::default());
}
```

[`examples/bin/01_window/main.rs`](examples/bin/01_window/main.rs) is a complete app. To put a `Viewport` into a window of your own, read the [hosting guide](guides/embedding.md), which also lists the Cargo features for reduced builds.

### With a coding agent

[`skills/rfgui-app`](skills/rfgui-app/SKILL.md) teaches coding agents to write RFGUI apps: the rules of `rsx!`, state, layout and what differs from React and CSS, the component library, and tests and pictures without a window. The tests of this repository compile its examples.

The folder is an [Agent Skill](https://agentskills.io). For an agent that does not load those, put this into the instructions of your app, such as its `AGENTS.md`:

```markdown
This app uses RFGUI. Before you write UI code, read `skills/rfgui-app/SKILL.md` in the
folder of the `rfgui` package. This prints the folder:
`cargo metadata --format-version 1 | grep -oE '"manifest_path":"[^"]*rfgui[^"]*"'`
```

The guide comes with the package, so the agent reads the one for the version your app uses. Versions up to `0.2.0-beta.1` do not have it yet.

## Component library

`rfgui-components` builds on the core and adds a theme:

- **Inputs** — `Button`, `IconButton`, `Checkbox`, `Radio`, `Switch`, `Slider`, `ColorPicker`, `ColorField`, `ColorWheel`, `TextField`, `NumberField`, `Select`, `ToggleButton`, `ToggleButtonGroup`
- **Layout and containers** — `Grid`, `Table`, `Tabs`, `Accordion`, `TreeView`, `VirtualList`, `DynamicVirtualList`, `Window`
- **Menus and title bars** — `MenuBar`, `TitleBar`
- **Feedback** — `Alert`, `Dialog`, `ProgressBar`, `Spinner`, `Snackbar`, `Tooltip`
- **Theme** — `Theme` tokens for color, typography, spacing, radius, shadow and motion, following the light or dark setting of the system unless the app picks a theme

`Grid` lays out any children in content-sized, flexible and fixed columns, built on the public layout protocol. `Table` shows data in columns that the user can sort and resize, and builds only the rows in view.

## Documentation

| Topic | Guide |
| --- | --- |
| Writing apps, for coding agents | [skills/rfgui-app/SKILL.md](skills/rfgui-app/SKILL.md) |
| Components, props, children and keys | [guides/components.md](guides/components.md) |
| Custom layouts | [guides/custom-layouts.md](guides/custom-layouts.md) |
| Custom paint and host elements | [guides/custom-retained-components.md](guides/custom-retained-components.md) |
| Hosting a viewport and reduced builds | [guides/embedding.md](guides/embedding.md) |
| Architecture: style model, rendering pipeline, frame graph | [guides/architecture.md](guides/architecture.md) |
| What is public and how to write code that lasts | [guides/stability.md](guides/stability.md) |
| Focus and keyboard navigation | [src/view/viewport/FOCUS.md](src/view/viewport/FOCUS.md) |
| Keyboard shortcuts and commands | [src/view/viewport/SHORTCUTS.md](src/view/viewport/SHORTCUTS.md) |
| Touch and gestures | [src/view/viewport/GESTURES.md](src/view/viewport/GESTURES.md) |
| Accessibility | [src/view/viewport/SEMANTICS.md](src/view/viewport/SEMANTICS.md) |
| Platform integration | [src/platform/PLATFORM.md](src/platform/PLATFORM.md) |
| Virtualized lists, trees and menus | [lib/rfgui-components/src/layout/VIRTUAL_LIST.md](lib/rfgui-components/src/layout/VIRTUAL_LIST.md) |
| State updates and render snapshots | [src/ui/state/README.md](src/ui/state/README.md) |
| Component memoization | [src/ui/component/MEMO.md](src/ui/component/MEMO.md) |

## Status

RFGUI is in beta: apps can be built with it, but some APIs will still change before the first stable release. The [stability guide](guides/stability.md) says which parts are meant to be used. The current release is `0.2.0-beta.1`, and each release lists its breaking changes in [`changelogs/`](changelogs/). macOS is where it is used most; Windows and Linux compile but have not been tried on real machines yet. The [roadmap](ROADMAP.md) has what is left.

## Development

```bash
cargo clippy --all-targets --all-features
cargo test
```

The tree is not `rustfmt`-clean as a whole, so format only the files you change:

```bash
rustfmt --edition 2024 path/to/file.rs
```

Tests that need a GPU adapter are ignored by default; run them with:

```bash
cargo test -- --ignored --test-threads=1
```

A few of them share global state and can fail when run in parallel.

`scripts/` holds the wider checks: `check-platform-targets.sh` type-checks the reduced and cross-target builds and keeps platform crates out of the core, and the `test-browser-*` and `test-production-gpu-closure.sh` scripts run the browser and native GPU acceptance suites.

## License

[MIT](LICENSE)

`rfgui-components` bundles the Material Symbols font by Google, which is under the Apache License 2.0. An app that uses its icons has to include that license; see [the notice](lib/rfgui-components/THIRD-PARTY-NOTICES.md).
