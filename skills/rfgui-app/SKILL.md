---
name: rfgui-app
description: How to build an app with RFGUI, the Rust GUI framework (crates rfgui, rfgui-platform, rfgui-components). Use when a project depends on rfgui, when writing or fixing rsx!, #[component], hooks, style blocks, layout or events in such an app, when starting a new RFGUI app, or when testing one. Not for changing RFGUI itself.
---

# Building apps with RFGUI

RFGUI looks like React with JSX, but it is Rust, and its layout is not CSS. Do not fill gaps from memory of React, CSS or older versions of RFGUI. The API still changes between versions.

## Look things up in the version the project uses

This file and the guides are part of the `rfgui` package, so the copy that Cargo downloaded fits the project's version. This prints the folders:

```bash
cargo metadata --format-version 1 | grep -oE '"manifest_path":"[^"]*rfgui[^"]*"'
```

| To find | Read, in the folder of `rfgui` |
| --- | --- |
| Style values: lengths, colors, borders, shadows, transitions, animations, positioning | `skills/rfgui-app/references/style.md` |
| Ready-made buttons, fields, dialogs, tables, lists and the theme | `skills/rfgui-app/references/components.md` |
| Text that is edited: `TextArea`, coloring words, chips in the text | `skills/rfgui-app/references/text-editing.md` |
| Settings of the window and the app, saving by itself and before closing | `skills/rfgui-app/references/window.md` |
| Every property of `Element`, `Text`, `TextArea`, `Image` and `Svg`, and every style property | `src/view/tags.rs`, the structs `*PropSchema` |
| Tests: typing, choosing, dialogs, slow work, pictures | `skills/rfgui-app/references/testing.md` |
| Events and their methods | `src/ui/event.rs` |
| Props, children, keys, skipping renders | `guides/components.md` |
| Focus, shortcuts, gestures, accessibility, undo | `src/view/viewport/*.md` |
| Menus, file dialogs, the clipboard, drag and drop, links, more windows, and what each system can do | `skills/rfgui-app/references/platform.md` |
| The details of each system, a smaller build, RFGUI in a window of your own | `src/platform/PLATFORM.md`, `guides/embedding.md` |
| A layout or a drawing that the built-in elements cannot do | `guides/custom-layouts.md`, `guides/custom-retained-components.md` |
| What a new version breaks | `changelogs/` |

The props of a component in `rfgui-components` are in its `*Props` struct, or in the parameters of its function, under `src/` of that package.

## Start an app

```bash
cargo add rfgui rfgui-platform rfgui-components
```

All three need the same version. `rfgui-components` is optional.

```rust,no_run
use rfgui::app::{App, AppContext};
use rfgui::style::{Align, JustifyContent, Layout, Length};
use rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state};
use rfgui::view::{Element, Text};
use rfgui_components::{Button, use_theme};
use rfgui_platform::AppConfig;

#[component]
fn Counter(label: &str) -> RsxNode {
    let count = use_state(|| 0);
    let increment = {
        let count = count.clone();
        move |_: &mut ClickEvent| count.update(|n| *n += 1)
    };
    rsx! {
        <Element style={{ layout: Layout::flow().column(), gap: Length::px(8.0) }}>
            <Text>{format!("{label}: {}", count.get())}</Text>
            <Button on_click={increment}>Add one</Button>
        </Element>
    }
}

/// The root fills the window. Without a background and a text color of its own
/// it shows through to `AppConfig::clear_color`.
#[component]
fn Root() -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flex().column().align(Align::Center).justify_content(JustifyContent::Center),
            background: theme.color.layer.app.clone(),
            color: theme.color.text.primary.clone(),
        }}>
            <Counter label="Clicks" />
        </Element>
    }
}

struct CounterApp;

impl App for CounterApp {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Root /> }
    }
}

fn main() {
    let config = AppConfig {
        title: "Counter".into(),
        initial_size: (800, 600),
        ..Default::default()
    };
    rfgui_platform::run(CounterApp, config);
}
```

