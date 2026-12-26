# C: Tracking memo dependencies by state slot

This batch follows the front-end observation and reconciliation improvements of A+B. It changes how State, Binding and GlobalState invalidate memos. Updates are still queued first. They are committed when an event batch ends or when the next outermost frame starts, and the current render and old callbacks keep the snapshots they already have.

## Identity and dependencies

Each `BindingPropPayload` has one monotonically increasing `StateTargetId`. A Binding derived from State, a Binding derived from GlobalState, clones, snapshots and conversions to and from Binding props all keep the same target. Different hook slots of one component have different targets. A slot created again after unmounting gets a new target, and old setters are still rejected by the existing lifetime gate.

A target is registered if a memo is rendering when a value is read, a new snapshot is taken, a GlobalState is acquired, a Binding is created or Binding props are converted. A read in a callback outside render does not create a dependency. `get_committed` also registers the target when it is called during render. It is still the entry point through which the native input bridge reads committed values, and it does not read pending actions.

`MemoEntry` keeps the forward dependencies, and the StateStore maintains two reverse indexes:

- `target_consumers`: from a target to the memos that read it directly, either in the memo's own render or in a non-memo component inside it.
- `component_memos`: from a component to the memo that renders it directly. A memo also indexes itself. A component whose own state changes has to render again, even if it did not read the value.

A `MemoEntry` records only the keys, hooks and reads that its render registered directly. For a child memo it keeps just the key, and the child memo's own entry holds the rest. A subtree is stored once, not again in every ancestor. Invalidation starts from the affected memos and walks up `component_memos` to add every ancestor that contains their output. The result is the same as if each level stored all of its descendants. A cache hit does not copy dependencies to the outer frame. It follows the entries of the child memos recursively and marks the whole cached subtree as live. An error boundary expands the subtree in the same way when it needs all of it, for unmounting after a panic or a failed mount.

After a successful render, only the edges that differ from the old entry are updated. So once a conditional read switches from A to B, updating A no longer invalidates that memo. Unmounting removes all related edges and empty index entries. The existing lifecycle cleanup in each build still scans the cache. A state flush no longer scans the whole cache.

## Committing a batch

The queues of all targets are detached first, then the updaters run in order. Updates added inside an updater stay for the next batch. After all target values are committed, the readers of the changed targets are merged with the deduplicated owners and ancestors, and each affected memo is marked dirty once.

GlobalState and standalone Bindings no longer clear the cache. A target whose final value is the same does not cause invalidation. `REDRAW` is not promoted to `REBUILD`. Viewport pointer state is invalidated through its existing subscriber hooks and the same owner index, so unrelated memos outside those hooks are kept.

On invalidation, the old entry and its dependencies are kept for the time being, and only cache hits are forbidden. The entry is replaced after a successful render, or removed on unmount. So a panic in an updater or a render cannot bring back a hit on output that was already invalidated. An updater that panics is caught. Its state keeps none of the updates of the batch, and the other states still commit and invalidate. This is not a rollback of the whole batch.

Retired memo props and nodes are released only after the borrow of the StateStore ends. This avoids a borrow panic if a user's destructor reenters.

## Observation and cost

`UiWorkProfile` has two new fields:

- `memo_invalidation_visits`: the number of distinct memos actually visited by each invalidation, after merging.
- `memo_invalidations`: the number of memos that went from reusable to dirty. A memo that is still dirty in a later batch can be visited again, but the transition is not counted twice.

Both numbers also appear in the `state_frame` trace. Invalidation that has already finished when an event ends can be measured together with the event only from an outer `profile_ui_work`.

The cost of a flush depends on the index fan-out of the changed targets and on the affected memos. Index edges can still point to the same ancestor, so they are merged before marking. The price is the extra storage for the reverse indexes, and the cost of maintaining them on a memo miss or an unmount. This batch makes no claim about how much it improves whole-frame or GPU time.

## Acceptance cases

`dependencies/tests.rs` verifies these directly through the build, the state queue and memo rendering:

- Different slots of one owner, GlobalState and standalone Bindings do not affect unrelated readers.
- Two targets in one batch that share a consumer visit and invalidate it only once after the commit.
- With 256 memos and one updated target, there is 1 invalidation visit, and the next build has 255 memo hits.
- Conditional dependencies and prop changes, dependencies of a cached child reaching its ancestors, and an owner that does not read its state.
- Unmounting clears the indexes, remounting does not reuse the old target, and an old setter does not affect the new slot.
- No effective change, REDRAW-only updates, panics in an updater or a render, and the identity of Binding props.
- Invalidation of pointer state subscribers, and a retired props destructor that can read the StateStore.

These verify the amount of work and the behavior. They are not latency benchmarks. The existing queue tests still verify FIFO order, fixed snapshots, old callbacks, updates added during a commit and event notifications.

## Scope

This batch improves only the invalidation of the existing `render_memoized_component`. When C was finished, an ordinary `#[component]` did not use memo automatically. D later added the regular component path, props comparison and context dependencies. See [Component memo](../component/MEMO.md). The tests of C and the historical numbers below do not stand for the acceptance of D.

## Verification of this work (2026-09-20)

These results include the A+B changes that were already in the working tree, and the changes of C:

- `cargo test --workspace --lib --bins --all-features`: 1,887 passed, 0 failed, 102 ignored. C added 15 regression tests.
- `cargo check --workspace --all-targets --all-features`: 0 warnings, 0 errors.
- `cargo check -p examples --target wasm32-unknown-unknown --all-features`: 0 warnings, 0 errors.
- `cargo test -p rfgui-components --test retained_controls -- --ignored --nocapture`: passed on Apple M5 with Metal. 15 controls × Legacy/RetainedAuto × 2 DPR × 9 frames = 540 frames, verifying state changes, pixels and backing reuse. The other ignored GPU tests were not part of this run.

The GPU control regression verifies the shared state path. The direct evidence for precise memo invalidation and fewer renders comes from the dependency tests above. Neither can stand in for the other.
