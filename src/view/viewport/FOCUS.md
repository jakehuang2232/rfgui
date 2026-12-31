# RFGUI focus and keyboard interaction

The baseline is commit `7d19a363`. F0 and F1 pin down the existing behavior and bring focus management together. F2 sets the interaction rules for nodes. F3 adds keyboard navigation. F4 separates window activation, focus and the composition session. F5 adds focus indicators and scrolling. F6 adds the input scope of a modal. F7 builds keyboard activation, number input, menus and group navigation into the components. F8 verifies navigation performance, the extension interfaces, platform input and rendering separately. The engine does not depend on any platform package, and the RSX macro keeps its general props and trait interfaces.

## F0 Existing contract

- Each viewport has its own UI runtime and focus. A key goes to the valid keyboard capture, then to the focus, then to the first root. With no node at all, the event is reported as not delivered.
- Focus and Blur bubble through the ancestors. When focus moves from A to B, A gets Blur first, with B as the related target, and then B gets Focus, with A as the related target. Setting the same focus again sends no events.
- During dispatch, a focus change made through ViewportControl must show in DispatchScene at once. Event commands are applied after bubbling ends and the arena has been given back.
- When the same component is rebuilt, the new instance gets Focus. When a component is removed, no Blur goes to the dead node. Its captures must be released, and IME Disable is sent if needed.
- TextArea keeps its selection, composition, clipboard and Tab indentation behavior. From F4 on, suspending and resuming with the window replaces the full reset on losing focus.

## F1 Focus core

### Ownership and identity

Each viewport has exactly one FocusManager. It manages the focus that has been notified, the pending target and its reason, and keyboard capture. DispatchScene gives a synchronous view of it. TextArea only holds the component state it needs for editing and painting. From F4 on, the focus manager holds the text input session. Pointer Capture is still handled by the pointer input path.

A NodeKey is only valid in the arena that made it, and two arenas can produce identical keys. The older interfaces that take a raw ID only accept local IDs and cannot tell from the value where an ID came from. To keep a target across callbacks, use a NodeRef. Resolving it checks which arena owns it, the slot generation, and the ref the node actually carries. Rebinding an old node must not clear a new binding in another window.

After a rebuild, the original ref is checked first. Without a ref, focus is only restored within the same arena, to a node with an unambiguous non-zero stable ID and the same host type. It is not restored when the node was removed, its type changed or its identity is unclear. Ordinary frames do not scan the whole tree for this.

### Usage and compatibility

Inside a component, create a ref with `use_node_ref()` and bind the same ref to the target on every build. This snippet requests focus from an event.

```rust
let editor = use_node_ref();
let target = editor.clone();
rsx! {
    <Element>
        <TextArea node_ref={editor} />
        <Element on_click={move |_: &mut ClickEvent| target.focus()}>
            "Back to the editor"
        </Element>
    </Element>
}
```

- A host that calls `viewport.request_focus(&editor)` directly is told whether the target was resolved and may take focus. If a callback redirects the focus, read the final result with `focused_node_id()`.
- The existing `set_focused_node_id` still takes a local ID. A direct call sends the notifications before it returns. In an event callback, the commands are handled together after that event has bubbled.
- `NodeRef` and the `EventTarget` of an event both provide `focus`, `blur`, `scroll_to`, `scroll_by`, `scroll_into_view`, `select_all`, `select_range`, `undo` and `redo`. A `NodeRef` also works in timers and mount callbacks. Use refs on the UI thread only. In an event, `event.meta.node(&node_ref)` or `event.meta.node(id)` returns the `EventTarget` of that node, for reading state such as its scroll position.
- Focus and selection are handled when the event ends. Scrolling waits for the next layout, so content added by the same handler already counts. A request through a `NodeRef` that is not mounted yet is kept until after the layout of the next frame, and dropped if the node is still not mounted then.
- A host that decides from a key event whether to produce further input should use `dispatch_platform_key_event_outcome` and `allows_default()`. The existing `dispatch_platform_key_event` returns whether the event was delivered.

### Dispatch order

1. The request is validated in the runtime of the right viewport. An invalid target is rejected, and the current focus is not cleared.
2. Of the requests in one round that have not been notified yet, only the last valid target and its reason are kept. Reading the focus returns this target.
3. A single iterative loop sends Blur. A redirect during it must not dispatch recursively. The related target of Blur is the intended target at the moment it is sent.
4. The pending target is read again, and only the final target gets Focus. The related target is still the node that lost focus. New requests made by a Focus callback wait for the next round. If the switches form a cycle, the loop stops with a diagnostic and keeps the last notified focus.
5. During a full reset, callbacks may not take focus or capture again, so that IME and input stay consistent. The commands of an ordinary event must be synchronized before the event returns, without waiting for the next paint.

### Keyboard outcome