Keep `build` this small and put hooks into components.

## Rules for `rsx!`

- A tag is a Rust type in scope, and a prop is one of its fields. Unknown props and values of the wrong type do not compile, so `cargo check` finds most mistakes. Run it often.
- Prop names are snake case: `on_click`, not `onClick`. There is no `class`, `id` or `<div>`. Use `Element` for boxes.
- `style={{ ... }}` is a typed block: `width: Length::px(120.0)`, never `"120px"`.
- A prop takes `{expression}` or a literal: `title="Notes"`, `max=100.0`. A prop without a value is `true`: `<Button disabled>`.
- An optional prop takes the value itself or an `Option`.
- Children are text, `{expression}` or tags. An expression may be a string, an `RsxNode`, a `Vec<RsxNode>` or an `Option<RsxNode>`. Put text that has punctuation into quotes: `<Text>"It's done."</Text>`.
- Leave something out with an `Option`: `{open.then(|| rsx! { <Text>Open</Text> })}`.
- Give every item of a list a `key` that belongs to the record, such as its id. The index makes state stick to the wrong item after sorting or deleting. The key goes on the outermost tag of the item, also when that is an `Element` around a component.
- A component keeps its state as long as it stays in the same place in `rsx!`. What a condition shows or hides before it does not matter.
- A generic component names its type: `<Select::<String, String> ... />`, closed with `</Select>`.

## Components

`#[component]` turns a function into a tag. Its parameters are the props.

- A prop is borrowed: `title: &str` for a `String`, `items: &[Item]` for a `Vec<Item>`, `item: &Item` for anything else. A `Copy` value is taken as it is: `size: f32`.
- `Option<T>` makes a prop optional. For a type that is not `Copy`, write `&Option<T>`.
- `children: Vec<RsxNode>` takes the nested content.
- Props have to be `Clone + PartialEq`, as state and shared values do. A component is not rendered again while its props, its state and what it reads stay equal.

## State

| Need | Use |
| --- | --- |
| Something one component remembers | `use_state(\|\| first)` |
| A child that reads and changes it | Pass `state.binding()` to a prop of type `&Binding<T>` |
| A value for a whole subtree | `<Provider::<T> value={...}>` around it, `use_context::<T>()` or `use_context_expect::<T>()` inside |
| One value for the whole window | `global_state(\|\| first)` once at the root, then `use_global_state::<T>()`. It panics if nothing set a first value |
| A value that is expensive to compute | `use_memo(deps, \|\| ...)` |
| A handler that stays the same between renders | `use_callback(deps, \|value\| ...)` |
| Something later, or again and again | `use_timeout(enabled, delay, \|\| ...)` fires once, `use_interval` repeats |
| Set up and clean up | `use_mount(\|\| { ...; move \|\| cleanup })` |
| Focus, scroll or select from a handler | `use_node_ref()`, see Events |
| Light or dark, reduced motion, the languages of the user | `use_platform()` |
| Size of the window, for a narrow layout | `let (width, height) = use_viewport().size()` |
| The screen the window is on, with its color profile | `use_viewport().screen()`, `None` if unknown |

- Call hooks at the top of a component, always in the same order, never in an `if`, a loop or a closure.
- `get` returns the value of this render. A handler that has just called `set` still reads the old one. Use `update(|value| ...)` for changes that build on the current value.
- **There is no `use_effect`.** Nothing runs because a value changed. Save, load or send in the event handler that makes the change.
- Do not copy a prop into `use_state`. It is only the first value and does not follow the prop.
- Providers and global state are found by type. Wrap each value in a struct of its own.
- Clone a `State` into each closure that needs it. Clones share one value.

