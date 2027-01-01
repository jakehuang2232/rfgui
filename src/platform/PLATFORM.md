# F10 Platform decoupling

## F10.1 What the core does and what the host does

`rfgui` defines the input events, the window commands, the asset loading interface and the rendering process. `rfgui-components` depends only on the core. The host manages native windows, the system clipboard, the browser DOM, network requests and the bridge to assistive technology. Ready-made hosts are in [`rfgui-platform`](../../lib/rfgui-platform/src/lib.rs), and every system starts with the same `rfgui_platform::run(app, config)`.

| System | Type | Implementation |
| --- | --- | --- |
| macOS | `PlatformMacOS` | [AppKit](../../lib/rfgui-platform/src/macos.rs), without winit |
| Windows | `PlatformWindows` | [Win32](../../lib/rfgui-platform/src/win32.rs), without winit |
| Linux, BSD | `PlatformUnix` | [winit](../../lib/rfgui-platform/src/winit_runner.rs) |
| Browsers | `PlatformWeb` | [winit and DOM events](../../lib/rfgui-platform/src/web_runner.rs) |

An app reaches features that only one system has through `ctx.viewport.platform_mut::<PlatformMacOS>()`. There is no mobile host yet, but the core and the component library still compile for iOS and Android.

The core still uses wgpu for the GPU device, surfaces and presentation, and uses web-time on WASM through `crate::time`. On some targets these packages still use platform APIs indirectly. The dependency check looks at the packages that Cargo manifests declare directly, including aliases, optional features and target conditions.

## F10.2 Native and web adapters

`Viewport::attach` takes a target that implements `platform::SurfaceTarget`. Both runners give it a handle that owns the window. The existing `view::WindowHandle` is still available as a re-export. An app that embeds RFGUI itself can use the modules in this table directly.

| Old entry point | New location |
| --- | --- |
| `platform::desktop_backend::ArboardClipboard` | [rfgui_platform::desktop_backend](../../lib/rfgui-platform/src/desktop_backend.rs), for Windows, Linux and BSD. macOS uses NSPasteboard directly |
| `platform::web::WebCanvasSurfaceTarget` | [rfgui_platform::web_backend](../../lib/rfgui-platform/src/web_backend/canvas.rs) |
| `platform::web_backend::cursor_to_css_name` | [rfgui_platform::web_backend](../../lib/rfgui-platform/src/web_backend.rs), where `PlatformWeb` applies the cursor |
| `platform::web_backend::InMemoryClipboard` | `rfgui::platform::NullClipboard`. Each instance keeps its own text |
| `view::{load_web_font_from_url, load_browser_fonts}` | [rfgui_platform::web_backend](../../lib/rfgui-platform/src/web_backend/resources.rs) |