| Field | Meaning |
| --- | --- |
| dispatched | The event was delivered. The existing bool API uses this |
| handled | A handler has taken on the operation |
| default_prevented | The default action is canceled |
| propagation_stopped | The event goes no further. On its own this does not cancel the default action |

For a key that was handled or canceled, `dispatch_app_key` skips the text and clipboard operations that would follow from it. Separate DOM events and platform IME messages still go through their own paths. For canceling native events on the Web, and the browser test of moving in and out of the canvas with the keyboard, see F3.

## F2 Node interaction

`Element`, `Text`, `TextArea`, `Image` and `Svg` share the properties below. The arena takes out these engine properties when it builds the tree and when it updates it incrementally. A custom host can declare its default with `ElementTrait::focusable_by_default`.

| Property | Rule |
| --- | --- |
| `focusable` | A TextArea can take focus by default, including a read-only one. Ordinary containers and decorative nodes cannot. An explicit false wins over tab_index. |
| `tab_index` | Any integer makes the node focusable. A negative value only allows direct focus. Zero and positive values take part in sequential navigation. When it is not set, a focusable node counts as zero. |
| `disabled` | Disables the control and its content. A child cannot undo the disabled state of an ancestor. |
| `inert` | Stops interaction in the whole subtree and leaves its layout as it is. NodeState reports it separately from disabled. |
| `auto_focus` | When nodes that ask for this are first mounted, the first eligible target in root and child order is chosen. This happens once per viewport. It does not take focus after a key press, a pointer press or an explicit focus request. |

```rust
rsx! {
    <Element>
        <TextArea auto_focus multiline={false} />
        <Element focusable disabled={saving} on_click={save}>"Save"</Element>
        <Element tab_index={-1}>"Details"</Element>
    </Element>
}
```

- A click is dispatched to the node that was hit. By default it focuses the nearest eligible ancestor, and clears the focus when there is none. An explicit focus request, `suppress_focus_change()` and `prevent_default()` take precedence. A click on a disabled area does not go through to controls behind it, and does not clear the existing focus.
- Read the effective state with `viewport.node_state(id)` or `event.meta.target().state()`. `visible` means that the node is part of the current logical tree and is not removed by back-face culling. Resource slots that are not active are left out of interaction. Nodes outside the scrolled area can still take focus. Working this out only walks the ancestors.
- A node that stays in the tree but may no longer have focus gets one Blur. When a subtree stops interacting, its invalid captures and pending clicks are canceled too. Focus does not come back by itself when the node becomes eligible again.
- When migrating, an ordinary container that used to be focused directly needs `focusable` or `tab_index={-1}`. Tests that write ElementDescriptor struct literals need `interaction: Default::default()`. The engine reserves the property names of the new fields.
- `NodeState::tab_stop()` tells whether a node takes part in sequential navigation.

## F3 Keyboard navigation

After Tab is pressed, the event first goes to the current keyboard target, and the event commands are handled. The viewport only runs the default navigation if no component canceled or handled the event, set the focus, or holds the keyboard capture. `stop_propagation()` on its own still allows the default action. Shift+Tab goes in reverse. Releasing the key, an ongoing composition, and combinations with Ctrl, Meta or Alt do not navigate. Each keydown, repeats included, moves at most one step.

- Positive tab_index values come first, from small to large. The rest follow the logical order of the roots and their children. Equal positive values keep tree order. A node with a negative value can be the starting point after a click, but never a destination of Tab.
- The index is built on first use, and rebuilt only after the structure, the root order, focus eligibility or an index value changed. Background color, hover, scrolling and ordinary focus changes keep the existing order. The effective state of a candidate is checked again at the moment of navigation.
- `focus_next()` and `focus_previous()` use the same navigation strategy. Install your own with `set_focus_navigator`, and choose from the candidates in the current window with `FocusNavigationContext::stops()`. The viewport validates what it returns. `TreeOrderNavigator` restores the default strategy.
- Native uses `FocusBoundary::Wrap` by default. An embedding host can set `FocusBoundary::Release`, which hands control back at the boundary through an unhandled outcome. The web runner uses Release, and dispatches Tab once through a DOM capture listener on the canvas, before winit cancels the default behavior. At the boundary, the browser moves to the DOM element before or after the canvas.
- A text field accepts `tab_behavior={TabBehavior::Navigate}` or `tab_behavior={TabBehavior::Indent}`. Single-line fields navigate by default, and read-only fields always navigate. In a multi-line field, by default, Tab inserts four spaces, and Shift+Tab removes one level of indentation from the line of the caret or from each line in the selection. Escape followed by Tab or Shift+Tab leaves the editor.

### Verification

```sh
cargo test --locked -p rfgui --lib viewport::navigation
cargo test --locked -p rfgui-components --test focus_navigation
cargo run --locked -p examples --example focus_navigation
```