```rust
use rfgui::style::{Layout, Length};
use rfgui::ui::{Callback, RsxNode, component, rsx, use_callback, use_state};
use rfgui::view::{Element, Text};
use rfgui_components::{Button, Checkbox, TextField};
use std::rc::Rc;

#[derive(Clone, PartialEq)]
struct Todo {
    id: u64,
    title: String,
    done: bool,
}

/// The handlers stay the same between renders, so only a row whose `todo`
/// changed is rendered again.
#[component]
fn TodoRow(todo: &Todo, set_done: &Callback<(u64, bool)>, remove: &Callback<u64>) -> RsxNode {
    let id = todo.id;
    let remove = remove.clone();
    let toggle: Rc<dyn Fn(bool)> = {
        let set_done = set_done.clone();
        Rc::new(move |done| set_done.call((id, done)))
    };
    rsx! {
        <Element style={{ layout: Layout::flow().row(), gap: Length::px(8.0) }}>
            <Checkbox label={todo.title.clone()} checked={todo.done} on_change={toggle} />
            <Button on_click={move |_| remove.call(id)}>Remove</Button>
        </Element>
    }
}

#[component]
fn Todos() -> RsxNode {
    let todos = use_state(Vec::<Todo>::new);
    let draft = use_state(String::new);
    let add: Rc<dyn Fn(&str)> = {
        let (todos, draft) = (todos.clone(), draft.clone());
        Rc::new(move |title| {
            let title = title.trim().to_owned();
            if title.is_empty() {
                return;
            }
            todos.update(move |todos| {
                let id = todos.iter().map(|todo| todo.id).max().unwrap_or(0) + 1;
                todos.push(Todo { id, title, done: false });
            });
            draft.set(String::new());
        })
    };
    let set_done = {
        let todos = todos.clone();
        use_callback((), move |(id, done)| {
            todos.update(move |todos| {
                if let Some(todo) = todos.iter_mut().find(|todo| todo.id == id) {
                    todo.done = done;
                }
            });
        })
    };
    let remove = {
        let todos = todos.clone();
        use_callback((), move |id| todos.update(move |todos| todos.retain(|todo| todo.id != id)))
    };
    let list = todos.get();
    let rows = list
        .iter()
        .map(|todo| {
            rsx! {
                <TodoRow key={todo.id} todo={todo.clone()} set_done={set_done.clone()} remove={remove.clone()} />
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{ layout: Layout::flow().column(), gap: Length::px(8.0) }}>
            <TextField label="New task" binding={draft.binding()} on_submit={add} />
            {rows}
            {list.is_empty().then(|| rsx! { <Text>"Nothing to do."</Text> })}
        </Element>
    }
}
```

To ask before removing, keep the id in state, and put one `Dialog` beside the list instead of one into each row.

## Events

- Handlers are closures: `on_click={move |event| ...}`. Name the type when the closure is a variable: `move |_: &mut ClickEvent| ...`. Types are in `rfgui::ui`.
- Events go up from the innermost element. `event.meta.stop_propagation()` ends that, and `event.meta.prevent_default()` turns off what the engine does by itself. `on_pointer_enter` and `on_pointer_leave` do not go up.
- An `Element` with `on_click` cannot be reached with the keyboard. Use `Button`, or add `focusable`, `keyboard_activation` and `semantics`.
- `event.meta.target()` tells the size and place of the element. Sizes are not known while rendering.
- `event.meta.viewport()` is the window: open a link, copy text, show a file dialog, close. Only what a menu item gets, `MenuEvent`, has no `meta` and has the window as `event.viewport`.
- To act on another element, give it a `node_ref`. The calls take effect after the handler, so it can show an element and focus it in one go. `event.meta.node(&list)` reads its size and scroll offset.

