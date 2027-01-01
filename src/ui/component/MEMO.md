# D: Memo and context dependencies on the regular component path

Regular `#[component]` components now use the memo cache from C through `unwrap_components`. If the props, the children and every external context that was read are unchanged, and no state was invalidated, the component returns the shared output of its last render, with identity and host descriptors already processed. It skips the component render and the expansion of its subtree.

## Props and children

- Function form: the macro generates a field-by-field comparison at the call site. It uses `PartialEq` when the type has it. A type that cannot be compared counts as not equal. Existing props do not need a new trait bound.
- Generic fields follow the bounds declared on the function. `T: PartialEq` can be compared. With only `T: Clone`, the component renders again to be safe. There is no extra specialization, even if the concrete type of one call has `PartialEq`.
- `impl RsxTag` form: the whole `StrictProps` is compared. Only a type with `PartialEq` can hit the cache. Otherwise the component renders again to be safe.
- The existing callback identity comparison of `Handler` detects a replaced handler. An `Rc<dyn Fn...>` that does not implement equality is never mistaken for the same callback.
- Children are a separate input. They allow reuse only if their number is the same and each child either shares its original node, is a copy of it that `rsx!` made to note where it has it, or is an equal text node. A newly built tree of children is not compared recursively for the sake of the memo.
- Equality of Binding and State props still compares the identity of the target and of the snapshot. Even if an old handle is passed in, C still tracks the target that the render reads.

A parent creates new closures each time it renders, and a `Binding` or `State` carries a new snapshot, so passing one to a child renders the child again. The app decides whether to keep it stable: outside loops, keep the same one with `use_callback(deps, …)` or `use_memo(deps, …)`, and let the child pass its own id back.

The comparison function only borrows props with the same TypeId/vtable. The cache keeps the boxed props alive through `Rc<ComponentNodeInner>`. On a miss, the render borrows the props from the node, without a copy. On a hit, replacement, unmount or panic, RAII releases them. The runtime, the traits and the macro add no branches for concrete component types.

## Context

`use_context<T>` records the publication it read, including the case where there is no Provider. Before a cache hit, it is compared with the nearest current Provider of the same type. Adding, removing or replacing a publication prevents reuse.

A context value still only has to be `Clone + 'static`, so the comparison is conservative and uses the identity of the publication's allocation. Calling `provide_context_node` again makes a new publication, and consumers may render again even if the value looks the same. Reusing the same Provider node or raw publication keeps the identity. This batch does not require `PartialEq` on every context value, and does not claim that a new publication with an equal value hits the cache.

Each push gets an epoch, and a memo frame stores the boundary at the time it was entered. A reader records a Provider as an input of the memo only if it existed outside the frame. A Provider created inside the frame belongs to its output. An inner Provider that shadows an outer one therefore does not create a false dependency on the outer value of the same type. When a cached child hits, its external context reads are replayed to the current ancestors. A dependency that a conditional branch no longer reads is removed by the next successful render.

Context itself has no setter that schedules work, so the host still has to schedule a build. A Binding in a context uses C's target notifications. Treat a publication as an immutable snapshot: changing untracked interior data in place sends no notification.

## Render contract and opting out

The output of a reusable component should depend only on its props, children, state and context. External side effects of a render belong in events or in mount/cleanup hooks. For a component that has to read external mutable data directly, use:

```rust
#[component(no_memo)]
fn ExternalView() -> RsxNode {
    // Read external data for every requested build.
    // ...
}
```

This marker also works with the `impl RsxTag` form. It also keeps the resolved cache of an ancestor that contains the component from skipping its render. Nothing detects arbitrary external mutable data automatically.

A hit still replays the liveness of state slots, GlobalKeys, timers, mounts and viewport pointer hooks. State updates still pass through cached ancestors. After a panic, a dirty entry does not become a valid cache entry again. The host descriptor is completed before the output is stored in the cache, so that a later `Rc::make_mut` does not break the shared identity after a hit.

## What is verified

`memo/tests.rs` works directly through the real macro, the lazy component walker and C's scheduler. It verifies the number of renders and hits when only one of 256 Rows changes, shared output, children, callbacks and props that cannot be compared, generics and handwritten impls, state, mount and cleanup, old setters, and the opt-out for external data. For context, it covers adding, replacing, removing and shadowing a Provider, and switching dependencies. It also covers the replay of cached children, and the release of erased props on panic and unmount.

The performance baseline is still `tests/frontend_pipeline_bench.rs`. It covers the setter, flush, App build, component expansion, reconcile and arena commit. It does not cover layout, raster, GPU or present. GPU regressions are verified separately. CPU time of the front stages is no substitute for evidence about pixels or backing reuse.

## Verification for this batch (2026-09-20)

This is a record from that date. The Legacy renderer that it mentions has been removed since.

The working tree contained the earlier A+B+C and this D, not yet committed.

- `cargo test --workspace --lib --bins --all-features`: 1,901 passed, 0 failed, 102 ignored. D added 14 regression tests.
- `cargo check --workspace --all-targets --all-features`: 0 warnings, 0 errors.
- `cargo check -p examples --target wasm32-unknown-unknown --all-features`: 0 warnings, 0 errors.
- `cargo test -p rfgui-components --test retained_controls -- --ignored --nocapture`: passed on Apple M5/Metal. 15 controls × 2 renderer modes × 2 DPRs × 9 frames = 540 frames, 270 each for Legacy and RetainedAuto. The other ignored GPU tests were not run this time.

Partway through the verification, the local Xcode linker reported that its license had not been accepted. Later commands used the existing `DEVELOPER_DIR=/Library/Developer/CommandLineTools`. No license was accepted and no system setting was changed. Both versions in the comparison below were compiled with this toolchain.

## CPU comparison with A+B+C

Before is a complete source snapshot saved before work on D began, including the uncommitted A+B+C. After is this D. Both used the same `frontend_pipeline_bench.rs`, the Cargo test profile and the same machine, with trace and renderer-test-support off. The measurements started only after both executables were built, and did not run alongside compilation or GPU tests.

There were 5 rounds, alternating Before→After and After→Before. In each round, each size had 30 warm-up runs and 200 measured runs. The table shows the median of the p50 and p95 values of the rounds, not percentiles over all samples mixed together.

| Rows | Before p50 ms | D p50 ms | p50 reduction | Before p95 ms | D p95 ms |
|---:|---:|---:|---:|---:|---:|
| 128 | 0.093708 | 0.040459 | 56.82% | 0.107209 | 0.046375 |
| 512 | 0.358354 | 0.147792 | 58.76% | 0.414750 | 0.167917 |
| 2048 | 1.474979 | 0.622146 | 57.82% | 1.648417 | 0.757750 |

The Row in this scene has only numeric props that can be compared, so unchanged Rows are reused reliably. The result does not carry over to callbacks recreated every frame, a Provider publication replaced every time, or updates of large children. The memo also costs storage and upkeep for cached inputs and outputs and for the dependency index. This batch did not measure the amount of heap allocation or a GPU speedup.