The Chrome check needs a Node.js that supports WebSocket, the wasm-bindgen CLI in the version from Cargo.lock, and a working WebGPU environment. Set CHROME_BIN to choose the browser. The test starts headless Chrome with a temporary profile and loads the real web runner over a loopback address. It checks the page buttons, the canvas, two editable fields, a disabled field and leaving in reverse, and writes the result to target/browser-focus/browser-result.json.

```sh
cargo build --locked -p examples --target wasm32-unknown-unknown --example focus_navigation
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/focus_navigation.wasm --target web --out-dir target/browser-focus --out-name rfgui
node scripts/test-browser-focus.mjs
```

## F4 Windows and IME

### Host contract

| Query | Window A is active | After switching to window B | Back in A, with the field still valid |
| --- | --- | --- | --- |
| `has_host_focus()` | true | false | true |
| `logical_focus_node_id()` | The editor in A | The editor in A | The editor in A |
| `focused_node_id()` | The editor in A | None | The editor in A |
| Keyboard and pointer capture | Depends on the events | All released | Not restored by itself |

- A new viewport accepts input by default. A runner sets it from the actual focus of the window after creating it. A host that uses App only needs to call `dispatch_app_event(&AppEvent::HostFocus(active))`. The state is updated before the App callback. Other hosts call `set_host_focus(bool)` directly. Repeating a value does not notify the nodes again.
- Suspending releases keys, modifiers, hover, drags, captures and composition. The focus change uses the added `FocusReason::WindowDeactivation`. The enum is non-exhaustive, so a match on it needs a wildcard arm. A window in the background rejects focus requests and input. Resuming validates the target again and notifies it with `WindowActivation`. Focus is not restored if the target is disabled, inert, removed or of unclear identity. The first auto_focus waits until the window is active.
- When suspended, a TextArea keeps its selection, cancels a composition the platform has not confirmed yet, and stops the caret from blinking. Suspending and resuming skip the editor's on_blur and on_focus, so that no form is submitted and nothing is selected again. Ordinary moves between fields keep the original meaning of Blur. Call `clear_input_state()` to drop the remembered target. A browser confirms the text of a composition when the page goes elsewhere, before the window is suspended. On the Web, leaving the canvas with Tab clears the field focus first, and coming back starts from the end that matches the navigation direction.

### Input paths

Keyboard capture and the fallback to the root only apply to keys. Text, clipboard and IME input goes to the active target, as long as it may still have focus. Each viewport has its own composition state. TextArea inserts the content once, on ImeCommit. The TextInput that follows is only for observing. If a callback changes the focus, the following events are not forwarded to the new target.

A host that can tell when a composition starts gets a TextInputSession from `begin_ime_session()`, then calls `dispatch_ime_preedit_for_session` for updates and `finish_ime_session` at the end. An empty result means canceled. The session is only valid for its own window, node and composition. It becomes invalid when the focus changes, the node is rebuilt, the window is deactivated, or the session has been finished.

Native winit events carry no composition identifier. The shared adapter uses `dispatch_app_ime_preedit` and `dispatch_app_ime_commit`, which determine the owner before the App callback. An empty preedit keeps the owner, so the commit that follows it is allowed. After an interruption, the next commit of unknown origin is skipped, and a new non-empty preedit can start the next composition. If an old commit only arrives after the next composition has started, winit messages alone cannot tell them apart. A platform that can keep the session should use the session interface above.

Query the position for the candidate window with `focused_ime_cursor_rect()`. The engine uses the node and the scroll offsets of its ancestors directly, and synchronizes the position in logical pixels at the end of frame processing. It is not sent again when both the position and the DPR are the same. A component can implement `EventTarget::ime_cursor_rect_in` to read the layout of its children.

### Verification

```sh
cargo test --locked -p rfgui --lib viewport::host_focus_tests -- --test-threads=1
cargo test --locked -p examples --test caret_blink_tests --test scroll_coordinate_tests -- --ignored --test-threads=1
# Linux
cargo run --locked -p examples --example multi_window --features renderer-perf -- --verify-routing
```

The Chrome commands from F3 also verify an interrupted DOM composition, an outdated commit, a single insertion after resuming, and navigation in both directions. The native two-window test injects Focused and mouse events. The Metal tests render offscreen. The physical keyboard, the system candidate window and input methods are still part of the F8 acceptance.

## F5 Focus indicators and automatic scrolling

### Queries and input modality

An event handler uses `event.meta.target().state()` or `event.meta.current_target().state()`, and a host uses `viewport.node_state(key)`. Both are computed from the active target. While the window is suspended, the logical target that is kept does not show focus.

| NodeState field | Condition |
| --- | --- |
| `focused` | The node has the active keyboard focus |
| `focus_visible` | The node has the active focus, and either the keyboard is in use or the node is a text input component |
| `focus_within` | The focus is on the node or inside its logical subtree, including containers in between that are not stops |

