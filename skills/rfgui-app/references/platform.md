# What the app asks of the system

Menus, file dialogs, the clipboard, files from other apps, links and more windows. All of it has the same API on every system. What a system cannot do, it leaves out without an error, see the table at the end. Use `#[cfg(target_os = ...)]` only for settings that one system alone has.

This list of files has a menu bar, a context menu for each row, takes files that are dropped on it, and opens a second window.

```rust,no_run
use rfgui::app::{App, AppContext, WindowRef, WindowRelation};
use rfgui::platform::{FileDialog, FileHandle, Key, OpenTarget, WindowCommand};
use rfgui::style::{Layout, Length, Padding, ScrollDirection, flex};
use rfgui::ui::{
    Binding, ClickEvent, ContextMenuEvent, DragEffect, DragOverEvent, DropEvent, Menu, MenuEvent,
    MenuItem, PayloadKind, RsxNode, Shortcut, StandardItem, component, rsx, use_platform, use_state,
};
use rfgui::view::{Element, Text};
use rfgui_components::{Button, MenuBar};
use rfgui_platform::AppConfig;
use std::path::{Path, PathBuf};

/// In a browser, files have a name and content, but no path.
fn paths(files: &[FileHandle]) -> Vec<PathBuf> {
    files.iter().filter_map(|file| file.path().map(Path::to_owned)).collect()
}

/// What a row offers.
fn row_menu(files: &Binding<Vec<PathBuf>>, path: &Path) -> Menu {
    let (files, name) = (files.clone(), path.display().to_string());
    let (shown, removed) = (path.to_owned(), path.to_owned());
    Menu::new()
        .item(MenuItem::new("Copy Path").on_select(move |event| {
            event.viewport.write_clipboard(name.clone());
        }))
        .item(MenuItem::new("Show in Folder").on_select(move |event| {
            event.viewport.open(OpenTarget::Reveal(shown.clone()));
        }))
        .separator()
        .item(MenuItem::new("Remove").on_select(move |_| {
            let removed = removed.clone();
            files.update(move |files| files.retain(|file| *file != removed));
        }))
}

#[component]
fn Files(files: &Binding<Vec<PathBuf>>) -> RsxNode {
    let about = use_state(|| None::<WindowRef>);
    // Opens one window, and brings that to the front from then on.
    let show_about = move |event: &mut ClickEvent| match about.get().filter(WindowRef::is_open) {
        Some(window) => window.command(WindowCommand::BringToFront),
        None => {
            let config = AppConfig {
                title: "About".into(),
                initial_size: (320, 200),
                relation: WindowRelation::Attached,
                ..Default::default()
            };
            about.set(Some(event.meta.viewport().open_window(About, config)));
        }
    };
    let over = |event: &mut DragOverEvent| {
        if event.data.has(PayloadKind::Files) {
            event.accept(DragEffect::Copy);
        }
    };
    let dropped = files.clone();
    let drop = move |event: &mut DropEvent| {
        let new = paths(&event.data.files().unwrap_or_default());
        dropped.update(move |files| files.extend(new));
    };
    let rows = files.get().into_iter().map(|path| {
        let files = files.clone();
        let name = path.display().to_string();
        rsx! {
            <Element
                key={name.clone()}
                on_context_menu={move |event: &mut ContextMenuEvent| event.show_menu(row_menu(&files, &path))}
            >
                <Text>{name.clone()}</Text>
            </Element>
        }
    });
    rsx! {
        <Element on_drag_over={over} on_drop={drop} style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flex().column(),
        }}>
            <MenuBar />
            <Element style={{
                width: Length::percent(100.0),
                flex: flex().grow(1.0).basis(Length::Zero),
                layout: Layout::flow().column(),
                padding: Padding::uniform(Length::px(12.0)),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                {rows.collect::<Vec<_>>()}
            </Element>
            {use_platform().opens_windows.then(|| rsx! { <Button on_click={show_about}>About</Button> })}
        </Element>
    }
}

struct About;

impl App for About {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Text>"Files 1.0"</Text> }
    }
}

/// The menu bar and the components share the list, so it is in the `App`.
struct FilesApp {
    files: Binding<Vec<PathBuf>>,
}

impl App for FilesApp {
    fn menu_bar(&mut self, _ctx: &mut AppContext<'_>) -> Option<Menu> {
        let files = self.files.snapshot();
        let is_empty = files.get().is_empty();
        let clear = files.clone();
        let add = move |event: &mut MenuEvent| {
            let files = files.clone();
            event.viewport.show_file_dialog(FileDialog::open_many(), move |chosen| {
                let chosen = paths(&chosen);
                files.update(move |files| files.extend(chosen));
            });
        };
        let file = Menu::new()
            .item(MenuItem::new("Add…").shortcut(Shortcut::primary(Key::KeyO)).on_select(add))
            .item(MenuItem::new("Clear").enabled(!is_empty).on_select(move |_| clear.set(Vec::new())))
            .separator()
            .item(MenuItem::standard(StandardItem::Close));
        Some(Menu::new().submenu("File", file))
    }

    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Files files={self.files.snapshot()} /> }
    }
}

fn main() {
    let app = FilesApp { files: Binding::new(Vec::new()) };
    rfgui_platform::run(app, AppConfig { title: "Files".into(), ..Default::default() });
}
```

## Menus

