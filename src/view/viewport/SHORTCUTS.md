# F13 Input System

F12 moved [multi-touch, pointer capture and gestures](GESTURES.md) into each Viewport. F13 adds keyboard shortcuts, their scopes, and the host's default actions. Both share the interaction eligibility, keyboard capture, modal and IME state described in [Focus](FOCUS.md).

## F13.1 Declaring shortcuts

```rust
use rfgui::{
    platform::{Key, Modifiers},
    ui::{Shortcut, ShortcutMap, rsx, use_node_ref},
    view::{Element, TextArea},
};

// This snippet goes in a component's render.
let search = use_node_ref();
let dest = search.clone();
let commands = ShortcutMap::new()
    .bind(Shortcut::primary(Key::KeyK), move |_| dest.focus())
    .bind(Shortcut::new(Key::F3, Modifiers::SHIFT).repeatable(), |_| {
        // Go to the previous search result.
    });

let form = rsx! {
    <Element shortcuts={commands}>
        <TextArea node_ref={search} multiline={false}/>
    </Element>
};
```

- In a component, keep the reference with `use_node_ref()`. If the App owns the command, call `NodeRef::new()` once when you create the App, store it in a field, and bind that same reference in every `App::build`. `App::build` has no component hook environment.
- `Shortcut::plain` requires that no modifier is held. `Shortcut::new` matches the physical key and the modifiers exactly, and ignores Caps Lock, Num Lock and Scroll Lock. Typed characters still come from the text the keyboard layout produces.
- `Shortcut::primary` stands for `DefaultShortcut::primary` of this viewport, see F13.3. Holding Ctrl and Cmd together does not match primary.
- Matching looks at a single KeyDown. When several bindings in one map match, the last one wins. Repeats of a held key are consumed by default. With `repeatable()` the command runs again, but only while the original target and modifiers still match. If a command moves the focus into an editor, the key must be released before it can type text. KeyUp never runs a command.
- Code that builds `ElementPropSchema` or `InteractionProperties` with a struct literal must add the `shortcuts` field. RSX can leave it out. A shortcut map is updated and removed together with its node, so there is nothing to unregister.

## F13.2 Scopes and the App

[Keyboard dispatch](keyboard.rs) and [shortcut lookup](keyboard/shortcuts.rs) find the target in the current Viewport every time. There is no registry shared between windows.

1. Nothing is processed while the window does not have the focus. The raw KeyDown first bubbles along the keyboard path. A component can block shortcuts with `mark_handled()`, `prevent_default()` or a focus request. Calling only `stop_propagation()` stops the shortcut lookup but still allows the usual text input and the default actions of controls.
2. The focused control comes first: activation with Enter and Space, and navigation with Tab and Shift+Tab, including the indent setting of a multi-line text area. A shortcut does not activate the button a second time.
3. The lookup starts at the keyboard target and takes the nearest `shortcuts`. During keyboard capture, only the capturing node is checked. A detached Popup leads back to its own dialog through `scope_owner`. A modal blocks the commands of the background and of the App.
4. In a normal window, when no scoped command matches, the map returned by the current `App::shortcuts()` is used. The default is `None`. The App can own a `ShortcutMap` and return a borrow of it from this method, see [focus_navigation](../../../examples/examples/focus_navigation.rs). The browser preflight check calls this method too, so keep it read-only. The App can receive commands even when there are no nodes. `DispatchOutcome.handled` can then be true while `dispatched` is false.
5. When `App::shortcuts()` has no match either, the keys shown in the menus of [`App::menu_bar`](../../app.rs) are used. A grayed-out item does not use its keys, and while a modal is open none of these keys work. The user can still pick a standard item from the menu itself.
6. A command is marked as handled automatically. Focus requests inside a command resolve the `NodeRef` in the current window, and the new target receives `FocusReason::Shortcut`. The same key press is not sent to the new target.

The copy, cut and paste keys are also reported as handled whenever the Viewport carries them out, so the host does not pass them on to the system menu.

An open menu receives all keys through `NodeRef::capture_keyboard()`, and the focus stays where it was. The capture ends with `release_keyboard()`, when the node is removed, or when the window loses the focus. Pressing and releasing the left Alt key alone, or pressing F10, goes to the node in the window whose role is `AriaRole::MenuBar`. When nothing uses the menu key or Shift+F10, `on_context_menu` is sent to the focused element.