Each viewport tracks its own `input_modality()`. It starts as `InputModality::Unspecified`. A valid pointer press switches it to Pointer. Keyboard navigation, or a key press outside a composition, switches it to Keyboard. Moving the mouse, pressing only a modifier and releasing a key keep the current modality. So do programmatic requests, redirects from callbacks, and suspending or resuming the window. A change of modality on the same node can update the focus ring without sending Focus or Blur again.

### Focus ring

```rust
use rfgui::{style::Color, ui::{FocusRing, rsx}, view::{Element, TextArea}};

let group = FocusRing::new(Color::rgb(82, 130, 171), 1);
let field = FocusRing::new(Color::rgb(37, 99, 235), 2);
let form = rsx! {
    <Element focus_within_ring={group}>
        <TextArea focus_ring={field} />
    </Element>
};
```

- `focus_ring` defaults to a blue ring of 2 logical pixels. `focus_within_ring` is off by default. When both apply, the ring of the node itself wins. A component with its own indicator can turn off the default ring with `FocusRing::NONE`, which does not affect state queries.
- The ring of an ordinary component is drawn on the inside. The ring of a text input component is drawn on the outside, which leaves room for the text, the selection, the caret and the IME underline. Declare a custom text input component with `ElementTrait::is_text_input_host()`. An outside ring is clipped by the ancestors, so leave room for its width when you design a form.
- The ring does not change layout, the hit area or the scroll range. A text editor shows it even when it got focus from the mouse. The two added host properties work on the built-in tags. Callers that build props with struct literals need to add these two fields or use the defaults.
- After focus has moved, the old and new rings are compared along the ancestors of the final target. Only nodes whose ring changed are marked for repainting. Shared ancestors and side branches stay as they are. The ring uses the paint properties of its node, is drawn after the children, and takes part in ordinary recording, caching and compositing.

### Scrolling and acceptance

When the keyboard or the program moves the focus, the final target is revealed one scroll area at a time, starting from the innermost. Each level uses the distance actually scrolled to work out the coordinates for the next. A target that extends past both ends of a scroll area keeps the reading position. Focus gained before the first layout waits for a valid size. Focus gained from the pointer, and resuming the window, do not scroll the whole component. Ordinary repaints do not scroll the user back to the focus. Text input also keeps its own mechanism for following the caret.

The original plan included a comparison with Legacy. This version removed Legacy in `129e9822`, and `0823780f` records RetainedAuto as the only renderer. The offscreen acceptance at DPR 1 and 2 uses the pixels actually painted. It compares a new viewport with one that has already painted, and checks the area that differs before and after a switch, clipping by ancestors, and the surface acquisition and submission counts of 20 idle repaints in a row at each DPR. The component level also verifies the paint invalidation flags. Acceptance with real windows is left to F8.

```sh
cargo test --locked -p rfgui --lib viewport::focus_visual_tests -- --test-threads=1
cargo test --locked -p examples --test focus_visual_tests -- --ignored --test-threads=1
cargo test --locked -p rfgui --lib native_text_area_ime_event_lifecycle_stays_retained -- --ignored --test-threads=1
```

## F6 Modal focus scope

### Declaration and ownership

Mark the dialog container with `modal`. Ordinary menus, tooltips and overlays clipped to the viewport behave as before. Only a popup in another subtree or under another root needs `scope_owner`, pointing at the `node_ref` of the dialog container in the same viewport. For example, create two root nodes in the render of a component:

```rust
use rfgui::ui::{RsxNode, rsx, use_node_ref};
use rfgui::view::{Element, TextArea};

let dialog = use_node_ref();
let roots = RsxNode::fragment(vec![
    rsx! {
        <Element modal node_ref={dialog.clone()}>
            <TextArea auto_focus multiline={false} />
        </Element>
    },
    rsx! {
        <Element scope_owner={dialog.clone()}>
            <Element focusable />
        </Element>
    },
]);
```

- `viewport.active_modal_node_id()` returns the topmost dialog. Mounted dialogs stack in the order they became active, and the one opened last gets the input. To close a dialog, remove its container or set `modal` to false. A dialog that is disabled as a whole for a while still blocks the background.
- The owner of a popup must be the topmost dialog. A popup gets no input when its owner cannot be found, or its ref points to an ordinary node or into another window. Remove the popup together with the dialog when closing. Only roots in the same window can be connected this way.
- `modal` and `scope_owner` are input properties of Element. The application decides on layout, paint order, the backdrop and how the dialog closes. The hit priority of `PopupStack` grants no right to input. Code that uses `InteractionProperties` struct literals needs to add the fields or use the defaults. Because the type holds a NodeRef, it is now Clone, and callers that relied on Copy need to borrow or clone it.