```rust
use rfgui::platform::{OpenTarget, WindowCommand};
use rfgui::style::{Layout, Length, ScrollDirection};
use rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_node_ref, use_state};
use rfgui::view::{Element, Text};
use rfgui_components::{Button, TextField};

#[component]
fn Log() -> RsxNode {
    let lines = use_state(Vec::<String>::new);
    let draft = use_state(String::new);
    let (field, list) = (use_node_ref(), use_node_ref());
    let add = {
        let (lines, draft) = (lines.clone(), draft.clone());
        let (field, list) = (field.clone(), list.clone());
        move |_: &mut ClickEvent| {
            let line = draft.get();
            lines.update(move |lines| lines.push(line));
            draft.set(String::new());
            list.scroll_to(0.0, f32::INFINITY); // The new line is already there.
            field.focus();
        }
    };
    let help = |event: &mut ClickEvent| {
        let url = "https://example.com/help".to_string();
        event.meta.viewport().open(OpenTarget::Url(url));
    };
    let close = |event: &mut ClickEvent| {
        event.meta.viewport().window_command(WindowCommand::RequestClose);
    };
    let shown = lines.get();
    let rows = shown.iter().enumerate().map(|(index, line)| rsx! { <Text key={index}>{line.clone()}</Text> });
    rsx! {
        <Element style={{ layout: Layout::flow().column(), gap: Length::px(8.0) }}>
            <Element node_ref={list} style={{
                height: Length::px(200.0),
                layout: Layout::flow().column(),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                {rows.collect::<Vec<_>>()}
            </Element>
            <TextField label="New line" node_ref={field} binding={draft.binding()} />
            <Button on_click={add}>Add</Button>
            <Button on_click={help}>Help</Button>
            <Button on_click={close}>Close</Button>
        </Element>
    }
}
```

## Layout

The layout is set on the parent and arranges its children. **The default is `Inline`, not block**: children stand side by side like words. Set a layout on every element that has more than text in it.

| Want | Use |
| --- | --- |
| A stack from top to bottom | `Layout::flow().column()` |
| Chips or cards that go on in the next line | `Layout::flow().row().wrap()` |
| Children that share the room, or text beside an icon or a button | `Layout::flex().row()` |
| A header, content that scrolls and a footer | `Layout::flex().column()` with a height, and `flex: flex().grow(1.0).basis(Length::Zero)` on the content |
| Columns | `Grid` of `rfgui-components` |
| Something on top of the rest | `position: Position::absolute()`, or `Dialog` and `Tooltip` of `rfgui-components` |

What differs from CSS:

- `flow` never makes a child smaller, so a long text pushes its neighbors out. `flex` does, but never wraps. There is no `flex-wrap`.
- In a flex row, a child without a width is as wide as its content, and does not get smaller than that. With a `min_width` it can: when the room is short, it shrinks down to that before the others shrink. For children of equal width, use `flex: flex().grow(1.0).basis(Length::Zero)`.
- There is no margin. Use `gap` and `padding` on the parent.
- Padding and border are inside `width` and `height`.
- `gap`, padding and border widths take no percentages.
- A height in percent needs a parent with a height. The root needs `width` and `height` of 100 percent to fill the window.
- `Text` has no size, padding or background. Put it into an `Element` for those.
- To scroll, an element needs `scroll_direction: ScrollDirection::Vertical` and a height, or a place in a flex column that has one.

```rust
use rfgui::style::{Layout, Length, Padding, ScrollDirection, flex};
use rfgui::ui::{RsxNode, component, rsx};
use rfgui::view::{Element, Text};

/// The header and the footer keep their height. The content gets the rest and
/// scrolls.
#[component]
fn Page(title: &str, children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: Layout::flex().column(),
        }}>
            <Element style={{ padding: Padding::uniform(Length::px(12.0)) }}>
                <Text>{title}</Text>
            </Element>
            <Element style={{
                width: Length::percent(100.0),
                flex: flex().grow(1.0).basis(Length::Zero),
                layout: Layout::flow().column(),
                gap: Length::px(8.0),
                padding: Padding::uniform(Length::px(12.0)),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                {children}
            </Element>
            <Element style={{ padding: Padding::uniform(Length::px(12.0)) }}>
                <Text>Ready</Text>
            </Element>
        </Element>
    }
}
```

## Slow work and files

Components and handlers run on the thread that draws. Reading a large file there freezes the window. State cannot go to another thread, so send the result back with `ui_channel`:

```rust
use rfgui::platform::FileDialog;
use rfgui::ui::{ClickEvent, RsxNode, component, rsx, ui_channel, use_state};
use rfgui::view::{Element, Text};
use rfgui_components::Button;

/// Slow work in a function of its own can be tested without the UI.
fn count_lines(path: &std::path::Path) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    Ok(text.lines().count())
}

#[component]
fn LineCounter() -> RsxNode {
    let counted = use_state(|| None::<Result<usize, String>>);
    let open = {
        let counted = counted.clone();
        move |event: &mut ClickEvent| {
            let counted = counted.clone();
            let dialog = FileDialog::open().filter("Text", ["txt", "csv"]);
            event.meta.viewport().show_file_dialog(dialog, move |files| {
                // No files if the user cancelled, and no path in a browser.
                let Some(path) = files.first().and_then(|file| file.path()) else {
                    return;
                };
                let path = path.to_owned();
                let sender = ui_channel(move |result| counted.set(Some(result)));
                std::thread::spawn(move || sender.send(count_lines(&path)));
            });
        }
    };
    let shown = match counted.get() {
        None => "No file yet".to_string(),
        Some(Ok(lines)) => format!("{lines} lines"),
        Some(Err(error)) => format!("Could not read it: {error}"),
    };
    rsx! {
        <Element>
            <Button on_click={open}>"Open…"</Button>
            <Text>{shown}</Text>
        </Element>
    }
}
```

- Call `ui_channel` in a handler, in the answer of a file dialog, in a timer or in `App`, but not while rendering. The sender may go to any thread or async task.
- Browsers have no paths and no `std::thread::spawn`. `FileHandle::read` gets the content everywhere, without blocking.

## Test without a window

A `Viewport` without a window builds the tree, lays it out and handles events. That needs no GPU and works in `cargo test`. `semantic_tree` lists what a screen reader would find, with names, values, states and places. `references/testing.md` has a complete test with helpers for pressing, typing and choosing.

**Look at what you made.** `picture` draws the app into an image, still without a window. Save it from a test and open the file:

```rust,ignore
view.advance(Duration::from_secs(1)); // Let what fades in arrive.
std::fs::write("/path/to/after-add.png", view.picture()?.to_png())?;
```

It needs a GPU or a software one. Where there is none, say that nobody has looked at the result yet.

## When something looks wrong

| Problem | Likely cause |
| --- | --- |
| Things stand side by side | The parent has no layout, so it is `Inline`. Use `Layout::flow().column()` |
| Nothing scrolls | The scroller has no height and grows with its content |
| A child ignores its height in percent | The parent has no height |
| A row runs out of its container | It is `flow`. Use `flex` if something has to give way, or `wrap()` |
| `text_align` does nothing | The container is `Inline`. Give it a flow or flex layout |
| Something on top, also when transparent, takes the clicks | Give it the style `ignore_pointer: true` |
| A `backdrop` shows nothing | The background is opaque, or an ancestor has a `transform` or an `opacity`. Put those on the element itself |
| A hover color does not show | A gradient covers it, or the element is a `TextArea` |
| A child is cut off, for example one with a transform | An element around it clips it. Give that `overflow: Overflow::Visible`, or leave room in it |
| State disappears | The `key` changed, the component left the tree, or it is in another element now. To take the state along, give it a `GlobalKey`, as in `key={GlobalKey::from("player")}`. Rows of a `VirtualList` lose theirs when they scroll out of view |
| State moves to another row | The `key` is the index |
| A panic about a missing global state or context | Nothing above has set it |
| An image is empty | The path is relative to the working directory. Set `RunConfig::assets`. RFGUI does not download images |
| It is slow | Build with `--release` before judging. Use `VirtualList` or `Table` for more than a few hundred rows |

## Before you are done

1. `cargo check` and `cargo clippy` are clean.
2. A test without a window covers what you added, and you have looked at a picture of it.
3. Every list has keys, and every icon button an `accessible_name`.
4. Colors come from `use_theme`, so that light and dark both work.