On the web, user actions arrive as the DOM copy, cut and paste events. At any other time, a write goes to `navigator.clipboard`, and a read sees only what this page wrote itself. See [Clipboard and dragging to other apps](#clipboard-and-dragging-to-other-apps). The desktop runner also falls back to memory when it cannot open the system clipboard. A cursor change affects only the window it belongs to. For details, see [F8 focus and input](../view/viewport/FOCUS.md) and [F9 accessibility](../view/viewport/SEMANTICS.md).

## F10.3 Images, SVG and fonts

With the default native features, `Viewport::new()` keeps reading files in the background with the standard library, and default windows can share the same files. On WASM, the Platform's `asset_loader` returns `browser_asset_loader()`. `PlatformWeb` already does this. On a WASM host without a loader, loading from a path fails, but inline RGBA and SVG content still works.

`AssetLoader::in_folder(folder)` also reads files, but looks up relative paths in `folder`. Absolute paths stay as they are. It needs `filesystem-assets`, and shares its cache with the default loader. With `rfgui-platform`, pass the loader to `RunConfig::assets`. The packaging tool decides where assets go: in a macOS `.app`, for example, they are in `../Resources`, relative to the executable's folder. The app therefore has to name the folder, and the engine does not search for it.

A custom loader can supply the original encoded data from an asset pack, from memory or from an async service. In this example, two windows share the same read-only assets.

```rust
use rfgui::platform::{AssetLoader, HeadlessBackend};
use rfgui::view::Viewport;
use std::path::Path;

let loader = AssetLoader::new(|path, request| {
    if path == Path::new("badge.svg") {
        request.complete(br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#.to_vec());
    } else {
        request.fail("asset not found");
    }
});
let left = Viewport::with_platform(HeadlessBackend::with_asset_loader(loader.clone()));
let right = Viewport::with_platform(HeadlessBackend::with_asset_loader(loader));
```

- Each call to `AssetLoader::new` gets its own cache identity. Only clones of the same loader share the path cache and the requests in progress. A custom loader receives the original path, and consecutive slashes in a URL are kept. The default file loader normalizes local paths.
- A node takes its loader from the current UI runtime when it is created. To create low-level nodes yourself, outside event handling and drawing, use `viewport.with_ui_runtime(...)`.
- The load callback runs on the UI thread. It can reply at once, or hand the `AssetRequest` to a background thread or a future. Decoding happens on the thread that replies. Copy the path first if you need it later. Dropping an unfinished request tells its readers that the load was cancelled.
- The engine decodes images, and parses and rasterizes SVG. It notifies only the windows that still use the asset. When a load finishes, it calls the Platform's `waker` to wake the event loop. The cache also keeps failed results. To replace the content of a path, use a path with a version in it.
- Register fonts with `register_font_bytes` before the first layout, then set the default font families with `set_default_font_families`. Registered fonts are still a shared resource and have nothing to do with the cache identity of image loaders. The web runner can read `window.__RFGUI_FONT_URLS__`. If the browser does not tell where a FontFace came from, list the URLs explicitly.

## F10.4 Platform

A host implements one [`Platform`](mod.rs) for each window and passes it in when it creates the Viewport. It cannot be replaced later. `default_shortcut`, `asset_loader` and `waker` are read only once, at creation. `info` is read at creation and before each frame. The Viewport calls the other methods when it needs them. The event loop, the window and the surface are not part of the interface and stay with the host.

```rust
use rfgui::{
    app::{App, AppConfig},
    platform::{
        Clipboard, ImeCommand, NullClipboard, OpenTarget, Platform, PlatformInfo, WindowCommand,
    },
    style::Cursor,
    view::Viewport,
};
use std::sync::Arc;

struct MyPlatform {
    clipboard: NullClipboard,
}

impl Platform for MyPlatform {
    fn info(&self) -> PlatformInfo {
        PlatformInfo::default()
    }
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| { /* Wake the event loop and schedule a frame */ })
    }
    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }
    fn set_cursor(&mut self, _: Cursor) {}
    fn request_redraw(&mut self) { /* Schedule a frame */ }
    fn apply_ime(&mut self, _: ImeCommand) {}
    fn apply_window(&mut self, _: WindowCommand) {}
    fn open(&mut self, _: OpenTarget) {}
    fn open_window(&mut self, _: Box<dyn App>, _: AppConfig) {}
}

let mut view = Viewport::with_platform(MyPlatform {
    clipboard: NullClipboard::default(),
});
view.set_clipboard_text("hello");
view.flush_platform();
assert_eq!(view.clipboard_text().as_deref(), Some("hello"));
```

`Viewport::new()` uses `HeadlessBackend`, which keeps the clipboard in memory and does not handle windows. An app can get the original type back with `ctx.viewport.platform_mut::<MyPlatform>()` and use features that only this platform has.

### System settings and window state

A platform tells the engine about two kinds of state. Components can only read them, and cannot reach the `Platform` itself.

| Kind | What it holds | What the platform does | How components read it |
| --- | --- | --- | --- |
| System settings | Light or dark, accent color, high contrast, reduced motion, languages, the list of screens, whether new windows can be opened, whether the system shows the menu bar | Answers with the current values in `Platform::info()`, and schedules a frame when they change | `use_platform()` |
| Window state | Size, scale, focus, minimized/maximized/fullscreen, the screen it is on | Reports it with `dispatch_app_event`, in the order it happened | `size()`, `scale_factor()`, `is_focused()`, `window_mode()` and `screen()` of `use_viewport()` |

- `info()` is called every frame, so the platform should keep the values at hand and not query the system each time.
- When the content differs from the previous frame, the Viewport sends `AppEvent::PlatformChanged` and renders the components that read `use_platform()` again. The host must not send this event itself.
- A change in window state renders only the components that read that value. If no component reads the size, resizing does not rebuild the description.
- `WindowModeChanged` and `ScreenChanged` may be sent repeatedly. The Viewport tells the app only when the mode or the screen really changes.
- `PlatformInfo` will gain fields later. Start from `PlatformInfo::default()` and change individual fields. Leave the default for anything the system cannot provide.

| System | Light or dark, high contrast, reduced motion | Accent color | Languages | Window mode | When a setting changes |
| --- | --- | --- | --- | --- | --- |
| macOS | Yes | Yes | Yes | Yes | Updates at once, except languages |
| Windows | Yes | Yes | Yes | Yes | Updates at once, except languages |
| Linux, BSD | Only if the desktop's settings portal (`org.freedesktop.portal.Settings`) provides them, read with `dbus-send` | Same as left | From `LANGUAGE`, `LC_ALL`, `LC_MESSAGES` and `LANG` | Yes. Wayland does not report the minimized state | Updates when the window gets focus again |
| Browsers | Yes | No | Yes | Only normal and fullscreen | Updates at once |

`screens` is a list of [`Screen`](mod.rs) values, with the main screen first. Each has a name, its frame, the work area without the menu bar and task bar, and the scale factor.

| System | Screen list | Work area | When it updates |
| --- | --- | --- | --- |
| macOS | Yes | Yes | At once |
| Windows | Yes | Yes | At once |
| Linux, BSD | Yes | No, same as the whole screen | When the window gets focus, moves or changes scale. winit does not report screen changes |
| Browsers | Empty | | |

Each screen also tells about its colors. The engine goes by them, and an app has nothing to do for that:

- On a screen with `hdr`, a window that shows colors outside of sRGB gets 16-bit output. `white_level` is what white is in it, and pictures get no brighter than `max_brightness`.
- On a screen that is not `color_managed` but has a `color_profile`, 8-bit output is turned into the colors of the screen. That needs the `screen-correction` feature.

An app can change both with `AppConfig::colors`.

| System | `color_profile` | `color_managed` | `hdr` | `white_level` | `max_brightness` | When it updates |
| --- | --- | --- | --- | --- | --- | --- |
| macOS | Yes | Always. The system converts from sRGB to the screen | Whether the screen is able to | 1 | What the screen is able to at best. With the brightness turned up it is less, and the system cuts off the rest | At once |
| Windows, as usual | The profile that is set for the screen | No. The pixels reach the screen as they are | No | 1 | 1 | A new profile when the window gets focus |
| Windows with HDR or automatic color management on | `None`. Windows uses one of its own | Yes | Whether HDR is on | With HDR, what the user set as the brightness of SDR content, in units of 80 nits | With HDR, what the screen reports, compared to white | When Windows reports a change of the screens, or the window gets focus |
| Linux, BSD | `None`. winit does not tell | `false`, although some Wayland desktops do it | `false` | 1 | 1 | |

`ScreenChanged` tells which of the screens has most of the window, and is sent again when something about that screen changes. Before the first frame, `Viewport::set_screen` tells it. A host has to send both, or the output of its windows stays 8-bit sRGB. On Wayland, it comes with the first focus or change of scale.

Languages are listed in the user's order of preference, in a form like `zh-TW`. Anything that cannot be read keeps its default value, which is `None` for the accent color.

### Without a window

`rfgui-platform` has functions for what needs no window. A program can call them before `run`, or without ever opening one.

| Function | What it gives | Limits |
| --- | --- | --- |
| `languages()` | What `PlatformInfo::languages` has | |
| `info()` | `PlatformInfo` as it is now | No screens on Linux and BSD, nor on macOS outside of the main thread. Linux and BSD wait for the settings portal, a second at most |
| `screen_under_pointer()` | The one of `info().screens` that the pointer is on, or else the main one | `None` where `info()` has no screens |
| `keep_screen_on()` | A `KeepScreenOn`. Until it is dropped, the screen stays on and the screen saver away | Browsers allow it only while the page shows. Linux and BSD need `gnome-session-inhibit` or `systemd-inhibit`, and a desktop that listens to it |
| `clipboard()` | The `Clipboard` of the system | On Linux and BSD, what was written can be gone once the program ends |
| `open(target)` | Whether the system took the `OpenTarget` | Refuses the same URLs as `ViewportControl::open`. Returns once the system has taken over |

The implementation on macOS must not touch `NSApplication`, as that turns a command line program into an app.

### When requests run

- `dispatch_app_*`, `dispatch_platform_contact`, `pointer_left_viewport`, `render_frame` and `app_on_shutdown` carry out the requests made during the call before they return.
- Other public methods only record a request, for example `set_focus`, `dispatch_semantic_action` and `finish_ime_session`. After calling them, the host has to call `flush_platform()` once itself.
- The order is: cursor, clipboard write, redraw, window commands, IME, opening URLs or files, opening windows, platform-specific calls, drags, file dialogs. Reading the clipboard and dispatching the paste come last. An empty string does not trigger a paste.
- `apply_ime` tells the system whether the app takes text. `ImeCommand::Enable` comes when an editor gets the focus, `Disable` when it loses it, and `SetCursorRect` when the caret moves. A system with an on-screen keyboard shows and hides it with these. Going from one editor to another sends `Disable` and `Enable` in one go, so wait until the call into the viewport returns before closing the keyboard.
- Browsers let input methods compose, and phones show a keyboard, only for an element that can be edited. While an editor has the focus, the web runner therefore gives the focus of the browser to an [invisible field](../../lib/rfgui-platform/src/web_backend/text_field.rs) next to the canvas. The window counts as focused meanwhile, but `document.activeElement` is a `textarea`. With a finger, only a tap opens the keyboard, not a swipe that starts on an editor. The field belongs to the web runner. A `PlatformWeb` in a host of your own ignores `apply_ime`.

### Rules for a Platform

- A method must not call back into the Viewport. If the system reports an event synchronously, queue it and send it after the call into the Viewport returns.
- `waker` may be called on any thread, and also while the Viewport is running. It may only wake the event loop and schedule a frame. It is not called again before the next frame, so a window that is covered or has no surface must remember the request and draw once it is back. Even when it cannot draw yet, it has to wake the loop and call `ui::run_due_timers(now)`, or results from background threads are not delivered.
- `request_redraw` is called only on the Viewport's own thread.
- On `WindowCommand::Close`, make a note of it and close the window after the call returns, without asking the app again. Make a note of `RequestClose`, `Quit` and `Restart` too, then ask first, as when the user presses the close button. `Quit` has to ask every window, and if any of them refuses, all of them stay. `Restart` works the same way and starts the program again once all windows have closed. It is called off if a window refuses.
- `open_window` is also noted first and carried out later. The `relation` in its config is relative to the window of this Platform. A host with a single window leaves `PlatformInfo::opens_windows` at `false` and drops the app it receives.
- After `StartMove` the system takes over the pointer. The Viewport cancels the press on its elements itself, so the platform does not have to report it.
- The scheme of a URL that `open` receives has already been checked. The core refuses URLs that read local files or run code, such as `file:`, `javascript:` and `data:`.
- The host drives timers with `ui::next_timer_deadline()` and `ui::run_due_timers(now)`, which cover the whole thread. `run_due_timers` also delivers what was sent through `ui_channel`, so call it on every wake-up. Then call `flush_platform()` once for each Viewport.

### Accessibility

The core does not know the accessibility service of any system. It talks to them only through `Platform::accessibility()`. A platform without this feature uses the default, `None`. One that has it returns its own implementation of [`Accessibility`](mod.rs), and the host needs no other wiring.

| Method | When the Viewport calls it | What the platform does |
| --- | --- | --- |
| `take_requests` | Before each frame | Hands over the actions and text selections the system asked for since the last call, in the order they arrived |
| `is_active` | After each frame | Answers whether an assistive tool is listening. If not, no semantic tree is built |
| `focus_changed` | When the window gets or loses the keyboard, reported with `HostFocus` | Tells the system, if it wants to know. Does nothing by default |
| `update` | After each frame, when `is_active` is true | Takes the whole semantic tree, compares it with the previous one and sends only the differences to the system |

- The system may make requests on another thread. Put them in a queue and schedule a frame, and `take_requests` picks them up. Also schedule a frame when the system starts or stops listening.
- Name a target by its `SemanticId` from the previous semantic tree. A text selection must include the node as it was when the offsets were calculated. It is ignored if the content has changed since.
- `SemanticTree` comes with `logical_size()` and `scale_factor()`, for converting to system coordinates.
- Other notifications that only one system needs do not go through the core. The host passes them directly to the platform type.

### Closing, background work, opening files and receiving drops

| Feature | How an app or component does it |
| --- | --- |
| Ask before closing | Implement `App::should_close` and return `false` to stay open. Once the question is answered, send `WindowCommand::Close` |
| Report from a background thread | Call `ui_channel(\|value\| ...)` in an event or timer, and give the `UiSender` it returns to the background thread. The receiving function stays on the UI thread and can change `State` directly |
| Open a URL or file | `event.meta.viewport().open(OpenTarget::Url(..))`. There are also `File` and `Reveal` (show in the file manager) |
| Receive content dragged from another app | In `on_drag_over`, check the format with `event.data.has(PayloadKind::Text)`, and call `accept` to take it. In `on_drop`, get the content with `text()`, `html()`, `image()` and `files()`. To accept drops on the whole window, put the handlers on the outermost element |

`FileHandle::read` does not block the UI. It calls the receiving function once the file has been read. `path()` returns `None` in a browser. Results that arrive after the window has closed are dropped, and `UiSender::is_closed` lets background work stop early.

The platform hands the content to the element as it is. It does not insert text, download URLs or convert files. That is up to the app:

- The same content can come in several formats. `has` does not read the content. Use it while the drag passes over, and read the content only after the drop.
- The content can be read only during the event. After the event, a format that has not been read returns `None`.
- The effect given to `accept` must be one that the source allows, or the drop counts as refused. `effect_allowed()` tells what the source allows. macOS and Windows narrow it down by the keys the user holds.
- For a link without text, `text()` returns its URL.
- The icon picture that comes with a file does not count as `Image`. Pictures in web pages mostly arrive as files, along with their URL.

| System | What can be received |
| --- | --- |
| macOS | Text, HTML, images, files. Not files that an app such as Photos or Mail creates only after the drop |
| Windows | Text, HTML, images, files. Not files that exist only inside an app, such as those in an archive or mail attachments |
| X11 | Files only. winit does not pass on other formats |
| Wayland | Nothing. winit sends no drag-and-drop events |
| Browsers | Text, HTML, files. Before the drop, only the formats are known, and the content cannot be read |

Differences between systems:

| System | Differences |
| --- | --- |
| macOS | The close button, Cmd+Q and logging out all ask first. A window that refuses moves to the front |
| Windows | The close button, Alt+F4, logging out and shutting down all ask first |
| X11 | winit does not report the drag position, so it is queried about every 16 ms during a drag. winit also does not let the program choose the cursor, so it still shows that a drop is possible where it is refused |
| Linux, BSD | Uses `xdg-open`. `Reveal` tries `org.freedesktop.FileManager1` first, and opens the containing folder if that is missing |
| Browsers | On leaving, only the browser's own question can be shown. Only URLs can be opened, and only after a click or key press. File names are not known before the drop. While the tab is hidden, background results wait until it is shown again |

### Clipboard and dragging to other apps

The clipboard and drags use the same content type, `DragPayload`: `Text`, `Html`, `Image`, `Files`, and `Custom`, which works only inside the window. The same content can be offered in several formats, and the receiving program picks one.

| Feature | How an app or component does it |
| --- | --- |
| Copy from a button | `event.meta.viewport().write_clipboard_items(vec![...])`, or `write_clipboard` for text alone |
| Respond to the user's copy, cut and paste | `<Element focusable on_copy on_cut on_paste>`. The event goes to the focused element and then bubbles outward. Use `set_html`, `set_image`, `text()`, `html()`, `image()` and `files()` on `event.data` |
| Drag to other apps | Call `start_drag` in an event as usual. The system takes over once the mouse leaves the window, and dragging back in turns it into a drag inside the window again. At the end, the source element gets `on_drag_end`. Its `effect` is what the other side did, or `None` if the drag was cancelled |

- Images use `ImageData`, which holds RGBA. `decode` reads PNG and JPEG, and `to_png` writes PNG. Both need the `image-codecs` feature. See [Slim builds](#slim-builds) for what works without it.
- A paste that has text comes without the image, because programs such as spreadsheets also put a picture of the text on the clipboard.
- A platform's `Clipboard` implements `read` and `write`. With only `get` and `set`, it supports only text.
- A platform that can take over a drag returns `true` from `start_drag` and then reports with `dispatch_app_drag`. If it returns `false`, the drag stays inside the window.

| System | Clipboard | Drag to other apps |
| --- | --- | --- |
| macOS | All formats, which can be present together | Yes |
| Windows | One of these: text with HTML, files, or one image | Yes |
| Linux, BSD | Same as Windows | No. winit does not provide this |
| Browsers | Text, HTML and images. Writing has to follow a click or key press, and the page must use https. Pasting from a button only gets what this page wrote itself | No |

### Opening windows

Apps and components open a new window with the same method. The window opens only after the event has been handled. Each window has its own App and Viewport, and they share no state.

```rust,ignore
// The same on every system
event.meta.viewport().open_window(Settings::new(), AppConfig {
    title: "Settings".into(),
    relation: WindowRelation::Dialog,
    ..Default::default()
});

// For one platform. In an App, use ctx.viewport.platform_mut::<PlatformMacOS>()
event.meta.viewport().with_platform(|mac: &mut PlatformMacOS| {
    mac.open_window(Palette::new(), WindowConfigMacOS {
        app: AppConfig { title: "Colors".into(), ..Default::default() },
        panel: true,
        ..Default::default()
    });
});
```

The first windows, given to `run`, `run_windows` and `run_with`, also accept platform-specific settings.

| Type | Settings only it has |
| --- | --- |
| `WindowConfigMacOS` | Transparent title bar, hidden title, content that extends under the title bar, position and visibility of the red, yellow and green buttons, blurred background, panel, tabs, shadow, the "document edited" mark |
| `WindowConfigWindows` | Mica and acrylic backgrounds, rounded corners, border and title bar colors, task bar icon, hiding from the task bar, shadow for a window without decorations |
| `WindowConfigUnix` | Application ID, X11 window type |
| `WindowConfigWeb` | The canvas id, and whether to block the browser's default behavior. A browser cannot open new windows and only prints a warning to the console |

`AppConfig::relation` sets how a new window relates to the one that opened it.

| Relation | macOS | Windows | Linux, BSD |
| --- | --- | --- | --- |
| `Attached` | Stays above its owner, and moves, minimizes and closes with it | Stays above its owner, and minimizes and closes with it | Closes with its owner. Staying above it is not guaranteed |
| `Dialog` | Same, and the owner takes no input | Same, and the owner takes no input | The owner's content takes no input, but its title bar still works |

When the user closes the owner, the apps of its attached windows are asked too. If any of them refuses, all of them stay.

### Controlling windows

Every request to a window is a `WindowCommand`, which runs after the event has been handled.

| Target | How |
| --- | --- |
| The window of an element, in an event | `event.meta.viewport().window_command(..)` |
| The same window, from a timer or async result | Get `use_viewport()` first, then call `window_command(..)` on it |
| The window of an `App` | `ctx.viewport.window_command(..)` |
| Another window you opened | Call `command(..)` on the `WindowRef` that `open_window` returned |
| The window that opened this one | Give the new App the result of `use_viewport()` when you open it |

```rust,ignore
let palette = use_state(|| None::<WindowRef>);
let toggle = move |event: &mut ClickEvent| match palette.get().filter(WindowRef::is_open) {
    Some(window) => window.command(WindowCommand::BringToFront),
    None => palette.set(Some(event.meta.viewport().open_window(Palette, config()))),
};
```

- A `WindowRef` does not keep the window open. After the window closes, `is_open()` returns `false` and further commands do nothing.
- For a window the program starts with, get the reference from `WindowRef::link(app)`, then pass the App it returns to `run_windows`.
- Positions and sizes are in logical pixels. All screens lie in one plane, with the top-left corner of the main screen at the origin. `AppConfig::position`, `SetPosition`, `AppEvent::Moved` and `Screen` use the same coordinates, so you can store a position and restore it as it is.
- System coordinates on Windows and X11 are physical pixels. The platform converts them with the scale of each screen, so that neighboring screens stay next to each other without overlapping.

| Command | Differences |
| --- | --- |
| `SetSize`, `SetPosition`, `Center` | Do nothing in fullscreen. Changing the size keeps the top-left corner in place |
| `SetPosition`, `Center`, `SetVisible`, `SetAlwaysOnTop` | Not allowed on Wayland |
| `BringToFront` | Also shows a hidden or minimized window. While the user works in another program, some systems only show a hint in the task bar |
| `SetVisible(false)` | The App keeps running, stops drawing and receives `AppEvent::Occluded(true)`. A hidden dialog leaves the input to its owner. On macOS, when all windows are hidden, clicking the Dock icon shows the frontmost one again |
| Browsers | Only `SetTitle` and `SetFullscreen` have an effect |

For a complete example, see [window_control](../../examples/examples/window_control.rs).

A window without decorations (`decorations: false`) can still be resized from its edges. For a title bar, wrap its content in the component library's `TitleBar`. It lets the user drag the window and double-click to zoom, and the buttons inside work as usual. To build your own, send `WindowCommand::StartMove` and `WindowCommand::TitleBarDoubleClick`.

### Menus

An app describes the menu bar of its window with `App::menu_bar`. Context menus use the same `Menu` type.

```rust,ignore
fn menu_bar(&mut self, _: &mut AppContext<'_>) -> Option<Menu> {
    let file = Menu::new()
        .item(MenuItem::new("Open…").shortcut(Shortcut::primary(Key::KeyO)).on_select(open))
        .separator()
        .item(MenuItem::standard(StandardItem::Close));
    Some(Menu::new().submenu("File", file))
}
```

- It is called once before each `build`. When a `State` it read changes, the menu updates too.
- Shortcuts in the menu work right away. Do not bind them again in `App::shortcuts`. If the focused element or `App::shortcuts` uses the same key, that one wins and the menu item does not run.
- The engine carries out the standard items (undo, redo, cut, copy, paste, select all, close, minimize, zoom, fullscreen, quit) and grays them out when they do not apply. Their labels are in English. Use `with_label` for another language.

| System | Where the menu bar is |
| --- | --- |
| macOS | At the top of the screen, switching with the current window. The app menu is always there. Edit is added when the menu has no Copy, and Window when it has no Minimize |
| Others | Put the component library's `MenuBar` in the title bar. Alt or F10 opens it, the arrow keys move and Esc closes. On macOS this component shows nothing, so the same UI works everywhere |

A context menu opens from `on_context_menu` of any element:

```rust,ignore
<Element on_context_menu={move |event| event.show_menu(file_menu(id))}/>
```

- The right button, the menu key, Shift+F10 and a long touch all send the event, and so does Ctrl+click on macOS.
- The innermost element with a menu wins. An empty menu leaves it to the next one outside.
- Text fields offer cut, copy, paste and select all by themselves. A handler that shows another menu replaces it, and `event.meta.prevent_default()` keeps it away.

| System | Who shows the context menu |
| --- | --- |
| macOS, Windows | The system. It can reach beyond the window |
| Linux, browsers | The engine, inside the window. It follows the light or dark setting of the system, and opens the other way near an edge |

For a complete example, see [menus](../../examples/examples/menus.rs).

If the host shows the menu bar itself, set `PlatformInfo::shows_menu_bar` to `true` and take the menu in `set_menu_bar`. Pass each key to `dispatch_app_key` first, and let the system menu have it only if it was not used. When the user picks an item, call `dispatch_app_menu`, or `dispatch_app_standard_item` for a standard item that the host added itself. When a menu opens, use `menu_item_enabled` and `standard_item_enabled` to decide what to gray out.

If the host shows context menus itself, return `true` from `show_context_menu`. The items that have no effect are grayed out already. When the user picks an item, call `dispatch_app_context_menu` with its place in `Menu::items`. When the menu closes without one, there is nothing to report. A system menu usually blocks until it closes, so open it after the call into the viewport has returned. If menus open with the press of the button on this system, return `true` from `context_menu_on_press`, and report the release that the menu kept for itself.

### File dialogs

```rust,ignore
let dialog = FileDialog::open().filter("Images", ["png", "jpg"]);
event.meta.viewport().show_file_dialog(dialog, move |files| {
    // `files` is empty if the user cancelled. Read the content with FileHandle::read
});
```

`FileDialog` has `open`, `open_many`, `folder` and `save`. You can also set the title, the file types and the starting folder. The UI does not block. The receiving function is called on the UI thread once the user has chosen. To save, write to the file you get with `FileHandle::write`. In an App, use `ctx.viewport.show_file_dialog`.

| System | Differences |
| --- | --- |
| macOS | The system panel, which slides out of the window. There is no list to switch between file types, so all types are shown together |
| Windows, Linux, BSD | Uses the `rfd` package, controlled by the `file-dialogs` feature, which is on by default. With it off, the reply is no files, right away. Linux needs XDG Desktop Portal, and falls back to `zenity` without it |
| Browsers | Can be opened only after a click or key press, gives no path and cannot choose a folder. `save` does not ask where to save. What you write is downloaded as a file |

### Single instance and staying in the Dock

`RunConfig`, given to `run_with`, sets the behavior of the whole program. By default, each start runs on its own, and the program ends when the last window closes.

| Setting | Effect |
| --- | --- |
| `single_instance` | Takes a name that no other app uses, and keeps one running copy per user. Starting the app again hands the arguments and files to the running copy, then returns from `run_with` |
| `assets` | Where the images and SVG of all windows are read from. By default, relative paths start at the working directory. When the user opens an installed app, that is not the app's folder, so use `AssetLoader::in_folder` to name the folder where the packaging tool puts the assets. See [Images, SVG and fonts](#f103-images-svg-and-fonts) |
| `gpu_memory` | How much memory of the graphics card each window sets aside. `GpuMemory::Low` takes smaller blocks, see [Graphics memory](#graphics-memory) |
| `stay_in_dock` | Used only on macOS. Stays in the Dock after the last window closes, and provides the window to open when the icon is clicked |
| `on_exit` | Called once at the very end, after all windows have closed and every App has run `on_shutdown`. On macOS, quitting does not return from `run_with`, so cleanup shared by all platforms belongs here. See [Updating and restarting](#updating-and-restarting) |

An App implements `on_launch` to receive arguments and files. The frontmost window gets them on the first start if there are arguments, when the app is started again, and when a file or URL is opened with the app on macOS. Arguments that name existing files are also put in `files`. On macOS, the file types or URLs the app can open must be registered in `Info.plist`, or the system does not send them. Wayland does not let a program move its own windows to the front.

### Graphics memory

DX12 and Vulkan hand out graphics memory in blocks, and a block stays with the window even when little of it is in use. By default the blocks are large, so memory is seldom asked for. `GpuMemory::Low` takes small ones:

```rust
let config = RunConfig {
    gpu_memory: GpuMemory::Low,
    ..Default::default()
};
```

| | `Standard` | `Low` |
| --- | --- | --- |
| Blocks on the graphics card | 128 to 256 MB | 8 to 64 MB |
| Blocks for uploads | 64 to 128 MB | 4 to 32 MB |

- Measured once, in an image viewer on Windows with DX12: one open image took 128 MB instead of 200 MB on the graphics card, and 210 MB instead of 331 MB of the process. After a 6000x4000 image was closed, it was 128 MB instead of 456 MB on the card.
- The price is that new content, such as a large image or a page that opens, asks for memory more often, and a frame may take longer then. How much longer has not been measured.
- It applies to every window, including the first. It has no effect with Metal, OpenGL and WebGPU, so none on macOS and in browsers.
- A host of its own calls `Viewport::set_gpu_memory` before `attach`, and passes the same value to `EarlyGraphics::start`.

### Updating and restarting

`WindowCommand::Restart` first asks each window, as `Quit` does. Once all of them have closed, it starts the program again with the same arguments. If a window refuses in `should_close`, the restart is called off, and the App has to send the command again when it is ready.

RFGUI does not check for, download or verify updates. That is the job of the update package the app chooses. Install the update in `on_exit`, because some packages end the program directly on Windows. Installing in an event would then skip `should_close` and `on_shutdown`, and unsaved content would be lost.

```rust
// `update` is the update that a background thread downloaded and handed to the App through ui_channel.
let update = Rc::new(RefCell::new(None));

let ready = update.clone();
let config = RunConfig {
    on_exit: Some(Box::new(move || {
        if let Some(update) = ready.take() {
            install(update);
        }
    })),
    ..Default::default()
};

// When the user presses "Restart to update", store the update first, then send the command.
viewport.window_command(WindowCommand::Restart);
```

- The order is: ask each window, run `on_shutdown` for each, run `on_exit`, start again. If the installer ends this program and opens the new version itself, the last step is never reached.
- No window is left when `on_exit` runs, so it cannot show progress or ask anything, and the user may be logging out. Finish the download beforehand and only install here.
- With `single_instance` set, a program started again during `on_exit` waits for this one to end, for about 3 seconds at most. The name is released before the restart.
- In an AppImage, the AppImage file itself is started again.

### One entry point per input

Each kind of input takes a single method call. The Viewport tells the App first, then runs the built-in behavior.

| Input | Method | What the host does |
| --- | --- | --- |
| Mouse, pen | `dispatch_app_pointer` | Send a Move before each Down and Up, also for a release outside the window. Up produces the Click, so do not send one yourself |
| Wheel | `dispatch_app_wheel` | Send the system's raw distance. Positive values scroll right or down. `set_wheel_config` sets the multipliers and the dead zone |
| Keys | `dispatch_app_key` | Work out what text the key types. The Viewport handles copy, cut, paste and text input |
| IME | `dispatch_app_ime_preedit`, `dispatch_app_ime_commit` | A commit can also be sent without a composition, for example from an emoji panel |
| Touch | `dispatch_platform_contact` | Send every finger |
| Zoom and rotation on a trackpad | `dispatch_app_gesture` | Send the ratio or radians added this time, clockwise as positive, with the start and the end |
| Content dragged from other apps | `dispatch_app_incoming_drag` | Send `Over` when it enters or moves, `Leave` when it leaves and `Drop` when it is released. Use the same `DataTransfer` for the whole drag. Creating it with `with_offer` puts off reading until an element asks, and `set_effect_allowed` fills in what the source allows. The return value is the effect a drop has, or `None` if no element accepts it. Choose the cursor from it |
| A drag the platform took over | `dispatch_app_drag` | Send `Over` and `Leave` as it passes over the app's own window, `Drop` when it is dropped there, and always `Ended` at the end. To give the drag back to the window, send `Returned` instead, then mouse events as usual |
| Arguments and files at startup, or files handed to the program later | `dispatch_app_launch` | Send it to only one window, and move that window to the front |
| Items of the system menu bar | `dispatch_app_menu`, `dispatch_app_standard_item` | Needed only by a host that shows the menu bar itself. See [Menus](#menus) |
| The user wants to close a window | `app_should_close` | Close only if it returns `true`, then call `app_on_shutdown`. To end the whole program, ask all windows first, and keep all of them if any refuses |
| Size, focus and other window events | `dispatch_app_event` | Size, scale, mode and focus are applied to the Viewport before the App is told |

Of the mouse moves, only the latest is kept. It is sent before the next frame starts or before the next event of another kind. Update the modifier keys with `set_modifiers`, before keys and wheel events. When the window gets focus, send `HostFocus(true)` first and the modifier keys after it.

`App::on_ready` is called once automatically, before the first event or frame, so the host must finish `attach` before that.

### A host with native windows

The methods above are all an app needs to embed a Viewport. A host that opens windows of its own has more to do, and most of that is the same on every system. It is in [`rfgui::host`](../host.rs), so that a host only has to translate what its system reports. All hosts of `rfgui-platform` use it.

| Type | What it does |
| --- | --- |
| `WindowInput` | Everything that can happen to a window, with one variant for each row of the table above. Size, place, focus and the like are an `AppEvent` inside `Window` |
| `WindowHost` | One for each native window. Owns its Viewport, hands it the input in order, decides when to draw, attaches the surface again when the graphics device is lost, and knows which window belongs to which |
| `Windows` | All windows of the app. Runs the timers and draws, asks before quitting, and closes windows together with those that belong to them |
| `EarlyGraphics` | Optional. Starts the graphics API in the background as soon as the program starts. `Viewport::use_early_graphics` hands it to the first Viewport before `attach`. It has to be told the same as `Viewport::set_transparent` and `Viewport::set_gpu_memory`. `attach` starts the API itself if there is nothing to use |
| `uses_direct_composition` | Whether a transparent window on Windows needs `WS_EX_NOREDIRECTIONBITMAP` when it is created. Without that, the title bar that Windows draws shows through |
| `CompositionVisuals` | Optional, for such a window. Makes DirectComposition visuals and swaps the one that the window shows. `Viewport::use_composition_visuals` takes it before every `attach`. Each new size is then drawn unseen and swapped in once its picture is complete. Without it, what is behind the window flashes while its size changes |

```rust,ignore
// When a window opens. The callbacks of the native window get a clone of `host`.
let host = WindowHost::new(config.relation, opener);
let mut viewport = Viewport::with_platform(MyPlatform::new(host.clone()));
viewport.set_app(app);
attach(&mut viewport); // scale, size and surface
host.connect(viewport, attach);
windows.add(host.clone(), native);

// In a callback of the system
host.push(AppEvent::Moved { x, y });
host.push(PlatformPointerEvent::mouse(PlatformPointerEventKind::Move { x, y }));

// With each turn of the event loop
windows.update();
open_requested_windows();
windows.close_finished(|native| native.close());
```

- Some hosts leave it to the system to tell a window when to draw. Call `run_timers` instead of `update` there. Ask the system for a frame where `needs_frame` returns `true`, and call `WindowHost::render` when it comes.
- A browser hands out a graphics device only after a while. Connect the Viewport once it has one. When the device is lost, `attach` can only start the work, and do it in `with_viewport_async`. Input waits meanwhile.
- The first window does not have to wait for the graphics API. Give its Viewport `EarlyGraphics`, leave `attach` to `connect`, and show the window. Until `is_opening` returns `false`, the host may fill the window with the clear color of the app. The app builds its content meanwhile, and the pointer and the keyboard wait for the first frame. The callback of `EarlyGraphics::start` has to wake the event loop. The Windows host does this.
- `suspend` and `resume` are for systems that take the surface away while the app is in the background.

- Callbacks may call `push` at any time, also while the Viewport is at work. The input then waits until that is done. `hold` keeps it back for longer, for example while an input method interprets a key.
- `Platform::waker` returns `host.waker(..)`, `request_redraw` calls `host.request_redraw()`, and `WindowCommand::Close` calls `host.request_close()`.
- Some callbacks have to answer the system at once. `drop_effect` tells what the last reported drag would do, and `offer_key` whether something used a key.
- For the close button, call `ask_to_close`, and for quitting, `Windows::ask_to_quit`. Both return the window that stays, if there is one. Bring that to the front.
- While `dialog_over` returns a window, keep the pointer and the keyboard from this one, and bring the dialog to the front when the user clicks here. Call `set_visible` when the app hides a window or shows it again, because a hidden dialog does not count.
- Some systems run an event loop of their own while the user resizes a window or a menu is open. Keep calling `update` there, for example from a timer.
- A panic must not unwind into code of the system, so `WindowHost` keeps it. Once `has_panicked` is true, stop the event loop, and call `resume_panic` after it has returned. Run other code of the app inside `guard`.

## F10.5 Dependency and regression checks

```sh
python3 scripts/check-platform-boundary.py
cargo check --locked --workspace --all-features --all-targets
cargo check --locked -p rfgui --target wasm32-unknown-unknown --lib
cargo check --locked -p examples --target wasm32-unknown-unknown --examples
cargo test --locked --workspace --lib --bins -- --test-threads=1
cargo test --locked -p rfgui-platform --features accessibility
```

## F10.6 Platform acceptance

You need a wasm-bindgen CLI of the same version as in Cargo.lock, a Node.js with WebSocket support and a Chrome with WebGPU support. The browser test verifies F8/F9 first, then switches to a separate test page. The server waits until the page shows its loading state before it replies with a PNG, an SVG and an HTTP 404. The test then reads the pixels and the error text on the page. It simulates dragging in text and HTML from another page, dragging in files from the desktop, choosing files and downloading, and confirms that the content can be read. Last, it checks copying from a button, the formats of the copy and paste events, changing the title, fullscreen, and that Chrome asks before leaving the page.

```sh
cargo build --locked -p examples --target wasm32-unknown-unknown --example focus_navigation --example browser_assets
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/focus_navigation.wasm --target web --out-dir target/browser-focus --out-name rfgui
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/browser_assets.wasm --target web --out-dir target/browser-focus --out-name browser_assets
node scripts/test-browser-focus.mjs target/browser-focus --assets
bash scripts/test-browser-renderer-acceptance.sh
cargo test --locked -p examples --test render_scheduling_tests -- --ignored --test-threads=1
cargo test --locked -p rfgui --lib native_portable_renderer_acceptance -- --ignored --nocapture --test-threads=1
# Linux
cargo run --locked -p examples --features accessibility,renderer-perf --example multi_window -- --verify-routing
```

### Results of this round

| Scope | Result |
| --- | --- |
| Direct dependencies | The Cargo metadata check passed. With all-features, the first level of native and WASM dependencies was checked, and neither links a desktop or browser adapter package directly. |
| CPU and headless | In the workspace lib and bin targets, 1,811 tests passed and 109 were skipped by default. Another 21 focus and component integration tests and 11 tests of the examples library with accessibility on all passed. |
| Slim macOS host | With the default features of rfgui off, 1,722 core unit tests passed and 92 were skipped by default. One integration test for bundled fonts also passed against the regular library. For the source of the fonts, see F10.7. |
| Apple M5 Metal | The 27 selected offscreen tests passed. They cover deferred loading, scrolling, focus, hover, controls, IME and the cross-platform rendering test. |
| Chrome 152 | 41 actions, 9 composition checks and 9 accessibility tree stages passed, including touch press, touch cancel and tapping a dialog button. After the delayed replies, the center pixels of the PNG and the SVG were pure red and pure blue. The font request, the display of the error text and the 404 branch were confirmed. |
| Shared rendering test | Metal and Chrome WebGPU each passed 166 frames: 96 of basic scenes, 18 of lifecycle, 18 of device switching, 10 of scroll trees and 24 of inactive scrolling. |
| Two windows | The native runner with AccessKit on passed four stages of routing injected events. After repeated suspend and resume, both windows recreated their surfaces and kept their own counters and focus. A late release after a cancelled touch did not raise the counter, and the next tap took the second window from 100 to 101. |

For the results of native presentation in two windows, a physical keyboard and the system's Chinese IME on macOS, see the [F8 native acceptance record](../view/viewport/FOCUS.md#acceptance-by-item). If the system preference is to always use tabs, the test process has to open separate windows, or the two surfaces cannot be verified. The system's Japanese IME was not tested in this round. Using the system clipboard across apps and screen readers still have to be accepted on real machines. The automated tests do not overwrite the user's system clipboard.

## F10.7 Desktop, mobile and embedded compatibility

The first embedded target is ARM Linux that can run Rust `std` and has a compatible wgpu driver. The window examples need X11 or Wayland. On other window systems, the host provides the surface and the event loop. Bare metal, `no_std`, writing directly to a framebuffer and pure software rendering are still out of scope.

| Target | Checked in this round | Still to be accepted on real devices |
| --- | --- | --- |
| macOS | Default native build, offscreen Metal, presentation in two separate windows, physical keyboard and Chinese composition events | Window behavior with automatic tabs, the system's Japanese IME and assistive technology |
| Windows x86_64 | Cross-compile check of the default runner and its tests | Windows, DPI, touch and pen, IME, clipboard, assistive technology |
| Linux x86_64 and ARM64 | Cross-compile checks of the regular and slim runner with 00_hello_world, and of the slim core and component library | X11/Wayland, Fontconfig, GPU, touch and memory use |
| Android ARM64, iOS ARM64 | Cross-compile check of the core and the component library. `rfgui-platform` has no host for them | App packaging, launch, rotation, switching between foreground and background, on-screen keyboard and touch |
| Browsers | WASM build and automated acceptance in Chrome | Mobile browsers, physical touch and system IMEs |

`cargo check` only checks the code and its dependencies. It does not verify linking, installing or running. With `system-fonts` on, the Linux example host loads Fontconfig at run time through `fontique/fontconfig-dlopen`, so the cross-compile check does not need the Fontconfig development files of the target system. A host that embeds RFGUI itself can use the same setting, provide a target sysroot, or use bundled fonts.

### Slim builds

The desktop defaults turn on every feature. If you use bundled fonts, an asset pack and synchronous decoding, turn the default features off on every dependency path. Otherwise Cargo merges the features and turns system fonts back on. Name at least one graphics API for each system you build for.

```toml
[dependencies]
rfgui = { path = "../rfgui", default-features = false, features = ["dx12", "metal", "vulkan"] }
rfgui-components = { path = "../rfgui/lib/rfgui-components", default-features = false }
```

| Core feature | What happens when it is off |
| --- | --- |
| `system-fonts` | System fonts are not discovered automatically. The host should call `register_font_bytes` and `set_default_font_families` before the first layout, with fonts that cover the target languages. The slim native example bundles Noto Sans. If a requested font does not exist, text layout tries the sans-serif family the host set. |
| `filesystem-assets` | Paths have to be resolved by an `AssetLoader`, and report an error without one. Inline images and SVG still work. |
| `background-workers` | The core loads files and does its SVG and rect pipeline work synchronously. The host can still fetch large assets asynchronously. This feature does not stop the GPU driver or other packages from starting threads. |
| `image-codecs` | The `image` crate is left out. `ImageSource::Path` reports an error, and `ImageData` has no `decode` and `to_png`. `ImageSource::Rgba` still works. |
| `extended-image-formats` | Only PNG and JPEG images are decoded, which leaves out the AVIF encoder and Rayon. SVG is handled separately by resvg. |
| `screen-correction` | Output is not turned into the colors of the screen where the system does not do that, which is on Windows without HDR. |
| `svg` | resvg and its own image decoders are left out. Every `<Svg>` reports an error. |
| `svg-text` | SVGs show without their text. |
| `dx12`, `vulkan`, `gles`, `metal`, `webgpu` | wgpu cannot use this graphics API. Without any for the system, opening a window panics. |

`image-codecs` is also a feature of `rfgui-platform`, because clipboards hold pictures as PNG. With it off, pictures do not go to the system clipboard or come from it, on any system. Drags to and from other apps still have them on Windows, as bitmaps. In browsers, a pasted picture arrives as a file, which the app can decode itself.

`desktop-clipboard` is a feature of `rfgui-platform` for Windows, Linux and BSD. By default it tries arboard. If that fails to initialize, or the feature is off, each window gets its own clipboard in memory. macOS always uses the system clipboard. `file-dialogs` controls the file dialogs on the same systems. See [File dialogs](#file-dialogs).

### Native async assets

On macOS and Windows, `waker` sets a redraw flag and wakes the event loop of the main thread. The rest of this section applies to the systems that use winit. A custom host first creates an `EventLoop<()>`, then the window group with `WindowGroup::new(&event_loop, apps)`, and finally calls `run_app` on the same event loop. A group created this way does not handle `on_launch` or single instances. Only one `EventLoopProxy` is created, during construction, and each window holds a clone. When an asset finishes loading, the loader thread sets the redraw flag through the window's `waker` and wakes the event loop, and the main thread calls `Window::request_redraw`. `WindowGroup::windows` returns each window with its [`WindowHost`](../host.rs), whose `with_viewport` gives access to the Viewport. If an app panics, the group ends the event loop, and the panic goes on from there. With `run` or `run_windows`, the runner does this for you.

### Input and lifecycle

- The [F13 keyboard adapter](../../lib/rfgui-platform/src/winit_keyboard.rs) shares the key conversion and the decision of what text a key types. `dispatch_app_key` runs the default actions. For details, see [Shortcuts and scopes](../view/viewport/SHORTCUTS.md).

- On suspend, the winit runner stops dispatching input and calls `WindowHost::suspend`, which releases keys and pointer captures and calls `Viewport::detach_surface()`. On resume, `WindowHost::resume` reads the size and scale factor again, calls `attach` and redraws. `has_surface()` tells whether the surface was created.
- The winit and web runners share the [touch adapter](../../lib/rfgui-platform/src/winit_touch.rs). Every contact goes to the Viewport it belongs to. Elements can capture each finger separately with `on_contact`. The first finger still drives the existing pointer events and drag and drop, and no other finger takes its place. For details, see the [F12 input contract](../view/viewport/GESTURES.md).
- `on_gesture` from F12 handles tap, long press, pan, zoom and rotation. `on_pointer_cancel` lets a control end an unfinished press. Touch scrolling, momentum and the wheel share the same rules for nested scrolling. The host can turn off momentum and smooth wheel scrolling with `GestureConfig`.
- The [wheel adapter](../../lib/rfgui-platform/src/winit_wheel.rs) converts to logical coordinates, adds the modifier keys and passes the event on to `dispatch_app_wheel`. The App and the Viewport get the same converted result. The event carries its own position, so the cursor does not have to move first.
- Elements receive the original pointer ID, the type, the logical coordinates and a pressure from 0 to 1. An existing host that matches `PlatformPointerEventKind` exhaustively has to add a `Cancel` branch. Cancelling a contact triggers no release, click or drop, and keeps the keyboard focus and the IME state.

### Running the checks again

Run the [cross-platform checks](../../scripts/check-platform-targets.sh) on a development machine with the matching Rust targets and the iOS SDK installed. The script checks the actual Cargo dependency graph, cross-compiles, and runs behavior tests on the local machine.

Fonts are verified in two groups. In the slim unit tests on macOS, the [test host](../view/font_system/test_fonts.rs) loads Helvetica and Hiragino Sans GB explicitly, and keeps the existing baselines for glyph positions and for line breaks with Chinese input. The [separate integration test](../../tests/bundled_font.rs) registers only the Noto Sans in the project. It verifies that, without system fonts, Latin text still gets a width and a height when the requested font is not found. A product that needs Traditional Chinese has to supply a font with Chinese glyphs.

```sh
bash scripts/check-platform-targets.sh
cargo check --locked -p examples --no-default-features --bin 00_hello_world --target aarch64-unknown-linux-gnu
```