### Focus lifecycle

1. Opening remembers the previous target, and releases old captures, unfinished clicks and drags. The focus goes to a valid `auto_focus` in the scope, then to the first Tab stop, then to the dialog itself if it is focusable.
2. Tab and Shift+Tab cycle within the topmost scope, including its popups under other roots. An empty dialog still holds Tab, even on the Web, which normally uses Release. An interactive empty dialog receives keys such as Escape on its container. Text and clipboard input still need a field with valid focus.
3. For nodes in the background, `NodeState::inert` is true. Programmatic focus, redirects from callbacks, custom navigation and captures are all checked against the scope. Node events bubble along the input path and stop at the dialog. The input parent of a popup under another root is the dialog, and `focus_within` follows this path too. Scrolling only passes along the actual layout ancestors and stops at the boundary of the popup or dialog.
4. Closing validates the previous target again. If it is gone or cannot take focus, the entry rules of the dialog below apply when there is one. Otherwise nothing has focus. If a lower dialog closes first, the next layer takes over its return target. While the window is suspended, only the logical focus is updated, and Focus is dispatched after resuming.
5. [F13 shortcuts](SHORTCUTS.md) are looked up along the input parents, and commands of the background and of the App are blocked while a modal is open. Raw App events at the window level and global pointer observers still belong to the host level. Commands run directly in those callbacks must check the scope themselves.

### Verification

```sh
cargo test --locked -p rfgui --lib viewport::modal_tests -- --test-threads=1
cargo run --locked -p examples --example focus_navigation
```

In the example, focus Email first, then press F2 to open the help. Shift+Tab goes from Back to Done, and Tab returns to Back. After a click on the edge of the canvas outside the dialog, Tab still goes to Done. Escape closes it and returns to Email. The Chrome commands from F3 also check that, after closing, Tab moves on to the DOM button after the canvas.

## F7.1 Shared keyboard activation

An `Element` only has a default activation behavior when it has focus and explicitly declares `keyboard_activation`. Setting the activation policy does not add the node to the Tab order. Ordinary containers, text input and a root without focus keep their existing key handling.

```rust
use rfgui::ui::{ClickEvent, KeyboardActivation, rsx};
use rfgui::view::Element;

let button = rsx! {
    <Element focusable keyboard_activation={KeyboardActivation::Button}
        on_click={|e: &mut ClickEvent| {
            let key = e.activation_key();
            // None for a mouse click, the actual key for keyboard activation.
            println!("{key:?}");
        }}/>
};
```

| KeyboardActivation | Enter and numpad Enter | Space | System key repeat |
| --- | --- | --- | --- |
| Button | Fires on press | Fires on release | Ignored |
| Space | Left to key handlers | Fires on release | Ignored |
| RepeatButton | Fires on press | Fires on press | Fires only within the same press |

- KeyDown or KeyUp bubbles first, and then the default behavior is decided. `prevent_default()`, `mark_handled()` or an explicit focus request prevents the activation. `stop_propagation()` alone still allows it. A host should use `DispatchOutcome::allows_default()` to decide whether to derive text input.
- Each viewport keeps one set of node, key and activation policy at a time. `NodeState::pressed` lasts from the moment a press is accepted until it is released or canceled. A press is canceled by losing focus, suspending the window, switching modals, taking the keyboard capture, a pointer press, Escape, a combination with Ctrl, Alt or Meta, an IME composition, disabling the node, making it inert, rebuilding it, or changing the activation policy. Getting focus back does not restore an earlier press.
- The keyboard Click bubbles along the same node path. Focus requests from its callbacks carry `FocusReason::Keyboard`. Its source is `EventSource::Synthetic`, `click_count` is 0, `pointer.button` is None, and its position is the center of the node. Keyboard activation produces no pointer down or up events and does not update the multi-click count.
- `cargo test --locked -p rfgui --lib viewport::activation -- --test-threads=1` verifies the event order, cancellation, repeats while held, rebuilds and window isolation. After building the example with the steps from F3, run `node scripts/test-browser-focus.mjs`. It confirms that Done closes the dialog when Enter is pressed, and that Back keeps the focus while Space repeats and returns to Email after it is released.

## F7.2 Basic components

| Component | Activation policy | Callbacks and state |
| --- | --- | --- |
| Button, IconButton | Button | Runs `on_click` exactly once. |
| ToggleButton | Button | Uses `on_click`. On its own, the caller provides `selected`. Inside a ToggleButtonGroup, the group updates the selected value and calls `on_change`. |
| Checkbox, Switch | Space | The value only changes when Space is released, and `on_change` is called once with the new value. Enter is left to outer key handlers. |
| Button with `repeat` and `on_click` | RepeatButton | Fires once on press, then once for each system key repeat. Does not fire again on release. |