- State that `App::menu_bar` and components share is a `Binding::new(...)` in the `App`. A `Binding` keeps the value that it had when it was taken, so take a `snapshot()` in every `build` and `menu_bar`.
- macOS shows the menu bar at the top of the screen. Elsewhere, only `MenuBar` of `rfgui-components` shows it. Put it in on every system: on macOS it shows nothing.
- The `shortcut` of an item in the menu bar works by itself. Do not add it to `App::shortcuts` as well. In a context menu it is only shown. `Shortcut::primary` is Cmd on macOS and Ctrl elsewhere.
- `MenuItem::standard` has undo, copy, paste, close, quit and the like. They need no handler, and are gray while they have nothing to do. `with_label` translates them.
- `on_context_menu` also comes from the menu key, Shift+F10 and a long touch. Do not build it from a press of the right button. Text fields have a menu of their own.

## Files

- `FileDialog` has `open`, `open_many`, `folder` and `save(name)`. The answer comes later, and is empty if the user cancelled.
- Write to what `save` gave with `FileHandle::write`, and read with `FileHandle::read`. Both work in browsers and do not block. `path()` is `None` in a browser, so an app for browsers keeps the `FileHandle`, not the path as above.
- `OpenTarget::File` opens a file or folder as a double-click does, and `Reveal` shows it in its folder. `Url` takes `https:`, `mailto:` and others, but not `file:`.

## Clipboard, and drag and drop

- `event.meta.viewport().write_clipboard(text)` copies text. `write_clipboard_items` takes one thing in several forms, such as `DragPayload::Html` with `DragPayload::Text`.
- For Cmd+C and Cmd+V on something that is no text field, give an `Element` `focusable` with `on_copy`, `on_cut` and `on_paste`. Fill `event.data` with `set_text` or `set_image`, or read it with `text`, `image` and `files`.
- Something can be dropped only where `on_drag_over` calls `accept`, each time. Ask `event.data.has(...)` there, and read the content in `on_drop`. It is gone after the event.
- To let the user drag something, call `event.meta.viewport().start_drag(event.meta.current_target_id(), payload, DragEffect::Copy)` in `on_pointer_move`, once the pointer has moved a few pixels with the button down. `on_drag_end` tells how it went. The same drag goes to other elements and to other apps.

## Windows

- Each window has its own `App`. `use_state`, providers and `global_state` are of one window. To share something, give both `App`s a clone of the same `Binding::new(...)`. A change draws both windows again, if each takes a `snapshot()` in its `build`.
- `open_window` returns a `WindowRef` for commands to the new window. It does not keep it open. For the other direction, give the new `App` what `use_viewport()` returned.
- `WindowCommand` minimizes, maximizes, moves, hides, renames and closes. Use `event.meta.viewport().window_command(...)` in a handler, and `use_viewport().window_command(...)` in a timer or an answer.
- `relation: WindowRelation::Dialog` blocks the window that opened it. For a question inside the window, `Dialog` of `rfgui-components` is enough, and works in browsers too.
- To draw the title bar yourself, set `decorations: false` and put the content of the bar into `TitleBar` of `rfgui-components`, with buttons to minimize and close. It moves the window.
- What only one system has is in the config of its windows, and in `with_platform`:

```rust
use rfgui_platform::AppConfig;

#[cfg(target_os = "macos")]
fn window(app: AppConfig) -> rfgui_platform::WindowConfigMacOS {
    rfgui_platform::WindowConfigMacOS { app, titlebar_transparent: true, ..Default::default() }
}

#[cfg(not(target_os = "macos"))]
fn window(app: AppConfig) -> AppConfig {
    app
}
// rfgui_platform::run(Notes, window(config));
```

## Settings of the system

`use_platform()` has `theme`, `accent_color`, `high_contrast`, `reduce_motion`, `languages` and `screens`. A component that reads it is rendered again when one changes. `use_viewport()` has what belongs to the window: `size()`, `is_focused()`, `window_mode()` and `screen()`. An `App` gets `AppEvent::PlatformChanged` and `AppEvent::Moved` in `on_event`, for example to remember where the window was for `AppConfig::position`.

## What works where

| | macOS | Windows | Linux, BSD | Browsers |
| --- | --- | --- | --- | --- |
| Menu bar | The system's | `MenuBar` | `MenuBar` | `MenuBar` |
| Context menu | The system's | The system's | Inside the window | Inside the window |
| File dialogs | Yes | Yes | Yes | No folders. `save` does not ask, and downloads |
| Clipboard | Text with HTML, pictures and files | One of these: text with HTML, a picture, files | As on Windows | Text with HTML, and pictures. A button can paste only what the page wrote |
| Drop from other apps | Yes | Yes | Only files, and nothing on Wayland | Text, HTML and files |
| Drag to other apps | Yes | Yes | No | No |
| `open` | Yes | Yes | Yes | Only URLs |
| More windows | Yes | Yes | Yes | No |
| Move, center, hide, keep on top | Yes | Yes | Not on Wayland | No. Only the title and full screen |

- Browsers allow dialogs, links and writing to the clipboard only right after a click or a key, so not in a timer.
- Screen readers need the feature `accessibility` of `rfgui-platform` on desktops, which is off by default. Turn it on for an app that others will use. In a browser, give the canvas the attribute `data-rfgui-semantics`.
- There are no notifications, tray icons or keys that work while another app is in front, and no iOS and Android. Say so instead of making up an API. Other crates may do it.
- More about each system is in `src/platform/PLATFORM.md` in the folder of `rfgui`.
