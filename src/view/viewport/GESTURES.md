# F12 Gestures and touch

## F12.1 Review of the input architecture

The baseline is `e6b42535`. The native and Web runners used to forward only the first finger. The old `PlatformPointerEvent` needs the host to set the cursor position and button state separately. Viewports were already isolated from each other, but within one window there was still only one position, one capture, one click candidate and one drag state.

When interleaved contacts were sent straight to the platform entry point, the move and release of contact 2 went to the capture target of contact 1, and the later cancel of contact 1 was rejected. There were also two single-finger problems. After a TextArea press was canceled, moving the mouse with no button held still changed the selection. When a drag was canceled, the source was not told that it had ended, and the host could still take a drag request that had not been sent yet. These cases are now in the [core regression tests](input/tests.rs).

Each Viewport keeps its own runtime, keyboard focus, IME session, and Popup and Modal boundaries. Multi-finger state lives in the [Viewport's contact routing](contacts.rs). Native device identifiers and coordinate conversion stay in [rfgui-platform](../../../lib/rfgui-platform/src/winit_touch.rs).

## F12.2 Direct contacts and compatibility

### Host entry points

- Send each `PlatformContact` once, through `Viewport::dispatch_platform_contact`. It carries logical coordinates, the button, the pressure, an `rfgui::time::Instant` sample time and the phase. The return value says whether the sequence was accepted. Do not call the old pointer dispatch for the same input, and do not synthesize a click yourself.
- A `ContactId` is made of a device number assigned by the host, the pointer type and the pointer ID. It is scoped to a single Viewport. One contact lasts from Down to Up or Cancel, and its ID can be reused only after it ends. Pressure is clamped to 0 to 1 and is reset to zero when the contact ends. A repeated start, an event without a matching start, and input after the window loses focus are all rejected. If the ending event has invalid coordinates, the contact is canceled at its last valid position.
- On the Web, winit's DeviceId changes with each finger. It is normalized to device 0, and each finger keeps its own pointer ID. Only after all contacts have ended does the next Down become the primary contact. While a mouse button is held, the runner does not accept a new set of direct contacts. During touch, `dispatch_app_pointer` and `dispatch_app_wheel` do nothing, so that compatibility events are not dispatched twice. Multiple mouse buttons, hover and the wheel keep using the old entry points.
- Trackpad pinch and rotation are recognized by the system and have no contact points. The host sends them with `dispatch_app_gesture`. The whole gesture goes to the element that was under the pointer when it started, and triggers `Pinch` and `Rotate` of `on_gesture` like touch does. Only macOS sends these at present. Browsers and Windows report a trackpad pinch as the wheel with Ctrl held.
- The old `dispatch_platform_pointer_event` is for a single pointer source. After a press, the pointer with the same type and ID owns the sequence until its last button is released or it is canceled. A host with multi-touch input should pass complete `PlatformContact` values instead.

### Element entry points

```rust
use rfgui::{
    platform::ContactPhase,
    ui::{ContactEvent, rsx},
    view::Element,
};

let surface = rsx! {
    <Element on_contact={|event: &mut ContactEvent| {
        if event.sample.phase == ContactPhase::Down {
            event.meta.request_pointer_capture();
            event.meta.prevent_default();
        }
        let id = event.sample.id;
        let position = event.local_position;
        // Match contacts by id. End that contact's operation on Up or Cancel.
    }}/>
};
```

- When a finger goes down, the existing hit test decides its starting target. The event bubbles along the input ancestors. `sample.position` is in window coordinates, and `local_position` is in the coordinates of the current receiver. After the finger moves out of bounds, events still go to the original target. An ancestor can request capture in its callback, and later events then start from that ancestor.
- `active_contact_count()` returns the number of contacts in this window that have not ended. `contact_capture(id)` returns the explicit capture of that contact. The old `pointer_capture_node_id()` reflects only the compatibility path. Callers that build `ElementPropSchema` or `InteractionProperties` as struct literals need to add `on_contact`, `on_pointer_cancel` and `on_gesture`. `ElementPropSchema` also needs `on_wheel`. RSX can leave them out.
- By default, the primary contact also sends `AppEvent::Pointer` and the existing pointer events. An element that handles the input itself can call `prevent_default()` on Down to turn off the compatibility sequence for that contact, which avoids activating twice. Stopping propagation limits only the current event. Secondary contacts have no default click, drag or focus change.
- Up or Cancel releases only that finger. Losing window focus, a reset or a Modal change ends the whole set of contacts, and targets that are still interactive receive a cancel. A node that is unmounted, disabled or no longer eligible for input leaves the routing, and the old sequence is not reassigned to a new node. Do not rely on an unmounted node getting another callback. If the original target is removed, an ancestor that received the Down and is still within the original input scope receives one Cancel. The receiver of a compatibility capture or a custom pan can continue as long as it is still alive.
- When the host detects that a contact sequence was lost, it should call `cancel_platform_contacts()`, so that unfinished contacts do not keep blocking the mouse. A stationary press has no timeout. When the mouse leaves the canvas, use `pointer_left_viewport()` to clear hover. Only a real Up or Cancel releases a drag selection.
- When the primary pointer is canceled during a drag, a source that is still interactive receives a DragEnd without a drop effect, and a platform drag request that has not been sent is cleared. If the host has already taken the request, it still has to end the system drag itself. Canceling a TextArea drag selection keeps the current selection and the keyboard focus.

### Verification

```sh
cargo test --locked -p rfgui --lib -- view::viewport::input::tests:: --test-threads=1
cargo test --locked -p rfgui-platform --lib -- winit_touch::tests:: --test-threads=1
```

The core tests cover different devices using the same ID, isolation between windows, capture by a parent, loss of focus and cleanup of invalid contacts. The [adapter tests](../../../lib/rfgui-platform/src/winit_touch/tests.rs) inject winit events and check logical coordinates, the primary contact leaving first and secondary contacts. These tests do not use a physical touch panel.

### Acceptance record, 2026-12-17

- The workspace libraries and binaries had 1,825 tests passed and 109 skipped. That includes 8 core contact tests and 4 winit adapter tests. Another 25 tests for component focus, semantics and virtual lists, and 3 Metal offscreen control tests, were run and all passed.
- The adapter tests found that calling `set_size(300, 120)` and then setting a scale factor of 2 let the old surface size overwrite the pending size. After the fix, the logical area is 150 × 60. With two fingers captured separately, the second finger moves off the element and the first is canceled. The second still receives its release event.
- A temporary build of the browser tests was run in headless Chrome 152. It completed 41 operations, 9 Chinese DOM composition checks and 10 accessibility tree stages. After a second contact was injected and moved, the dialog was still there. After the cancel, a new tap closed it normally. The direct evidence for independent capture comes from the core and adapter tests. The browser check did not use a system input method.
- The examples library passed cross-compilation checks for Windows x86_64, WASM, iOS ARM64, Android ARM64, and Linux ARM64 and x86_64 with default features off. Physical touch on phones and ARM Linux still has to be accepted.

## F12.3 Gesture recognition

`on_gesture` on `Element` receives logical window coordinates, the contact ID, the sample time, the gesture and its phase. Each Viewport has one recognizer, which handles the primary contact and a pair of contacts from the same device. Other contacts go through `on_contact` as usual. Mouse and pen can still use the existing pointer events.

| Gesture | Trigger and data |
| --- | --- |
| Tap, DoubleTap | Tap is sent as soon as the first finger is released. The next tap sends DoubleTap if it is on the same device and the same original node, within 350 ms and no more than 12 logical pixels away. The phase of both is Recognized. |
| LongPress | While the first finger is down and has not reached the movement threshold, the existing animation scheduling wakes once at 500 ms. After `mark_handled()` or `prevent_default()` accepts the long press, no click follows. If no receiver accepts it, `on_context_menu` is sent to the pressed element. When a menu opens, the press is canceled and no click follows. If the event is only observed and there is no menu, the press can still become a tap or a pan. |
| Pan | Starts after 6 logical pixels of movement by default. Started carries the full first displacement, Changed carries each later increment, and Ended or Cancelled finishes it. The displacement follows the direction of the finger. If the displacement on the main axis is more than twice that on the other axis, the pan locks to the main axis. |
| Pinch, Rotate | The same common ancestor receives both gestures. When the change in the vector between the two contacts reaches the movement threshold, the scale ratio and the clockwise angle in radians are sent together. Both are relative to the starting vector. The angle is within ±π, and the position is the midpoint of the two contacts. The pair ends when either finger ends. |

```rust
use rfgui::{ui::{Gesture, GestureEvent, GesturePhase, rsx}, view::Element};

let surface = rsx! {
    <Element on_gesture={|e: &mut GestureEvent| {
        if let Gesture::Pan { delta } = e.gesture {
            if e.phase == GesturePhase::Started {
                e.meta.prevent_default();
            }
            // The app adds up delta to move its content.
        }
    }}/>
};
```

## F12.4 Competing operations and cancellation

- If `on_contact` captures the finger or prevents the default on Down, that finger does not take part in recognition. An existing pointer capture or a running drag also takes priority over a gesture that is still undecided.
- A single-finger gesture goes to the nearest `on_gesture`. Preventing the default on Tap or DoubleTap suppresses the click. Preventing it on the Started phase of Pan leaves the pan to the app. If an eligible second finger joins to form a two-finger gesture, the original press ends.
- When a pan or a scroll takes over, the original pointer receiver gets one `on_pointer_cancel`. The raw contact can still be followed until it ends. If a virtual row unmounts during the scroll, the scroll container keeps handling the movement, and the new row does not receive the old row's events. Moving 75 pixels away and back does not produce a click either.
- Gestures, the long-press deadline and inertia are cleared when the window loses focus, a Modal changes or input is reset. See [gestures/tests.rs](gestures/tests.rs) for the core tests.

## F12.5 Inertia and the wheel

When a finger goes down, any horizontal or vertical smooth scrolling in progress on the hit node and its scroll ancestors stops. Animations in other branches continue. If the press stopped inertia or smooth scrolling, releasing it does not produce a Tap or a Click. The next tap activates controls normally.

Get the settings from `Viewport::gesture_config()`, then pass them to `set_gesture_config`. A device can turn off `inertia`, `axis_lock`, `smooth_wheel` or `autoscroll` as needed, and can change the movement threshold and the long-press and double-tap times.

- The release speed is the net displacement in the 80 ms before the last effective movement, divided by the elapsed time. At most 32 samples are kept. Movements with the same time are merged into the last position. A clear reversal beyond the touch movement threshold restarts the estimate from the turning point. Samples that change only the pressure, or that move only on the locked-out axis, do not update the time used for the estimate. The final displacement of Up is still applied to the content, but only press and move samples count toward the speed.
- Inertia does not start if the samples span less than 8 ms, or if 80 ms have passed between the last effective movement and the release. The Web adapter records `PointerEvent.timeStamp` in the capture phase on the canvas, and positions coalesced into one batch use the time of that batch. When no match is found, it uses the time the event was received, as native winit does.
- The maximum speed is 5,000 logical pixels per second, and inertia starts only above 40. The default damping coefficient is 6 per second, and each frame integrates the exponential decay over the time that actually passed. Inertia stops when the speed falls to 10, at a scroll boundary, on a new press or wheel input, or when frames are more than 250 ms apart. Canceling, or holding still before the release, does not start it. During contact, displacement can pass to outer containers on each axis. After release, inertia stays in the original container. A touch that stops inertia does not produce a Tap or a Click.
- The `PlatformWheelEvent` that the host passes in carries its own position, modifiers and time. `on_wheel` is called before the default scrolling, and can call `prevent_default()` to intercept it. Pixel, Line and Page are converted using logical pixels, the line distance set with `Viewport::set_wheel_config`, and the window size.
- The native and Web winit adapters share [winit_wheel.rs](../../../lib/rfgui-platform/src/winit_wheel.rs). It passes line and pixel distances on as they are. The Viewport then applies the line distance, scale and dead zone of its wheel configuration and continues in pixels. Started, Moved, and Ended or Cancelled map to Began, Changed and Ended. The Viewport drops samples that are left without displacement. Began and Changed add to the smooth scroll, and direct displacement cancels it only for the containers and axes that actually move. These winit events cannot tell system inertia apart. The native macOS host sends Momentum explicitly, which is applied directly without another animation on top.
- Wheel events that belong together form a run, on every platform by the same rule. On each axis the first container that the run can move keeps it, and the run ends at the edge of that container, whether fingers, inertia or a mouse wheel drive it. A new run starts after 500 ms without wheel events, 10 logical pixels or more away from where the run started, with Began, or when its container is gone or cannot be used any more. If the inner container is at its edge by then, the new run scrolls the outer one. Momentum always belongs to the run before it. `on_wheel` keeps going to the element that got the first event of the run, whatever other elements slide under the pointer.
- Hosts that do not send Began cannot tell a second swipe from the inertia of the first. There the outer container scrolls once the inertia is over and the pause has passed.

### The middle button

A press of the middle button on content that scrolls puts a mark there. The content then scrolls towards the pointer, faster the further away it is. See [autoscroll.rs](autoscroll.rs).

- After a click it goes on until the next press, a key, a turn of the wheel, or the window loses focus. That press and Escape do nothing else. If the pointer moves more than 15 logical pixels away while the button is held, the release ends it, and no click follows.
- Each axis scrolls the innermost container under the mark that can move along it, and stays with that one. Within 15 logical pixels of the mark nothing scrolls. At a distance of 100 the speed is about 200 logical pixels per second, and at 300 about 2,300.
- `on_pointer_down` is called first. `prevent_default()` there, pointer capture, or a drag keeps the button for the app. So does turning off `autoscroll` in the `GestureConfig`. Where nothing scrolls, the button only sends its events.
- The mark is drawn by the engine above everything else, and the pointer goes to what is behind it. It shows in viewports that run an `App`.

## F12.6 Nested scrolling

[scroll_chain.rs](scroll_chain.rs) hands the remaining displacement of a touch along the scroll ancestors, one axis at a time, within Popup and Modal boundaries. A run of wheel events looks for its container along the same ancestors, and then hands nothing on. If the inner container has only 5 pixels left, moving a finger by 30 pixels passes 25 to the outer one. Horizontal displacement can pass outward at the same time. Content stops at its boundary. The smooth wheel accumulates from the destination of the unfinished animation and does not write a temporary position first, which would make a virtual list rebuild. A custom scroll container can implement `scroll_destination` to provide a prediction. Otherwise it is scrolled directly. See [scroll_chain/tests.rs](scroll_chain/tests.rs).

## F12.7 Components

The [component tests](../../../lib/rfgui-components/tests/gestures.rs) send `PlatformContact` directly, then check component state and on-screen positions.

- VirtualList and the virtual TreeView do not force the first row into view when they get focus from a pointer. Keyboard navigation can still position them. A vertical touch swipe on a TreeView does not start a row drag. Swiping inside the Select menu does not commit an option.
- With touch, Slider first tells a tap from a horizontal pan and leaves vertical swipes to the page. With a mouse, it still captures on press. TextArea, Window title bars and resize edges use pointer capture and end their operation when it is canceled. With touch, a repeat button triggers only once the tap is established or the repeat interval is reached, so it does not act the moment a finger starts to scroll.
- Touch and inertia after release in DynamicVirtualList are verified separately by a [Metal test](../../../lib/rfgui-components/tests/gestures/performance_touch.rs).

## F12.8 Platform integration

The engine core has no new platform dependencies. Hosts on Android, iOS, desktop and ARM Linux with an operating system follow the existing [platform contract](../../platform/PLATFORM.md). The Web runner sets `touch-action: none` only on the engine's canvas. Browser acceptance uses `node scripts/test-browser-focus.mjs target/browser-f12 --zh-only`. The directory should hold the wasm-bindgen Web output of focus_navigation, `rfgui.js` and `rfgui_bg.wasm`. The script injects two fingers, cancels them, then checks taps and focus. Chinese composition uses DOM events and does not change the system input source.

## F12.9 Acceptance and rerunning

```sh
cargo test --locked --workspace --lib --bins -- --test-threads=1
cargo test --locked -p rfgui-components --test gestures --test virtual_list --test focus_navigation --test semantics -- --test-threads=1
cargo check --locked --workspace --all-targets --all-features
bash scripts/check-platform-targets.sh
cargo test --locked -p rfgui-components --test retained_controls -- --ignored --test-threads=1
cargo test --locked -p rfgui-components --test virtual_list -- --ignored --skip performance:: --test-threads=1
cargo test --locked --release -p rfgui-components --test gestures -- --ignored --nocapture --test-threads=1
```

### Automated and Metal results, 2026-12-17

- The workspace libraries and binaries had 1,837 tests passed and 109 skipped. The component integration tests for gestures, focus, semantics and virtual lists had another 32 passed and 4 skipped. In addition, 3 control tests, 2 virtual list GPU tests and 1 touch performance test were run, and all passed. The commands may cover some of the same tests, so the numbers are not added up.
- The check of all workspace targets and features passed. The platform script passed compilation checks for Windows x86_64, WASM, iOS ARM64, Android ARM64, and Linux ARM64 and x86_64. Linux covers both the default and the reduced feature sets. With default features off, the core tests had 1,745 passed and 92 skipped, and 1 bundled font test also passed.
- Headless Chrome 152 completed 41 operations, 9 Chinese DOM composition checks and 10 accessibility tree stages, including two-finger operations, a cancel and a new tap.

The performance run used Apple M5, Metal, Release, 360 × 480 logical pixels, a scale factor of 1 and a list of 100,000 rows with mixed heights. Each run warms up with 10 moves, then counts 120 samples. Sample timestamps are 16 ms apart, and the measured time is the time that actually passed. Each swipe has at most 20 moves, followed by a release and a new press. After 130 moves the displacement is 2,080 pixels, and after the final release 10 frames of inertia bring it to 2,182.467 pixels. Every frame is read back and its opacity is checked line by line at x = 300. No rows were missing. Readback and assertions are not timed.

| Run after compilation stopped | Dispatch P95 (µs) | Input to GPU completion P50 / P95 / P99 (ms) | Process maximum RSS (bytes) | Peak memory footprint (bytes) |
| --- | ---: | ---: | ---: | ---: |
| 1 | 1.750 | 0.862 / 1.130 / 1.285 | 57,491,456 | 183,911,144 |
| 2 | 1.833 | 0.885 / 1.114 / 1.131 | 57,425,920 | 183,780,072 |
| 3 | 1.666 | 0.869 / 1.126 / 1.144 | 57,491,456 | 183,255,808 |

Input to GPU completion includes event dispatch, RSX construction, layout, submission and waiting for the GPU. The peak during the measurement was 52 nodes, and the framework reported a texture peak of 3,767,040 bytes. Process memory was taken by running the Release test binary under `/usr/bin/time -l`, so it includes the test environment and the readback. In another run with compilation in the background, dispatch P95 was 8.750 µs and input to GPU completion P95 was 5.769 ms. The numbers apply only to this machine and this workload.

### Pending acceptance on real devices

| Device | Operations and pass conditions |
| --- | --- |
| Desktop trackpad, touchscreen | Scroll nested lists continuously and reverse direction. Nothing should jump. Lose focus during a swipe, then return to the window. It should work again. |
| Android and iOS devices | Swipe a list quickly, then touch it again. It should stop at once. Pinch with two fingers, rotate, and tap after a cancel. No capture should be left behind. Suspend, resume and operate it again. |
| Mobile browsers | In the middle of a long list, swipe repeatedly at similar distances and speeds and release at once. The inertia distance should be consistent. Also hold still for 100 ms before the release, which should give no inertia, and reverse clearly before the release, which should glide in the final direction. Record the browser version, the refresh rate and the actual scroll distance. |
| ARM Linux touch devices | Operate lists, sliders and text selection with the actual display scale and driver. Record frame times and process memory. Measure with inertia on and off, and with the smooth wheel on and off. |

Cross-compiling for phones and ARM Linux verifies only the build. A host still has to be deployed and operated on a physical touch panel. Offscreen tests do not include panel sampling, operating system delivery, presentation queuing or display scan-out time.

## Scroll events

`on_scroll` on `Element` and `TextArea` tells the element that its content has scrolled. It does not bubble. The wheel, gestures, the scrollbar, animations, `scroll_to`, and content that gets shorter and moves the position back all trigger it. In a `TextArea`, text that scrolls to follow the caret triggers it too.

```rust
use rfgui::{ui::{ScrollEvent, rsx, use_state}, view::Element};

let at_end = use_state(|| false);
let binding = at_end.binding();
let list = rsx! {
    <Element on_scroll={move |e: &mut ScrollEvent| {
        binding.set(e.offset.1 >= e.max_offset.1 - 1.);
    }}/>
};
```

- `offset` is the current position, `max_offset` is the largest position and `view_size` is the size of the visible area. All are in logical pixels.
- Each element is told at most once per frame, with the final position. This happens before the App is built, so state set in the handler appears in the same frame as the scrolled content. A scroll that happens while animations are sampled or layout is computed is reported in the next frame.
- Restoring the position on the first mount or on a remount does not trigger it. Neither does a change in content size that leaves the position the same.
- The text of a `TextArea` can be scrolled with the wheel, `scroll_to` and `scroll_by`. At the end, the outer container takes over. The view then stays where it was scrolled to. It returns to the caret only when text is typed, the caret moves or the field gets focus. Text laid out on a single line (`multiline={false}` and `auto_wrap={false}`) scrolls only horizontally. A touch drag still selects text.
- The scrollbar of a `TextArea` works like that of an `Element`. It appears while scrolling, fades out afterwards and can be dragged. `scrollbar_theme` or the text color decides whether it is light or dark. Text on a single line has no scrollbar, and text that wraps has no horizontal scrollbar.