When disabled, all of these are skipped by Tab and refuse activation. Keyboard activation goes through the component's existing click handling, and keeps the update flow of controlled values, internal component state and groups. For the arrow keys and the single Tab stop of a group, see F7.5.

When a Button is held down with the keyboard, the host decides the repeat rate. The left mouse button uses a separate timer. It fires at once on press, starts to repeat after 400 milliseconds, and then fires every 75 milliseconds. The timer keeps running while the pointer moves over the text or icon, and pauses while it is outside the button. Moving back with the button still held continues. Moving back after releasing it, or the button losing focus, cancels.

### Verification

```sh
cargo test --locked -p rfgui-components --test keyboard_activation --test focus_navigation -- --test-threads=1
cargo test --locked -p rfgui-components --test retained_controls -- --ignored --test-threads=1
```

The first set dispatches keys through a viewport to a real component tree. The second needs a native GPU. It verifies offscreen images and pointer operations: holding, moving out and back in, releasing, switching to the keyboard and the window losing focus. The tests advance the timer themselves and check the number of callbacks and their source.

## F7.3 Number components

- On a Slider, the right and up arrow keys add one step, and the left and down arrow keys remove one. Home and End move to the two ends. PageUp and PageDown move by a tenth of the total number of steps, rounded up. The keyboard and dragging share the ticks of `option_count`, and every value is kept within the limits. Limits given in reverse order are sorted first.
- The editing area of a NumberField is its only Tab stop. The two step buttons can still be used with the pointer and focused directly. The up and down arrow keys in the editing area share the stepping and range checks with the buttons, and update the number and the displayed string together. Left and right arrows, Home, End, selecting with Shift and text editing are still handled by TextArea.
- TextArea has an added `on_key_down`. It is skipped during an IME composition. All other keys go to the callback first, and the built-in editing is skipped if the callback called `mark_handled()` or `prevent_default()`. After `stop_propagation()` alone, the editing still runs.
- The arrow key commands of a component only run when it has focus and none of Ctrl, Alt, Meta or Shift is held. Focus moves requested in a key callback use `FocusReason::Keyboard`.

### Restoring focus and pointer boundaries

- Mounting the same target again, and returning to what opened a dialog, use `FocusReason::Restoration`, so that the view does not scroll back to the target. Focus that follows naturally from the pointer still uses Pointer. Focus an event callback asks for uses Programmatic and scrolls to the target.
- Before switching modals, Leave and Cancel are sent to the previous scope. The window-level move and release hooks can end an operation that crosses the dialog boundary. The mouse release of a press that is no longer valid only notifies observers and does not go to the new dialog.
- A disabled child stops PointerDown, so that a press does not trigger an ancestor or move the focus by accident. Hover, moves, the wheel and an uncaptured PointerUp fall back to the nearest interactive ancestor. An ancestor may therefore get only the PointerUp, and a release handler should first check that a press or drag began there. Disabled nodes can still be scrolled into view, but hidden and inert targets cannot.
- At present, `refresh_roving` scans all roving groups again after the topology or navigation version changed. If the versions are unchanged, it uses the last result. Pages with many groups that often add and remove nodes still pay this cost.

## F7.4 Select

The focus stays on the trigger. Tab, Shift+Tab, activating the window again and restoring focus after a dialog closes all leave the menu closed. It only opens when it gets focus from the pointer or is explicitly activated. The highlighted option starts at the selected one if it is available, and otherwise at the first available one.

| Operation | Result |
| --- | --- |
| Up and down arrow keys | Move the highlight and skip disabled options. Stop at the ends. When closed, open the menu first. |
| Home, End | Highlight the first or last available option. |
| Enter, numpad Enter, Space | When closed, open the menu. When open, choose the highlighted option and close. Space activates on release. |
| Escape | When the menu is open, cancel, and keep the original value and the focus. When it is closed, leave the key to outer handlers. |
| Tab, Shift+Tab, losing focus | Close without choosing the highlighted option. Tab moves by the navigation rules of the viewport. |

With no options, or with all of them disabled, no value is written. `Element active_descendant` marks the newly highlighted option. After layout, the viewport checks that it belongs to the node that captures the keyboard, or to the current focus when nothing does, and then scrolls it into view. When the focus or the highlighted option causes scrolling after layout, the positions must be updated in the same frame before the scroll information for painting is read.

## F7.5 Group navigation

`Element roving={RovingFocus::Group}` manages the descendants that are explicitly marked `Item` or `Preferred`. Nested groups, items and `Boundary` all stop it from collecting further down. Each group takes the valid item that last had focus, then a valid preferred item, then the first available item. The effective `tab_index` of the other members is -1. Tab skips a group with no available items.

