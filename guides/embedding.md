# Hosting a viewport

`rfgui` has no windowing dependency. A host creates a `Viewport` with its own implementation of the `Platform` trait, feeds it input, and presents its frames. [`rfgui-platform`](../lib/rfgui-platform/src/lib.rs) has ready hosts for macOS, Windows, Linux, BSD and browsers: `rfgui_platform::run` opens a window and runs an app in it. The rest of this guide is for writing your own. The [platform integration guide](../src/platform/PLATFORM.md) covers the host adapters, asset loaders and headless services in full.

## Rendering a tree

`rsx!` only describes a tree, like React's `createElement`: a `#[component]` in it stays a deferred description until a root render resolves it. The viewport runs `App::build` through `rfgui::ui::render_root`, so an app needs nothing more. A tree built anywhere else, such as in an event handler, renders once a later `App::build` places it in the tree.

Each `Viewport` owns its component state, globals, context, timers, event hooks and redraw queue. The same `global_state::<T>` in two windows creates two values. Pass application data explicitly when windows need to share it. Inside a component, `use_viewport()` returns a handle bound to the viewport that renders it.

The engine enters the viewport runtime for App callbacks, input dispatch and rendering. A host driving a viewport directly should resolve its tree in the same runtime before calling `render_rsx`.

```rust
use rfgui::ui::{render_root, rsx};

let tree = viewport.with_ui_runtime(|| render_root(|| rsx! { <Card /> }));
viewport.render_rsx(&tree)?;
```

Create a `Binding` inside `viewport.with_ui_runtime(...)` if updates can precede the first build. Standalone calls outside a viewport have a separate thread-local runtime. The host can call `ui::next_timer_deadline()` and `ui::run_due_timers(now)` outside a scope to service all windows on its thread.

## Without a window

A viewport that no window is attached to does everything but draw. `render_frame` lays out the app, so events find their elements and `semantic_tree` has their places.

`viewport.advance(duration)` lets time pass at once, with every frame and timer in it. From then on the viewport no longer goes by the real time, and `viewport.now()` is the time to put on wheel and touch events. `ui::run_due_timers(now)` leaves such a viewport at its own time, and `ui::next_timer_deadline()` does not count its timers.

`viewport.picture()` draws the app into an `ImageData` of the size that `set_size` sets. The first call starts the graphics API on the first GPU there is. It is for tests, previews and export on native systems; browsers do not have it, or `advance`.

```rust
viewport.set_size(800, 600);
viewport.set_app(Box::new(MyApp));
viewport.advance(Duration::from_secs(1));
std::fs::write("app.png", viewport.picture()?.to_png())?;
```

## The platform

A `Platform` is what the host does for one viewport: the clipboard, the cursor, redraws, window and IME commands, and the shortcuts the user's system expects. Pass it to `Viewport::with_platform`; it stays with that viewport. `Viewport::new()` uses `HeadlessBackend`, which keeps the clipboard in memory and has no window.

Report each kind of input with one call: `dispatch_app_pointer`, `dispatch_app_wheel`, `dispatch_app_key`, `dispatch_app_ime_preedit`, `dispatch_app_ime_commit`, `dispatch_platform_contact` for touches, `dispatch_app_gesture` for pinches and turns on a trackpad, and `dispatch_app_event` for the window itself. The viewport tells the app first, then runs its built-in behavior. Before these calls and `render_frame` return, they pass whatever was asked for on to the platform. After any other method, such as `set_focus` or `dispatch_semantic_action`, call `viewport.flush_platform()` once.

The viewport calls `Platform::waker` for state changes and finished image or SVG work, possibly from a loader thread. It must only schedule a frame, and it is not repeated before the next one, so a hidden window has to remember it. Hold the window weakly in it.

State flows the other way in two forms:

- **System settings**: `Platform::info` answers with the current `PlatformInfo`, such as light or dark and whether to reduce motion. The viewport asks before each frame, so keep the value at hand and schedule a frame when it changes. Components read it with `use_platform()`, and the app gets `AppEvent::PlatformChanged`.
- **Window state**: report size, scale, focus, `WindowModeChanged` and `ScreenChanged` through `dispatch_app_event`, in order with the input. Components read them with `use_viewport()`: `size()`, `scale_factor()`, `is_focused()`, `window_mode()` and `screen()`. The engine itself uses what the screen says about its colors: with `hdr`, a window gets 16-bit output for colors outside of sRGB, and pictures get as bright as `max_brightness`. Set that too, as its default is no brighter than white. Call `set_color_config` with `AppConfig::colors` when you create the viewport.

A component renders again only when something it read changes.

Screen readers and other assistive technology connect through `Platform::accessibility`. Return an `Accessibility` that queues what the system asks for and passes on the semantic tree; the viewport runs the requests before each frame and supplies the tree after it. The default is none.

A drag that an element started can go on to other apps. `Platform::start_drag` gets it once the mouse leaves the window; return `true` to carry it, and report what becomes of it through `dispatch_app_drag`. The default keeps drags inside the window.

An app reaches features only one platform has through `ctx.viewport.platform_mut::<MyPlatform>()`. With `rfgui-platform` the types are `PlatformMacOS`, `PlatformWindows`, `PlatformUnix` and `PlatformWeb`; hiding the macOS window shadow, for example, is `platform_mut::<PlatformMacOS>()` followed by `set_window_shadow(false)`.

## Cargo features

All of these are on by default except `renderer-test-support`. Depend on `rfgui` with `default-features = false` to choose. Do the same for `rfgui-components` and `rfgui-platform`, as Cargo turns on every feature that any of them asks for. The same goes for your own dependency on `wgpu`, if you have one.

| Feature | With it | Without it |
| --- | --- | --- |
| `system-fonts` | Installed fonts are discovered | The host calls `register_font_bytes` and `set_default_font_families` before the first layout, and `set_emoji_font_family` for a font with emoji |
| `filesystem-assets` | Image and SVG paths load from disk | Paths resolve through the viewport's `AssetLoader`; inline images and SVG still work |
| `background-workers` | File loading, SVG work and pipeline compilation run on worker threads | The same work runs synchronously |
| `image-codecs` | `ImageSource::Path` reads PNG and JPEG, and `ImageData` has `decode` and `to_png` | `ImageSource::Path` shows its `error`; `ImageSource::Rgba` and `ImageSource::Pixels` still work, for apps that decode images themselves |
| `extended-image-formats` | Every format the `image` crate decodes by default. Includes `image-codecs` | PNG and JPEG only |
| `screen-correction` | On a `Screen` with a `color_profile` that is not `color_managed`, windows show the right colors | They show the colors as if the screen had those of sRGB |
| `svg` | `<Svg>` draws SVGs | `<Svg>` shows its `error` |
| `svg-text` | Text in SVGs is drawn with the fonts that `Text` uses. Includes `svg` | SVGs show without their text, and the program is about 1 MB smaller |
| `dx12`, `vulkan`, `gles`, `metal`, `webgpu` | wgpu can use this graphics API, on the systems that have it | It cannot. A program without any for its system panics when it opens a window |
| `renderer-test-support` | Observation hooks for native integration tests | — |

The smallest build that opens a window on Windows needs `rfgui` with `dx12`, and `system-fonts` unless the app brings its own fonts. Computers without a driver for DirectX 12 then have no other graphics API to fall back on.

Return an `AssetLoader` from `Platform::asset_loader` to supply encoded image and SVG bytes without a filesystem. `AssetLoader::in_folder` reads files, with relative paths starting at a folder you choose instead of the working directory. Apps on `rfgui-platform` set either one as `RunConfig::assets`.

Text in an SVG takes its fonts when the SVG loads. Call `register_font_bytes` and `set_default_font_families` before that; an SVG that is already loaded keeps the fonts it has.

