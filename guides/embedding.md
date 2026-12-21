# Hosting a viewport

`rfgui` has no windowing dependency. A host creates a `Viewport`, feeds it input, and presents its frames. The two reference hosts are the examples' [`winit_runner`](../examples/src/winit_runner.rs) for native windows and [`web_runner`](../examples/src/web_runner.rs) for a browser canvas; copy one into your project or write your own. The [platform integration guide](../src/platform/PLATFORM.md) (Traditional Chinese) covers the host adapters, asset loaders and headless services in full.

## Rendering a tree

`rsx!` only describes a tree, like React's `createElement`: a `#[component]` in it stays a deferred description until a root render resolves it. The viewport runs `App::build` through `rfgui::ui::render_root`, so an app needs nothing more. A tree built anywhere else, such as in an event handler, renders once a later `App::build` places it in the tree.

Each `Viewport` owns its component state, globals, context, timers, event hooks and redraw queue. The same `global_state::<T>` in two windows creates two values. Pass application data explicitly when windows need to share it. Inside a component, `use_viewport()` returns a handle bound to the viewport that renders it.

The engine enters the viewport runtime for App callbacks, input dispatch and rendering. A host driving a viewport directly should resolve its tree in the same runtime before calling `render_rsx`.

```rust
use rfgui::ui::{render_root, rsx};

let tree = viewport.with_ui_runtime(|| render_root(|| rsx! { <Card /> }));
viewport.render_rsx(&tree)?;
```

Register `ui::set_redraw_callback` inside `viewport.with_ui_runtime(...)` for each window. Create a `Binding` there too if updates can precede the first build. Standalone calls outside a viewport have a separate thread-local runtime. The host can call `ui::next_timer_deadline()` and `ui::run_due_timers(now)` outside a scope to service all windows on its thread.

When embedding the renderer, register `viewport.set_resource_redraw_callback(...)` to wake a sleeping host after asynchronous image or SVG work. The callback may run on a loader thread. The example runners request a redraw through a weak window reference. Each viewport tracks its own pending resources. Draining host requests preserves the pending frame until the renderer processes the completion.

## Cargo features

All of these are on by default except `renderer-test-support`. Depend on `rfgui` with `default-features = false` to choose.

| Feature | With it | Without it |
| --- | --- | --- |
| `system-fonts` | Installed fonts are discovered | The host calls `register_font_bytes` and `set_default_font_families` before the first layout |
| `filesystem-assets` | Image and SVG paths load from disk | Paths resolve through the viewport's `AssetLoader`; inline images and SVG still work |
| `background-workers` | File loading, SVG work and pipeline compilation run on worker threads | The same work runs synchronously |
| `extended-image-formats` | Every format the `image` crate decodes by default | PNG and JPEG only |
| `renderer-test-support` | Observation hooks for native integration tests | — |

Use `Viewport::with_asset_loader` to supply encoded image and SVG bytes without a filesystem.

