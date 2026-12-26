# State update queue and render snapshots

`State<T>`, standalone and derived `Binding<T>`, and `GlobalState<T>` share one update mechanism.

## Viewports and who owns the state

Each `Viewport` has its own component state, Memo, Context, events and scheduling queue. Two windows on the same thread can use the same components, keys and `global_state::<T>`. Each initializes its own copy, and updates and unmounting affect only the window they belong to. Data shared between windows is provided explicitly by the App. Once a build in another Viewport has read a Binding, a change to its value also invalidates that window's cache and requests a redraw. The registration is a weak reference, so it does not keep a closed window alive. The record of the read lasts until the window is destroyed, so a window that once read the data but no longer shows it may get extra redraw requests.

- `render_frame`, the App lifecycle and input events enter the right Runtime automatically. When you build a UI tree by hand, use `viewport.with_ui_runtime(|| render_root(build))`, then call `viewport.render_rsx(&tree)`. This scope covers only synchronous work.
- State setters and the handle from `use_viewport()` go back to their original window, and schedule its next frame through the `waker` of that window's `Platform`. After the window is destroyed, writes through old handles are ignored.
- A standalone `Binding` created outside a window is bound the first time a window's build reads it. Updates not yet committed move to that window's next batch. If the first frame has to see an update, create the Binding with `viewport.with_ui_runtime(|| Binding::new(value))`. Just passing an external Binding to the low-level `render_rsx` does not change who owns it. External updates that no build has read are committed by `run_due_timers` outside a runtime, or before entering `render_frame`. Without an event loop, you can call `flush_state_updates()`.
- UI functions used outside any scope keep using the thread's standalone state. An event loop can call `next_timer_deadline()` and `run_due_timers(now)` outside a scope to manage the whole thread. Called within a window's scope, they handle only that window's timers.

## Snapshots and updates

- `get()` reads the snapshot from when the handle was created. `clone()`, old callbacks and `State::binding()` keep the same snapshot.
- `set(value)` queues a replacement, and `update(move |value| ...)` queues an updater function. Updaters run in order, and each receives the previous result. They must stay pure: do not send notifications, call other setters, or read or write external resources in them.
- Each target is added to the schedule only once. After a batch of updates finishes, the final value is compared. If nothing changed, the original `Rc<T>` is kept and no new dirty signal is raised.
- Snapshots are shared through `Rc<T>`. How deep `T: Clone` copies depends on the type. `Rc<RefCell<_>>` is still a mutable reference and does not become immutable data.
- Equality uses Rust's `PartialEq`, not JavaScript's `Object.is`.

## Event and frame boundaries

Event dispatch in a Viewport covers changes from native input, event bubbling and all handlers. Nested handlers share the outer batch, and updates are committed and announced only when the outermost event ends. Each timer callback is its own batch. A custom host can wrap one logical event in `batch_state_updates(|| ...)`.

A setter that is not inside an event only queues its update and requests scheduling. `flush_state_updates()`, the outermost `build_scope` or `Viewport::render_frame` processes the queue. State is committed first, then the build runs. Nothing more is committed from the build until that frame has finished rendering. Updates added in the meantime are kept for the next time, and `take_state_dirty()` does not clear them. `peek_state_dirty()` also reflects updates that have not been processed.

This work matches React in its state snapshots, update order and event batching. It is not the full scheduler of React Fiber. In this engine the host still schedules the next frame, so callbacks are not guaranteed to be rebuilt before every discrete event. A setter called during render is deferred to the next frame. React's re-execution within the same render phase is not supported, and neither are concurrent rendering, transition lanes or StrictMode double calls. A component should not queue an update unconditionally on every render.

## Migration

```rust,ignore
// All three replacements in one render use the same snapshot. The result is +1.
state.set(state.get() + 1);
state.set(state.get() + 1);
state.set(state.get() + 1);

// The three updates accumulate in order. The result is +3.
state.update(|n| *n += 1);
state.update(|n| *n += 1);
state.update(|n| *n += 1);
```

`use_state` and `use_global_state` take a new snapshot on each render. If you hold a `Binding` or a `GlobalState` for a long time, call `.snapshot()` in a new render to get the committed value. Refreshing implicitly inside a callback would break the snapshot semantics, so `clone()` does not refresh. When you pass a Binding to an existing controlled component, the component refreshes it at the start of its render.

TextArea, dragging and other native controls have to keep working on the same input session across events. They use an explicit bridge, `Binding::get_committed()`. It reads only the committed value and does not run the queue early. Ordinary UI code and app callbacks should use snapshots, and a pure updater when the new value depends on the previous one. The host must update the UI before the next discrete operation to get exactly the same callback refresh timing as React's discrete events.

`update` now requires `'static`. Code that borrows event data should first take out what it needs, then use `move`. After unmounting, updates through an old State or derived Binding are ignored. Mounting again with the same key gets a new liveness token. With memo, a state update invalidates the memos of its owner, of the ancestors that contain the owner's output and of the components that read the state. Other siblings can keep sharing their existing structure.

References: [React useState](https://react.dev/reference/react/useState), [State as a Snapshot](https://react.dev/learn/state-as-a-snapshot), [Queueing a Series of State Updates](https://react.dev/learn/queueing-a-series-of-state-updates).

## Verification of this work (2026-09-20)

- `cargo test --workspace --lib --bins`: 1,787 core, 34 component, 21 macro, 12 segmenter and 4 example tests passed. The 102 tests that were already ignored were not run by this command. After a TooltipRef test was added, `cargo test -p rfgui-components --lib` was run separately, and 35 tests passed.
- `cargo check --workspace --all-targets`: passed.
- `cargo check -p examples --target wasm32-unknown-unknown`: passed.
- `cargo test -p rfgui-components --test retained_controls -- --ignored --nocapture`: the sandbox could not find a GPU. With native permissions, it passed on Apple M5 with Metal. It ran 15 controls × 2 renderer modes × 2 DPR × 9 frames, 540 frames in total. That includes output pixel probes, state changes, pixel stability of warm frames, and checks of backing identity and reuse in RetainedAuto. This is regression evidence for the controls. It does not mean that all of the previously ignored GPU tests were run.

The new core tests cover FIFO order, snapshots in old callbacks, a single notification across slots in one event, updates with no effect, REDRAW-only updates, unmounting and remounting, freezing during nested renders, new updates queued during a flush, reentrancy, mount cleanup, invalidation of memo ancestors and of consumers of a shared Binding, the identity of prop snapshots, and the next build after a panic. Continuous TextArea input, IME and external controlled updates were each verified once in Legacy and once in RetainedAuto.
