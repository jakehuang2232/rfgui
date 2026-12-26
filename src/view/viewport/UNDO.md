# Undo and redo

An `UndoManager` keeps the changes that were made. Each step is one or more `UndoCommand`s. A command knows how to undo and redo itself, and the engine only takes care of order, keys and cleanup. Finding the history of a node and running it is in [viewport/undo.rs](undo.rs).

Two types share one history, and each can do different things:

| | [`UndoManager`](../../ui/undo.rs) | [`UndoHistory`](../../ui/undo/history.rs) |
|---|---|---|
| For | Components and the app | The engine. Not public |
| What it can do | Record, ask for undo or redo, query, clear | Run commands, remember nodes, merge steps, drop the commands of removed nodes |
| How to get it | `use_context::<UndoManager>()` | Looked up outward along the event path |

The `<UndoManager>` tag puts the first in a `Provider` and the second in a `Scope`. With only `<Provider::<UndoManager>>`, the engine cannot find it and the keys do not work.

## Use in an app

```rust
let undo = use_undo_manager();
rsx! {
    <UndoManager manager={undo.clone()}>
        <Canvas/>
    </UndoManager>
}

// Change the data first, then record it. Recording does not run the command.
undo.push(MoveItem { from, to });
undo.register("Move item", move || put(from), move || put(to));
```

- `<UndoManager>` only marks an area and adds no node. Without a `manager`, the tag makes its own and keeps it until it is unmounted. Components inside get it with `use_context::<UndoManager>()`. Event handlers use the one they got during render.
- An app that holds its own calls `UndoManager::new()` once, when it is created. `with_limit(n)` changes the maximum number of steps, which is 100 by default.
- Commands recorded during one event are one step. Outside an event each command is its own step. To make them one step, wrap them in `batch_state_updates`.
- `undo()` and `redo()` run after the event ends, like the operations of a `NodeRef`.
- `node_ref.undo()` and `node_ref.redo()` do the same as pressing the keys with the focus on that node: they use the nearest manager around it, and without one they only undo the node's own changes.
- While a step is undone or redone, recording to the same manager is ignored, so recording in `on_change` does not add it twice.
- A component that reads `can_undo()`, `can_redo()`, `undo_name()` or `redo_name()` during render renders again when the value changes. If the value stays the same it does not, so recording many times in a row does not render each time.

For an example, see the [Undo & Redo page](../../../examples/bin/01_window/pages/undo/mod.rs) of 01_window.

## Use in a custom element

Record right after the element changed itself, and before it notifies anyone of the change:

```rust
control.push_undo(self_key, Edit { range, removed, inserted });
```

The command goes to the nearest manager. When there is none around it, the node has one of its own. When the command runs, it gets the element with `cx.with_element::<T, _>(…)`.

| Return value | Meaning |
|---|---|
| `Done` | It is done |
| `Blocked` | It cannot run now, for example because the element is read-only. The whole step stays, and the part that was already undone is restored |
| `Stale` | What it wants to change is gone. This command and the others of the same node are dropped |

`can_merge` and `merge` turn consecutive changes into one step. When a step has several commands, they only merge if all of them agree. Nothing merges right after an undo or redo.

## TextArea

Every edit of the user is recorded, and can be undone with or without an `<UndoManager>` around it. All edits go through `replace_chars` in [text_area/undo.rs](../base_component/text_area/undo.rs). A new way of editing must go through it too, and call `finish_edit` at the end of the event.

- Typing, deleting backward and deleting forward each merge into one step while they go on. A pause of more than one second, moving the caret, a line break, pasting, cutting or replacing a selection starts a new step.
- Text in an ongoing composition is not recorded until it is confirmed. The field cannot be undone during a composition.
- Undo and redo restore the caret and the selection, and move the focus to the field.
- `TextChangeEvent::cause` tells an edit, an undo and a redo apart.
- A read-only or disabled field returns `Blocked`, and the step stays.
- When the app changes the content from outside, this is not recorded and does not clear the history. Before an undo, the latest value of `binding` is read first, so text that a command of the app has just restored does not have to wait for the next frame. If the text at the original position is different by then, or the result does not fit `max_length` or `multiline`, the steps of that field are dropped.

## Keys

The defaults come from the [`DefaultShortcut`](SHORTCUTS.md) of the Platform: Cmd+Z and Cmd+Shift+Z on a Mac keyboard, and Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y elsewhere. Each viewport can have its own setting, which applies to every manager in it and every node without one:

```rust
// App::on_ready
ctx.viewport.set_undo_keys(UndoKeys {
    undo: vec![Shortcut::primary(Key::KeyU).repeatable()],
    redo: vec![Shortcut::primary(Key::KeyU).with_shift().repeatable()],
});
```

An empty list turns that key off. Without `repeatable()`, holding the key runs it only once. The default keys repeat.

The search goes outward from the keyboard target, and whichever is nearer, a shortcut or a manager, comes first. On the same element, `shortcuts` wins. When the manager has no steps, the key is left to the [shortcuts](SHORTCUTS.md) further out.

Without a focus, the search starts at the outermost element. If the whole app shares one history, put the tag around everything. If areas undo separately, each area must be able to take focus. Letter keys in `UndoKeys` are matched by the letter the keyboard layout produces. The position is only used when nothing but the physical key is known.

## Removing nodes

A command only holds the generational key of its node, so removing nodes does not touch any history. The histories are swept once after the update, at a cost that depends only on the number of steps. A change in the number of outermost elements rebuilds the whole tree. The nodes are then new, and the steps that elements recorded themselves are gone. An app that needs undo across rebuilds should change its data with commands of its own.

## Provider and Scope

| | [`Provider<T>`](../../ui/provider.rs) | [`Scope<T>`](../../ui/scope.rs) |
|---|---|---|
| For | Components | The engine and custom elements |
| How to read it | `use_context::<T>()` | `ViewportControl::scope::<T>(node)` |
| Where the value stays | Only during render | On the outermost elements inside it |

Neither adds a node, and neither sees the value of the other. The engine does not know the types that are put in. If a new feature needs different abilities on the two sides, use two types as `UndoManager` does, and return `provide_context_node(for_components, scope_node(for_engine, children))` from your own component.