A component gets the members for the current dispatch in tree order from `EventTarget::roving_items()`. Members that cannot take focus keep an empty place. Group members and the record of focus belong to their own viewport. In most groups the arrow keys only move the focus, and Enter or Space confirms the selection. In RadioGroup and Tabs they also choose the item they move to.

| Component | Operation |
| --- | --- |
| Accordion | Enter and Space expand or collapse it. Collapsed content is marked inert. On its own, the header keeps its own Tab stop. |
| AccordionGroup | Wraps a set of Accordions whose headers share one stop. The up and down arrow keys cycle, and Home and End jump to the two ends. Controls in expanded content are navigated separately. |
| RadioGroup, Tabs | The arrow keys along the direction of the group cycle through the available items and choose the one they reach. Focus that arrives another way, such as with Tab, chooses nothing. |
| ToggleButtonGroup | A horizontal group uses the left and right arrow keys, and a vertical group uses up and down. They cycle and skip disabled items. Home and End jump to the two ends. Without a binding, each group uses its own state. |
| TreeView | The up and down arrow keys, Home and End walk the visible, available rows without cycling. The right arrow key expands a row, or enters its first available direct child. The left arrow key collapses it, or goes back to an available ancestor. Activation does the same as a click: it selects the row, and also toggles the expanded state of a branch. |

## F7.6 Integration checks

```sh
cargo test --locked -p rfgui --lib viewport::navigation -- --test-threads=1
cargo test --locked -p rfgui-components --test keyboard_activation --test composite_navigation --test focus_navigation -- --test-threads=1
cargo test --locked -p rfgui-components --test retained_controls -- --ignored --test-threads=1
```

Build the WASM with the steps from F3 and run `node scripts/test-browser-focus.mjs`. The F4 key opens the controls dialog, and the test operates NumberField, Slider, Select and ToggleButtonGroup in turn. Apply reads back `5 26 Final Right`. The test also checks that Tab cycles within the dialog and that Escape returns to the original field. The native offscreen tests also verify scrolling in a long list, the text and highlight of its last row, complete painting, and the difference between canceling and confirming.

Downstream code that builds props with Rust struct literals needs to add the new fields, including `tab_index` on Button, `on_key_down` on TextArea, and `keyboard_activation`, `roving` and `active_descendant` on Element. With RSX, these optional properties can be left out.

## F8 Integration acceptance

### Extension interfaces and compatibility

- When a host receives a focus action from assistive technology, it calls `viewport.request_accessibility_focus(&target)`. The target must be a `NodeRef` bound in this window, accept direct focus, and be inside the current modal scope. A negative `tab_index` can accept the action. If the window is suspended, or the target is invalid or disabled, the call returns false and the existing focus is kept.
- The call returns true when the request is accepted. The Blur and Focus caused by that request carry `EventSource::Accessibility` and `FocusReason::Programmatic`, and the input modality is kept. A redirect from a callback counts as a new request. After the call, the host reads the final focus with `focused_node_id()`. This interface only handles focus actions. F9 has added the [semantic tree and platform adapters](SEMANTICS.md), and tests with platform screen readers are recorded separately.
- Focus traversal from P6 of the Plugin Architecture is available as the static Rust interface `rfgui::view::FocusNavigator`. The NodeHandle and ABI for dynamic plugins are not implemented yet. Each viewport can swap in a strategy, get the candidates from `FocusNavigationContext::stops()`, and delegate to `TreeOrderNavigator`. It may only return a local ID from the current traversal. The viewport checks again that the ID is a member and may be a stop, and keeps the limits of the modal and of window activation. IDs with the same value are not guaranteed to mean the same node in different windows. For use from an external crate, see the [integration test](../../../tests/focus_navigation.rs).
- The existing `set_focused_node_id` and the hidden `dispatch_focus_event` and `dispatch_blur_event` all go through the focus manager. The bool of the last two tells whether the request was accepted. Focusing the same node again sends no events, and only the currently active focus accepts Blur. Callers that used to send the notifications by hand should use `request_focus` or `set_focused_node_id(None)`.
- KeyDown, KeyUp, Focus, Blur, text, composition and clipboard events share one bubbling path. Dirty flags added after an event are passed to the ancestors, and the child cache is only merged again when a local flag is removed. The return target of a modal is also available through `logical_focus_node_id()`.

### CPU measurements

```sh
cargo test --locked --release -p rfgui --lib viewport::navigation::tests::scale -- --include-ignored --nocapture --test-threads=1
```

One Release measurement on an Apple M5, in microseconds. A small tree warms up first, and then each size gets its own viewport. The node count includes one root. All the others are focusable Elements on the same level. The first and rebuild columns are each measured once. After warming up, each size times 10,000 Tab keydowns and checks the target every time. The time includes event bubbling, focus notifications and paint invalidation, and leaves out building the tree, layout, the GPU and display latency.

