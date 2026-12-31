# F9 Semantic tree and accessibility

The [focus system](FOCUS.md) decides who can receive input. The semantic tree tells the host what the user can read and operate. The platform adapters are in `lib/rfgui-platform`, and the core has no new dependencies.

## F9.1 Declaring semantics

```rust
use rfgui::ui::{AriaRole, ClickEvent, KeyboardActivation, Semantics, rsx};
use rfgui::view::{Element, TextArea};

let form = rsx! {
    <Element semantics={Semantics::new(AriaRole::Group).label("Personal details")}>
        <TextArea multiline={false} semantics={Semantics::new(AriaRole::TextBox)
            .label("Name").description("Enter your name as shown on your ID")}/>
        <Element focusable keyboard_activation={KeyboardActivation::Button}
            semantics={Semantics::new(AriaRole::Button).label("Save")}
            on_click={|event: &mut ClickEvent| println!("{:?}", event.meta.source())}>
            "Save"
        </Element>
    </Element>
};
```

- `Element`, `Text`, `TextArea`, `Image` and `Svg` all accept `semantics`. A name you set explicitly takes priority. A custom host element can implement `ElementTrait::default_role`, `semantic_text` and `supports_activation`. An event callback can look up the role with `event.meta.target().role()`.
- Nodes that are only for layout are flattened. Images without semantics are left out by default. To give one alternative text, use `Semantics::new(AriaRole::Image).label("…")`. Use `AriaRole::Presentation` for decorative glyphs. A focusable node still keeps its place in the semantic tree.
- Controls such as buttons, checkboxes and tree rows merge the static text of their descendants. Give icon buttons an explicit `accessible_name`. A plain TextArea can fall back to its placeholder for a name, but a fixed name is better. The content of the field is exposed separately as its value.
- `checked`, `selected` and `expanded` distinguish between not set and false. Menus use `active_descendant` for the previewed item, while keyboard focus stays on the trigger.

### F11 Virtual collections

- The container gives the total number of items with `Semantics::collection(count)`. Each row passes its zero-based data index with `Semantics::item(index, count)`. In the semantic snapshot, `position_in_set` and `level` start at 1, and `set_size` includes items that are not mounted. A tree row reports its position under its parent, the number of siblings and its depth.
- The Web sets the position and the total on each item. AccessKit uses zero-based positions and levels, and puts the size of the set on the container. The native container of a virtual tree reports the number of rows currently expanded.
- Lists and virtual trees keep focus on the scroll container. When the active row unmounts, its semantic ID is no longer referenced. Navigating again mounts the target first, then points to the new ID.
- Code that initializes the struct with a literal must add the new fields, or use `..Semantics::new(role)`.

## F9.2 Identity and tree structure

The platform receives the semantic tree after each frame. For other uses, call `viewport.semantic_tree()` after layout to get a snapshot that owns its data. Walk it in order from `roots()` and each node's `children`, and use `get(&id)` to get a node. `nodes()` lists all of them at once. A Popup under another root may be listed before its owner.

- A `SemanticId` includes the ownership of the arena, the generation of the node and the generation of the role. The ID stays the same when a node's name, value, focus or order changes. When the role changes, old actions become invalid, even if the role later changes back. Use `by_node_id` to look up local nodes only within the current Viewport.
- Disabled controls can still be read. Inert content, inactive resource branches, hidden backfaces and the background of a Modal are excluded. A Popup under another root is attached to the topmost Modal. While the window is suspended, the active focus is not exposed.
- Bounds use the logical pixel coordinates of the event system and include the scroll offsets of ancestors. A node scrolled out of view stays in the tree. The exact visible outline after rotation, perspective and clipping is not part of this coordinate contract.

## F9.3 Actions and editors

The platform puts an action listed in the snapshot into an `AccessibilityRequest`, and the Viewport carries it out. You can also call `viewport.dispatch_semantic_action(&node.id, action)` directly. The engine checks eligibility again against the current state. It rejects targets that belong to another window, have been removed, have had their role replaced or are no longer available.

| Action | Behavior |
| --- | --- |
| Focus | Uses the F8 focus transaction. Focus notifications carry `EventSource::Accessibility`. |
| Activate | Bubbles like a Click, with Accessibility as the event source. There is no physical key, pointer button or click count. |
| Expand, Collapse | Clicks an element that sets `expanded`, as Activate does. Only the one that changes the state is available, so a click has to change `expanded`. |
| Increment, Decrement | Calls the control's `on_adjust`. Slider uses its keyboard step, and NumberField uses its existing step and range. |

The value of a TextArea is its committed text. Selection endpoints are counted in Unicode scalars and keep the direction of anchor and focus. Call `set_semantic_selection(&node, anchor, focus)` on the active editor to set the range. The call is rejected during composition, while the keyboard is captured, if the content has changed or if an index is out of bounds. The platform does not get the layout nodes inside the text editor.

## F9.4 Snapshots and changes