`App::on_event(AppEvent::Key)` can still observe the raw input. If existing code already runs commands there, remove that handling when you switch to a shortcut map, or the command runs twice. It can also observe raw events while a modal is open.

## F13.3 Editing, IME and the clipboard

- [`Platform::default_shortcut`](../../platform/mod.rs) decides the built-in keys. It is read once when the Viewport is created. After that, query them with `Viewport::default_shortcut()`. `DefaultShortcut` contains the primary modifier, the keys for copy, cut, paste, select all, undo, redo, close, minimize, fullscreen and quit, and the modifiers for moving by word and by line. `apple()` uses Cmd and `standard()` uses Ctrl. The core always defaults to `standard()`. For the same WASM in a browser on a Mac, the platform returns `apple()`. The undo keys can also be replaced with `set_undo_keys`.
- Shortcuts do not run while either the host or the Viewport reports an IME composition. The check uses the actual keyboard target. An editable text field keeps the keys that may type text. A read-only field does not keep them. An editor keeps the copy, cut and paste keys. Enter, the arrow keys and Escape can be taken by an outer element when the built-in handling does not use them. Pressing Escape in a multi-line editor makes the next Tab leave the editor, and also lets a dialog receive the Escape.
- `Viewport::dispatch_app_key` types text and operates the clipboard only when `DispatchOutcome::allows_default()` is true. The host only decides what text the key types: [on Windows](../../../lib/rfgui-platform/src/win32_keys.rs), and [with winit](../../../lib/rfgui-platform/src/winit_keyboard.rs). On Windows and Linux, when Ctrl+Alt is held, it compares the text with the character the layout gives without modifiers, so a plain Ctrl+Alt+A is not inserted into a field. In a browser on a Mac, Option input is recognized from the runtime environment. Only printable characters that the system actually delivers are used.
- Paste reads the clipboard once. Key repeats, key release, composition and other modifiers do not read it again. On the web, `Platform::sends_clipboard_events` returns true and DOM clipboard events are used instead. The canvas handles Tab and declared shortcuts synchronously, so that winit does not dispatch the same event again. Keys reserved by the browser or the operating system may still never reach the canvas.

## F13.4 Verification

```sh
cargo test --locked -p rfgui --lib -- viewport::keyboard::tests viewport::host::tests --test-threads=1
cargo test --locked -p rfgui-platform --lib -- winit_keyboard --test-threads=1
cargo run --locked -p examples --example focus_navigation
bash scripts/check-platform-targets.sh
```

- The [core tests](keyboard/tests.rs) cover the priority of scoped and App commands, full and incremental updates, focus redirection, duplicate bindings, unmounting, window isolation, Popup, modals, IME and input capture.
- The [host entry tests](host/tests.rs) check the default clipboard actions, text input and the number of App events. The [adapter tests](../../../lib/rfgui-platform/src/winit_keyboard/tests.rs) check the text that keys type.
- In the example, focus Email and press Cmd+K (Mac) or Ctrl+K (other systems). The focus should move to Name. After F2, F4 must not switch to the dialog of the background form. Escape should return to the original field, and F4 can then open Controls.
- The browser test uses the same WASM build as the [focus acceptance check](FOCUS.md). Run `node scripts/test-browser-focus.mjs target/browser-f13 --zh-only` on the directory that contains `rfgui.js` and `rfgui_bg.wasm`.

### Acceptance record, 2026-12-18

- `cargo test --locked --workspace --lib --bins -- --test-threads=1`: 1,848 passed and 109 ignored, including 8 keyboard routing tests and 3 winit adapter tests.
- The integration tests for component focus, semantics, gestures and virtual lists: 32 passed and 4 ignored. In addition, 3 control regressions ran offscreen with Metal on an Apple M5, and all passed.
- `cargo check --locked --workspace --all-targets --all-features` and the platform check script passed. Windows x86_64, WASM, Android ARM64, iOS ARM64, Linux ARM64 and Linux x86_64 passed the compile check. The core and the components gained no platform packages.
- The headless Chrome 152 test completed 45 operations, 9 Chinese DOM composition checks and 12 accessibility tree stages. It confirmed that Ctrl+K and Cmd+K move from Email to Name, that the text is kept, and that F4 does not switch to the background dialog after F2 opens the help.
- The keys in this round were injected by the tests. Physical keyboards on native systems, the system Chinese IME, external keyboards on phones, and real ARM Linux devices are still to be checked.