| Nodes | First Tab | Cache hit P50 | Cache hit P95 | First Shift+Tab after disabling the first item |
| ---: | ---: | ---: | ---: | ---: |
| 100 | 2.250 | 0.667 | 0.709 | 2.000 |
| 1,000 | 10.166 | 0.666 | 0.750 | 6.375 |
| 10,000 | 77.042 | 0.834 | 0.959 | 72.666 |

The regular regression test checks that the index is built only once, that repairing the dirty cache visits zero child nodes during consecutive Tabs, that disabling the first item builds the index only once more, and that traversal in reverse and across the ends works. The times are for comparison in the same environment. Many negative indexes, hidden candidates, deep trees and custom strategies may need extra traversal.

### Acceptance by item

| Item | Result and scope this time |
| --- | --- |
| Browser | Chrome 152 headless passed 34 CDP operation checks and 9 DOM composition checks, including canceling, a late commit, Japanese conversion and composing again. For the build and run steps, see F3. |
| Native events | All four stages of `--verify-routing` passed. winit focus and pointer events were injected into two native windows. This confirmed that A only keeps its logical focus while suspended, B does not inherit it, A gets it back on resuming, and B still works after A is closed. |
| Composition adapter | The tests of the viewport session and the winit adapter passed. They use Zhuyin and Japanese kana to test updates, choosing and confirming a candidate, switching windows, and dropping an outdated commit. |
| Metal offscreen | 26 offscreen GPU tests passed, covering the focus ring, the caret, scroll coordinates, controls, render scheduling and the IME lifecycle, among others. |
| Native visible rendering | On macOS it passed with two separate windows. With the system preference for tabs set to "Always", the default `--verify` still times out. |
| Physical keyboard | Recorded Name → Email → Name, skipping Disabled on the way. In the help dialog, Shift+Tab went from Back to Done, and closing it returned to Name. |
| System Chinese input method | After native composition updates, one commit of length 2 arrived, and Name changed to length 2. In a second composition, after switching to another app and back, no extra commit arrived, and Email had no change event. |
| System Japanese input method | Not tested in this round, at the user's request. |

#### 2026-12-17 native acceptance record

macOS 27.3 (26C62), display scale 2×. `multi_window` ran with `renderer-perf`. With `AppleWindowTabbingMode=always`, the system listed only one visible window. The other window failed to acquire a surface 19 and 20 times in the two runs, and both runs stopped at stage 0. After setting manual tabbing for the test process only, all four stages passed. The system preference was left unchanged.

| Stage | A count / presents | B count / presents |
| --- | --- | --- |
| 0 First frame | 0 / 1 | 100 / 1 |
| 1 Update A | 1 / 2 | 100 / 1 |
| 2 Close A after suspending and resuming | Closed | 100 / 2 |
| 3 Cancel a touch, then tap B | Closed | 101 / 3 |

The final message was `two-window verification passed (routing and presentation)`. The two-window test injects input events through winit. The physical keyboard and system composition were checked separately with `focus_navigation`.

The native example only logs focus, composition and the length of commits. The focus ring, the moment Space is released, the selection after switching back to the app, the Zhuyin input method actually used, the position of the candidate window, and the screen after canceling a composition still need to be confirmed by the operator.

```sh
cargo test --locked -p rfgui --test focus_navigation
cargo test --locked -p rfgui-platform --lib winit_ime
# Native macOS windows
cargo test --locked -p rfgui-platform --test macos_main_thread
# Run the next two on Linux
cargo run --locked -p examples --example multi_window --features renderer-perf -- --verify-routing
cargo run --locked -p examples --example multi_window --features renderer-perf -- --verify
cargo run --locked -p examples --example focus_navigation
```

1. **Two-window rendering.** Run `--verify` on a visible desktop. Both windows must have a first frame. While A updates, the number of presents of B must stay the same. After A is closed, B must present an update again. Record the counts of both windows at each stage and the final success message.
2. **Physical keyboard.** In `focus_navigation`, use Tab and Shift+Tab to go back and forth between Name and Email, and confirm that the focus ring skips Disabled. Open the help with F2, go to Done with Shift+Tab, close with Enter and confirm that focus returns to the original field. Open it again and hold Space. It must only close on release. Switch to another application and back, and confirm that the original field and selection are kept.
3. **System Zhuyin.** Type "臺灣" in an empty Name. Check that the candidate window follows the caret, that the text is inserted only once after confirming, and that Email does not change. Switch windows during another composition, and confirm on return that the unconfirmed text is gone.
4. **System Japanese.** Type "にほんご" in an empty Email and convert it to "日本語". Cancel once, then do it again, and confirm that it is inserted only once and that Name does not change. For both input methods, record the system version, the input method and the position of the candidate window. The native example prints the host focus, Tab, composition and commit length, which can be compared with the field changes. It does not print the text typed.