The host keeps the previous snapshot, and uses `SemanticTree::default()` the first time. `current.changes_since(&previous)` returns the nodes that were added or changed, the IDs that were removed, the order of the roots and the change of focus. A changed parent carries the full order of its children. In the focus field, None means no change and Some(None) means focus was cleared. Replace the previous snapshot only after you have applied the whole batch of changes.

Building the tree and moving focus do not produce a semantic snapshot by themselves. Use `UiWorkProfile::semantic_observations` to check how many nodes were visited. Once observation is on, every sample reads the whole tree, and only the changes are sent to the platform. For large data sets or deep trees, measure the cost of sampling separately.

## F9.5 Native and Web

The core talks to the system through [`Platform::accessibility()`](../../platform/PLATFORM.md#accessibility). Before each frame starts, it carries out the actions the system asked for. Afterwards, it gives the semantic tree to a platform that is listening.

The `accessibility` feature of `rfgui-platform` turns on AccessKit in native windows. Each window has its own ID mapping, event queue and previous snapshot. The tree is projected only after the operating system asks for it. A platform callback only queues a request and wakes its window. The UI thread handles the request in the next redraw. The mapping is cleared when accessibility is turned off. AccessKit describes text positions with logical lines and character indices within a line, so line breaks, an empty last line and multi-byte text all have to be kept. Per-character geometry for soft wraps is not provided yet.

The Web runner lets you add `data-rfgui-semantics` to the existing Canvas. It then builds a parallel DOM tree, and the Canvas stays the only Tab stop on the page. focusin and click events in the DOM are passed on to the engine. While an editor has the focus, the focus of the page is in the [field that takes the text](../../platform/PLATFORM.md), whose `aria-activedescendant` names the same node as that of the Canvas. The mirror does not offer the text range operations of a native HTML editor. While it is on, field values appear in the DOM, so do not treat it as password masking.

```html
<canvas id="app-canvas" tabindex="0" data-rfgui-semantics></canvas>
```

## F9.6 Acceptance

```sh
cargo test --locked -p rfgui --lib viewport::semantics -- --test-threads=1
cargo test --locked -p rfgui-components --test semantics -- --test-threads=1
cargo test --locked -p rfgui-platform --features accessibility
cargo run --locked -p examples --features accessibility --example focus_navigation
# Linux
cargo run --locked -p examples --features accessibility,renderer-perf --example multi_window -- --verify-routing
cargo test --locked --release -p rfgui --lib semantic_tree_scale -- --ignored --nocapture --test-threads=1
```

Follow the WASM build steps in [F3](FOCUS.md#f3-keyboard-navigation), then run `node scripts/test-browser-focus.mjs`. The script checks the accessibility tree computed by Chrome, Chinese and Japanese values before and after a Modal, disabled state, value updates, activation from the DOM and the return of focus.

For results on a real machine with two visible windows, a physical keyboard and a system input method, see [F8 acceptance by item](FOCUS.md#acceptance-by-item). Separately, use VoiceOver, NVDA or Orca to verify names, focus announcements, selection, value adjustment, Modal isolation and operation after a window closes on each platform. The AccessKit consumer tests verify data and actions, and so does the Chrome automation. Neither covers actual speech output.

### Automated acceptance record

- The lib and bin tests of the workspace had 1,799 passed and 109 marked ignored. In addition, 21 component and focus integration tests, 4 AccessKit consumer and adapter tests and 26 Metal tests on Apple M5 were run, and all passed. Compilation checks of the workspace with all-features and all-targets, and of the WASM examples, also passed.
- Chrome 152 completed 38 operation steps, 9 composition checks and 8 accessibility tree stages. The two-window `--verify-routing` run passed its four stages. It verifies the routing of injected events and the operation of the remaining window after one closes. It does not verify what is presented on screen.

### Cost of snapshots and changes

`semantic_tree_scale` was run three times in release on Apple M5. Each run moves focus 50 times at each size, and the table shows the median of the p50 and p95 of the runs. The nodes are all on one level, named and focusable. Only `semantic_tree()` and `changes_since()` are timed, not the focus move, platform conversion or painting.

| Nodes | p50 | p95 | Changed nodes each time |
| ---: | ---: | ---: | ---: |
| 100 | 8.29 µs | 10.17 µs | 2 |
| 1,000 | 71.04 µs | 72.63 µs | 2 |
| 10,000 | 1.020 ms | 1.113 ms | 2 |

Only the old and new focus nodes change each time. No nodes are removed and no roots are reordered. When nothing changes, the set of changes is empty. These numbers show the cost of taking a full sample and then computing the changes. Deep trees and long text need their own measurements.

### Compatibility

RSX can leave out the new properties. Code that uses Rust struct literals to build host props, `InteractionProperties`, `UiWorkProfile`, or the props of Button, IconButton, ToggleButton or Select has to add the new fields. Downstream code that matches `AriaRole` exhaustively has to handle the new roles.
