# State → build → render: A + B

> The Legacy renderer was removed in 129e982. The Legacy numbers, the renderer selector and any mention of "both renderers" below are records from that time. Only RetainedAuto is left.

Scope: starting from the previous version `ddb7925`, add observation of the front-end stages, remove duplicate reconciliation, and narrow what incremental updates do to carry scroll offsets over. State snapshots and batching, the memo invalidation policy, layout dirty refresh and renderer authority keep their existing semantics.

## Where to observe

Turn on the existing `trace_render_time`, and the render trace lists:

- `state_frame`: entering the state boundary of the frame, including the flush of queues that are still pending.
- `rsx_build`: App build and build bookkeeping. `unwrap` is a detail inside it and is not added to the total again.
- `scene_update`: reconciliation, placement check and application, patch translation, incremental or cold commit, and synchronization of focus and pre-layout animations.
- The existing stages: layout, resource freeze, property sync, graph build, compile, execute, and submit/present.

`Viewport::frontend_profile()` returns the front-end intervals and work counts of the most recent attempt. The ten existing fields of `renderer_performance_sample()` still cover the renderer only, and their meaning has not changed. The native window performance output additionally prints `frontend_ms=[total,state,build,scene]`, which can be compared with the existing `wall_ms`. When `render_rsx` is called directly, the caller has already built the RSX, so `rsx_build_ms` is zero for that entry point.

Details are recorded during tracing, in unit tests, with `renderer-test-support`, or inside an explicit `ui::profile_ui_work(|| ...)` scope. When recording is off, the per-node timers are not read, and only a cheap enabled check remains. An outer scope can cover the event flush, build and render. A nested scope returns the accumulated observations of the outer scope. The Viewport subtracts a snapshot taken on entry, so numbers from the previous frame do not leak into this one.

`UiWorkProfile` records the state targets, actions and changed targets actually processed, component renders, memo hits, unwrap visits, reconcile calls, visits and shared bailouts, patches, FiberWork, and the visits made to save and restore scroll offsets. It does not represent GPU execution time, and it does not represent the amount of heap allocation.

A flush that already finished at the end of an event batch does not belong to the `state_frame` of the next frame. To measure the total cost from event to screen, put the event inside an explicit observation scope too. For timers of the same kind in a recursive unwrap, only the outermost one counts, so time is not added twice.

The front-end trace is frozen before the renderer starts. The renderer trace is completed in the submit/present stage. The hover/redraw scheduling after present, and the host event loop itself, are not part of the total of this trace.

## One reconciliation

When the previous tree and the new tree share the same `Rc`, the diff is skipped. In every other case `reconcile_multi` is called exactly once. There is no whole-tree `PartialEq` beforehand, and a failed placement check does not cause a second diff.

The same root-relative patches first go to placement for validation. If placement does not take them, they go unchanged to the incremental translator. Root reordering and structural changes go through the general translator. Placement only accepts a set in which every patch is a style update that is safe to apply, and it keeps the Fragment path conversion.

An empty patch result also accepts the new tree as the snapshot of the previous frame, so later redraws can skip the comparison by that tree's pointer.

## Limits of carrying scroll offsets over

- Pure reordering, insertion, native text changes, and props that are guaranteed not to replace child nodes do not save the scroll offsets of the whole scene.
- Delete and ReplaceRoots save only the removed subtrees.
- Earlier work may have changed the index of a ReplaceNode, so the subtree of its parent is saved to be safe. Overlapping ranges are deduplicated.
- ReplaceAllRoots saves the whole set of roots.
- `ElementTrait::prop_preserves_child_identity` is the apply/reset contract that a host declares. It is conservative by default. Updates to the loading/error of Image and SVG still save the subtree of that host. An unknown host is never mistaken for one that makes no structural change.
- Restoring looks up only the saved scroll owners with a nonzero offset, and finds them through the arena's stable-id index. Ordinary updates do not walk unrelated subtrees.
- When an incremental update partly fails, the saved data carries over to cold recovery, so the scroll offset of a node that was already deleted does not disappear in the second save.

This does not change the existing stable-id semantics of scroll inheritance. A full cold rebuild still uses the existing path that saves and restores the whole tree.

## Reproducing the CPU baseline

```sh
cargo test -p rfgui --test frontend_pipeline_bench -- --ignored --nocapture --test-threads=1
```

Run it alone, without trace and without `renderer-test-support`. In this scene an App builds 128/512/2048 Rows through real rsx and components. Each update changes the App's state so that the value of the last Row changes. After 30 warm-up updates, 200 are sampled. The timing covers the setter, the pending flush, App build, expansion, reconcile, arena commit, and the return of the headless frame.

This benchmark has no surface and does not include paint, GPU or present. Since 0.2.0-beta.2 a frame without a surface is laid out, so the times now include layout, which those below do not. It is for checking front-end improvements, and it must not be used to claim a faster full frame or GPU.

## Results of this round (2026-09-20)
The baseline is `ddb7925`, compared with the A + B changes of this round. The tests ran on the same Apple M5 computer with the same Cargo test profile, without trace or renderer-test-support. The versions before and after the change each ran 5 rounds in interleaved order, never at the same time as compilation or GPU tests. Each round warmed up 30 times and measured 200 times per size. The table shows the median of the per-round p50/p95 values, not percentiles computed over the pooled samples.
| Rows | p50 before (ms) | p50 after (ms) | p50 reduction | p95 before (ms) | p95 after (ms) |
|---:|---:|---:|---:|---:|---:|
| 128 | 0.117917 | 0.093875 | 20.39% | 0.135250 | 0.105292 |
| 512 | 0.455375 | 0.354958 | 22.05% | 0.509417 | 0.394000 |
| 2048 | 1.851666 | 1.440541 | 22.20% | 2.081583 | 1.599875 |

This is the front-end CPU improvement of the given scene. It cannot be extrapolated to a speedup for all pages or for full GPU frames.

- `cargo test --workspace --lib --bins --all-features`: 1,872 passed, 102 ignored; 13 tests added.
- `cargo check --workspace --all-targets --all-features`: 0 warnings, 0 errors.
- `cargo check -p examples --target wasm32-unknown-unknown --all-features`: 0 warnings, 0 errors.
- `cargo test -p rfgui-components --test retained_controls -- --ignored --nocapture`: actually ran and passed on Apple M5/Metal, 15 controls × 2 renderer modes × 2 DPR × 9 frames = 540 frames, including checks of pixels, state updates and backing reuse. This does not claim that all the other ignored GPU tests were run.

The added regressions cover: the actual work counts of the queue, nested timing that is not counted twice, scope recovery after a panic, an ordinary update that diffs only once and does not carry scroll offsets, Fragment placement, root reordering, moves across parents, replacement of the Image/SVG loading slot, replacement of the whole set of roots, cold recovery after a partly failed incremental update, the later pointer bailout for the same new tree, and no leftover observation data between App and direct render.

## Follow-up C: state dependency index

C changed memo invalidation to a reverse index per target, with marks that deduplicate within each batch. For the lifecycle, observation and where it applies, see [State dependencies](../../ui/state/DEPENDENCIES.md). The CPU comparison and test counts above are records from the time of A + B, not latency measurements of C.

## Follow-up D: memo for ordinary components

D connected the production component expansion path to the memo of C, and added the children/context checks and `#[component(no_memo)]`. For the semantics, the limits and the separate comparison record of D, see [Component memo](../../ui/component/MEMO.md).

## E: dirty observation and reuse of measure results

This batch builds on the uncommitted working tree of A to D above, and keeps Legacy and RetainedAuto. It adds no dependency, and it does not change the renderer selector or cache authority.

### Behavior in place

- `NodeArena::refresh_subtree_dirty_cache` uses the subtree mutation revision to reuse dirty flags and placement metadata it has already observed. A proof is made only when the host declares itself trackable, its descendants qualify too, and the parent/child links agree. A custom host is observed again every time by default. When the revision saturates, observation goes back to node by node.
- The existing mutable borrows and topology APIs used by props, events, animation, layout and resource sync advance the mutation revision. Clearing arena dirty flags and clearing the bookkeeping of native Element/Text invalidate the dirty proof separately. A clear is not mistaken for new paint content, and it does not consume the render-change journal early.
- Element, Text, TextArea, Image and Svg use this contract. Text stays under live observation while read-only preparation has yet to fill the shared OnceCell. External resources of Image/Svg still enter the arena at the existing frame synchronization boundary.
- When axis and non-axis layouts measure ordinary children, they first check whether the existing native measure result is still valid. Clean siblings avoid a full measure call. Axis layout still clears assigned dimensions through a tracked mutable borrow. A child is measured again when the proposal, the parent's size for percentages, the font, or layout dirty in a descendant changes. The dedicated ownership flow of the inline IFC is kept.
- The existing root box-model cache now appends directly to the existing output buffer, instead of first copying into a temporary Vec. This creates no new source of cross-frame geometry validity. Hit-test, clip, scroll and IME keep their existing invalidation rules.

### Actual work and full-frame observation

`ui::profile_ui_work` now also reports dirty observations and subtree reuses, native measure calls and measure reuses, place calls, box-model reads and reused snapshots, dirty-clear visits, and render-change observations. These count actual entries. A measure call includes calls that return right after entry, so it does not equal the number of text shaping runs. The layout trace lists layout work separately. The front-end profile still ends before layout.

To reproduce:

```sh
cargo test -p rfgui --test frame_pipeline_bench --features renderer-test-support -- --ignored --nocapture --test-threads=1
```

The benchmark covers the Binding update and flush, RSX construction, reconcile, layout, paint and submit. `cpu_p50_ms` is the CPU wall time of the caller, including test observation and allocation of the offscreen target. `completed_p50_ms` also waits for the GPU to finish. Neither is a GPU timestamp, and neither includes window present. The ten renderer CPU phases keep their existing definitions. The text case is a text update driven by State. Native input and IME have the separate GPU regressions listed below.

2026-09-20, Apple M5/Metal, rustc 1.98.1, Cargo test profile (opt-level=1). The same observation code was compiled into the versions before and after the change. Each ran five rounds in interleaved order, with no compilation or other tests running during measurement. Each group has 20 warm-up and 60 measured frames, and the table shows the median of the five p50 values. All numbers apply only to this offscreen list scene with observation on.

| Renderer | Update | Rows | CPU before → after (ms) | GPU completion wall before → after (ms) | Layout before → after (ms) |
|---|---|---:|---:|---:|---:|
| Legacy | Color | 128 | 0.4239 → 0.4163 | 0.7299 → 0.7095 | 0.0242 → 0.0229 |
| RetainedAuto | Color | 128 | 0.5695 → 0.5771 | 0.8948 → 0.9178 | 0.0239 → 0.0229 |
| Legacy | Text | 128 | 0.7341 → 0.7166 | 1.0429 → 1.0135 | 0.2863 → 0.2825 |
| RetainedAuto | Text | 128 | 0.9098 → 0.9027 | 1.2625 → 1.2577 | 0.2815 → 0.2801 |
| Legacy | Scroll | 128 | 0.6199 → 0.6232 | 0.9159 → 0.9183 | 0.0411 → 0.0401 |
| RetainedAuto | Scroll | 128 | 1.0056 → 0.9964 | 1.4003 → 1.3862 | 0.0414 → 0.0403 |
| Legacy | Local width | 128 | 0.7225 → 0.7101 | 1.0219 → 1.0133 | 0.2808 → 0.2797 |
| RetainedAuto | Local width | 128 | 0.9219 → 0.9045 | 1.2744 → 1.2598 | 0.2831 → 0.2786 |
| Legacy | Color | 512 | 0.8772 → 0.8622 | 1.1600 → 1.1570 | 0.0867 → 0.0816 |
| RetainedAuto | Color | 512 | 1.3054 → 1.2869 | 1.6611 → 1.6324 | 0.0883 → 0.0808 |
| Legacy | Text | 512 | 2.1178 → 2.0869 | 2.4312 → 2.5590 | 1.1875 → 1.1722 |
| RetainedAuto | Text | 512 | 2.6210 → 2.6047 | 3.1505 → 3.1386 | 1.1790 → 1.1825 |
| Legacy | Scroll | 512 | 1.2239 → 1.1925 | 1.5680 → 1.5365 | 0.1644 → 0.1593 |
| RetainedAuto | Scroll | 512 | 1.9588 → 1.9258 | 2.4297 → 2.4019 | 0.1644 → 0.1605 |
| Legacy | Local width | 512 | 2.1010 → 2.0907 | 2.5321 → 2.4369 | 1.1728 → 1.1727 |
| RetainedAuto | Local width | 512 | 2.6330 → 2.5961 | 3.1613 → 3.1254 | 1.1815 → 1.1705 |

Work per frame in the 512-row scene:

| Update | Dirty observations before → after (Legacy/RetainedAuto) | Measure calls before → after | Reused measures |
|---|---:|---:|---:|
| Color | 2050 → 530/514 | 0 → 0 | 0 |
| Text | 2050 → 1539/1539 | 513 → 2 | 511 |
| Scroll | 2050 → 1025/1025 | 0 → 0 | 0 |
| Local width | 2050 → 1539/1539 | 513 → 2 | 511 |

The work clearly went down, but the full CPU frame changed by only about -1.3% to +2.6% (positive is an improvement), and the GPU completion wall time did not get consistently faster either. These small latency differences may include measurement noise. This batch does not claim a large speedup of the full frame. This list still has 513 place calls, 1025 box-model reads, 2050 dirty-clear visits and 1025 render-change observations per frame. The parent solver, placement, dirty clearing, property sync and paint still do whole-tree work, so updates are not yet O(changed nodes) end to end.

### Verification and limits

- Workspace lib/bins all-features: 1,911 passed, 102 ignored. E added 10 tests, covering unknown/shared hosts, dirty consumption, journal retention, moves and removals, inconsistent links, panic recovery, revision saturation, local text, color, percentage sizes and fonts.
- Native workspace all-targets/all-features, and examples wasm32 all-features: both 0 warnings, 0 errors.
- Full-frame benchmark: 16 scene groups × 80 frames × 2 versions × 5 rounds = 12,800 real GPU frames. All four updates change the picture. Within each version, the pixels of Legacy and RetainedAuto match. In addition, 32 outputs were saved, and they are byte-for-byte identical before and after the change.
- `retained_controls`: 15 controls × 2 modes × 2 DPR × 9 frames = 540 frames passed.
- On a real GPU, `native_single_viewport_text_area_caret_selection_ime_{artifact,legacy}`: 2 tests, 48 frames passed; `native_text_area_ime_event_lifecycle_stays_retained`: 1 test, 132 frames passed. Both renderers and DPR=1/2 were run.
- An extra diagnostic of dense Flex shrinking still fails: with 128 rows squeezed into a height of 400px, Legacy and RetainedAuto differ in 198,372 bytes. The version before the change and the E version both reproduce the same count. This is not a gate that E passed, and it was neither fixed nor waived. Run the benchmark above with `RFGUI_BENCH_FLEX=1 RFGUI_BENCH_SAMPLES=2` to reproduce it, and it reports a failure. The formal comparison uses a scrollable Flow list.

Local evidence: `/tmp/rfgui-e-comparison.json`, `/tmp/rfgui-e-{before,after}-round-{0..4}.log`, `/tmp/rfgui-e-{before,after}-pixels/`, `/tmp/rfgui-e-workspace-final.log`, `/tmp/rfgui-e-{native,wasm}-check.log`, `/tmp/rfgui-e-gpu-{controls,textarea,ime}.log`, `/tmp/rfgui-e-{before,after}-flex.log`. These paths are local output of this round, not fixed benchmark results in the repository.

## F0: causes of invalidation and detailed costs (2026-09-20)

F0 finished the observation and the diagnosis. This batch did not change the layout reuse conditions, dirty propagation, the renderer selector or cache authority. This section is the record from before F1 was implemented; see the next section for the results of F1. The diagnostic data comes from the actual measure, place, IFC and sync entry points, and candidate counts are not treated as successful reuse.

### Entry point and what the numbers mean

`renderer-test-support` provides `Viewport::set_renderer_diagnostics_for_test(true)`. The `RendererTestFrame::diagnostics` of a successful offscreen frame contains:

- `phases_ms`: intervals such as measure, place and box models, including their nested work.
- `exclusive_ms`: uses the layout timing stack and subtracts observed child scopes, to separate the axis solver, IFC collection/candidate/geometry/install, dirty clear, property sync, generation sync, change capture and other work.
- `counts`: actual size reassignments, placement returns and executions, the reasons for dirty and input changes, the reasons for rebuilding an IFC plan, and the existing reuse counts of property, generation, recording and planning.

It is off by default. The per-node scopes then do not read the clock and do not build the diagnostic output vectors, but the enabled check still costs something. The scope restores the enabled state, including on the panic path. The layout profile used to be reset after measure finished, which lost the measure reasons. It is now reset when a layout pass starts and taken out after box models finish. This keeps the data of the current pass and stops the next pass from inheriting it.

Intervals that include nested work cannot be added to the exclusive details, and the p50 values of the fields cannot be added up as the total time of a frame. Code outside any scope and part of the observation cost are still unattributed. `axis_solve` is the time of the solver function minus observed child scopes, not pure math time. Placement and IFC reasons may overlap. `assignment_dirty_previously_clean` only looks at the node's own placement/paint flags and does not guarantee that its descendants are clean. `assignment_dirty_same_placed_size` observes bitwise equality per axis. It cannot be used directly as proof that a transition, a percentage size or IFC content is reusable.

`ifc_measure_full` means that the geometry/plan was built again. It must not be read as text being shaped again. `ifc_candidate_calls` includes cache lookup and package distribution. Only `ifc_candidate_rebuilt` is a miss of the underlying IFC context cache for that candidate. This benchmark switches between two values, and both are cached after warm-up, so it says nothing about the shaping cost of a string entered for the first time.

To reproduce:

```sh
RFGUI_BENCH_DIAGNOSTICS=1 RFGUI_BENCH_IDLE=1 RFGUI_BENCH_SAMPLES=60 \
  cargo test -p rfgui --test frame_pipeline_bench --features renderer-test-support \
  -- --ignored --nocapture --test-threads=1
```

To turn the diagnostics off, remove `RFGUI_BENCH_DIAGNOSTICS`. Do not set it to `0`, because the switch only checks whether the variable exists. `RFGUI_BENCH_IDLE=1` adds a scene where the state still toggles but the output RSX does not change, which is not the same as a fully idle host. The existing `RFGUI_PROFILE_PAINT=1` can additionally list the details of the retained build. Run it separately, and do not use timings taken while printing per-frame data as a formal performance baseline.

### Confirmed propagation of invalidation

A 512-row Flow list, with a local text or local width update:

1. The parent's measure runs the axis solver once. E lets the 511 clean siblings reuse their measure results, but still clears `layout_assigned_width/height`, as the existing semantics require (`layout/measure.rs::measure_child_if_needed`, `element/layout_trait.rs::clear_measure_assignment`).
2. The parent's place assigns the sizes again. All 512 assignments equal the sizes already placed. `set_layout_width/height` compares against the assignment Option, which has been cleared, so it calls `mark_place_dirty`.
3. `element/impl_core.rs::mark_place_dirty` marks placement, paint and composite together. The 511 siblings therefore fail the paint-clean check of the IFC.
4. `run_inline_ifc_root_after_place` rebuilds these 511 plans, which could have been kept. With the changed row, that makes 512 candidate updates and IFC installs per frame. Property sync observes the whole tree of 1,025 nodes, and generation observation reuses nothing.

This path holds for both Legacy and RetainedAuto. E already avoids most measure calls, but it does not remove the paint invalidation caused by the assignment bookkeeping that follows. Skipping all dirty marks just because the sizes are equal is still unsafe. The validity of text, font, paint, clip, transition, resource generation and so on must each be kept separately.

Actual work per measured frame, 512 rows, RetainedAuto:

| Update | Measure calls | Place executed | Clean returns | Same-size reassignments | IFC installs/plans kept | Plan rebuilds caused by paint dirty | Property observed/reused |
|---|---:|---:|---:|---:|---:|---:|---:|
| Color | 0 | 2 | 511 | 0 | 1/0 | 1 | 514/511 |
| Text | 2 | 513 | 0 | 512 | 512/0 | 511 | 1025/0 |
| Scroll | 0 | 513 | 0 | 0 | 512/512 | 0 | 1025/0 |
| Local width | 2 | 513 | 0 | 512 | 512/0 | 511 | 1025/0 |
| Unchanged output | 0 | 0 | 0 | 0 | 0/0 | 0 | 1/1024 |

Every active scene calls place 513 times, but in the color scene 511 of those calls return immediately, so entry counts cannot all be treated as layout being done again. Flow is excluded by the layout type check of the existing replay, 512 times per frame. This is a condition that is not supported yet. It does not mean that removing the check would make reuse safe. Scrolling really does change the placement input of 512 rows, and it already keeps all IFC plans, so this work must not all be counted as useless relayout. When the output does not change, the root box-model and generation are already reused, but there are still 1,025 dirty-clear visits and 1,025 render-change observations.

### Costs and measurement overhead

Apple M5/Metal, the same Cargo test profile (opt-level=1). Three rounds each with diagnostics off and on, interleaved. Each group has 20 warm-up and 60 measured frames, for 128/512 rows, five updates and two renderers, 9,600 frames in total. No compilation or other tests ran during measurement. The numbers below are the median of the per-round p50 values.

512 rows, RetainedAuto, detailed diagnostics off: full CPU frame, layout, property sync and render build:

| Update | Full CPU (ms) | Layout (ms) | Property sync (ms) | Build (ms) | Full-frame increase with diagnostics on |
|---|---:|---:|---:|---:|---:|
| Color | 1.2381 | 0.0831 | 0.2312 | 0.4384 | 8.3% |
| Text | 2.5500 | 1.1364 | 0.3634 | 0.5326 | 11.9% |
| Scroll | 1.8614 | 0.1564 | 0.3573 | 0.6741 | 12.9% |
| Local width | 2.5515 | 1.1386 | 0.3643 | 0.5445 | 12.3% |
| Unchanged output | 0.4946 | 0.0047 | 0.0404 | 0.1503 | 6.2% |

With diagnostics on, the exclusive time of the axis solver in the text scene is about 0.0049 ms. IFC candidate/geometry/install take about 0.3146/0.3756/0.2669 ms exclusive. The main opportunity is to avoid useless IFC plan work. The 1.1 ms of layout must not all be attributed to the solver because of the name of an entry point. Timing itself adds cost, so these details are only for locating the problem. The speedup of F1 must be measured again with diagnostics off.

A separate paint-detail run (1,600 frames) shows that in the color/scroll scenes with 512 rows, RetainedAuto still spends time in `subtree_recording_key` (about 0.1000/0.1312 ms), `walk_manifest` (about 0.0993/0.1081 ms), and observation of the recording context/capability. When the output does not change, `walk_manifest` takes about 0.0732 ms. These are exclusive numbers with the paint profiler on. They support a later analysis of the recording and observation walks. They do not prove that full-frame raster or GPU time is the same.

In addition, the E binary and the F0 binary with diagnostics off were compared on the original four updates, three interleaved rounds each (7,680 frames). The CPU p50 of the 16 scene groups differs by −0.79% to +1.83%, and all work counts are the same. There is currently no evidence of a significant speedup or regression, and this does not claim that observation costs nothing.

### Scope and acceptance of F1

F1 first separates the temporary clearing and refilling of assignments from real changes of layout output, so that unchanged siblings are not marked paint dirty as well. It keeps every invalidation path for real changes of content, resources and geometry. It does not yet grow into a full Flow placement replay, a renderer rewrite or a new layer of cache.

- In the local text/size scenes above, the IFC plans of the 511 unchanged siblings must really be reused, and the reduction of property/generation observation must be measured. Reducing only the measure calls does not count as done.
- Also verify new strings entered for the first time, changes of line wrapping/intrinsic height, changes of parent size/percentage/font, Flex/Flow axis direction and gap, transition, clip/scroll, insertion and deletion, and resource updates. An equal size must not hide a real paint dirty. Unknown hosts keep the conservative path.
- Compare the pictures of Legacy and RetainedAuto, and rerun TextArea/IME/caret and the existing controls. Performance uses full frames with diagnostics off, over several interleaved rounds. Per-frame observations and GPU completion wall time are reported separately.
- Only after F1, plan F2 by the remaining costs: box models, dirty clear, local journal/property work, and the retained recording walk. The existing pixel difference of dense Flex shrinking is still handled separately, and is neither relaxed nor waived.

### F0 verification

- Workspace lib/bins all-features: 1,914 passed, 102 ignored. Three diagnostic tests were added (the disabled path, recovery of nested scopes after a panic, and the reset across passes with measure reasons kept). Cache misses for new strings are also asserted for real, and miss=0 after warm-up is not used in place of that check.
- Native workspace all-targets/all-features, and examples wasm32 all-features: 0 warnings, 0 errors.
- Three rounds with diagnostics off/on: the existing work counts of the 60 paired scenes are all the same, and the 40 saved pictures match byte for byte. The 32 existing E outputs also match F0 byte for byte. Every run checked that the pixels of Legacy and RetainedAuto match, that the active scenes really change the picture, and that the scene with unchanged output really does not change.
- This time the 540 controls frames and 180 TextArea/IME frames of section E were not rerun, and this does not claim that all ignored GPU tests passed.

Local evidence: `/tmp/rfgui-f0-comparison.json`, `/tmp/rfgui-f0-default-comparison.json`, `/tmp/rfgui-f0-{off,on}-round-{0..2}.log`, `/tmp/rfgui-f0-{off,on}-pixels/`, `/tmp/rfgui-f0-default-{e,f0}-{0..2}.log`, `/tmp/rfgui-f0-paint-detail.log`, `/tmp/rfgui-f0-workspace.log`, `/tmp/rfgui-f0-{native,wasm}-check.log`, `/tmp/rfgui-f0-profile-final.log`. This batch keeps the uncommitted changes of A to E and is not committed yet.

## F1: restoring same-size assignments (2026-09-20)

The implementation of F1 is complete. Its baseline is the uncommitted F0 working tree above. It keeps the changes of A to F0 and is not committed yet. This batch does not extend Flow placement replay, does not change renderer authority or State snapshots, and adds no dependency.

### Reuse conditions and invalidation limits

After `measure_child_if_needed` passes the existing `can_reuse_measure_output` (the proposal, its own layout dirty, and layout dirty in descendants), a native Element that clears its assignment keeps the previous `Option<f32>` of both axes for the moment. Only a node that has been placed before, has no new layout/placement dirty, and has no active layout transition runtime can make this record.

Once the parent's ordinary axis placement has computed the main size and the stretch condition, it first compares the assignment both axes are about to hold with the earlier record. Both axes must be bitwise equal, including `None`/`Some`. Only then is the assignment restored. The existing setters that follow see an unchanged value and do not make an extra call to `mark_place_dirty`. Existing paint dirty is fully kept. Offset, clip, IFC, descendant dirty and the placement entry are still checked as usual.

The record can be used only once. An actual measure, an ordinary place or the existing Flex replay discards it. New layout/placement dirty or a transition runtime refuses the restore. Removing cross stretch, switching axes and different sizes all go back to the original invalidation path of the setters. Unknown hosts do not make a record. The record only describes where an assignment that measure removed for the moment came from. It is not a new geometry or paint cache.

The new count `assignment_restores` means that the complete two-axis assignment of one node was restored. It does not mean that painting of the whole subtree was skipped. Unchanged siblings keep their IFC plan at the existing early return of place. They do not increase `inline_ifc_root_install_reuse_calls`, because they never need to enter install again.

Work per measured frame, 512 rows, local text/local width update:

| Work | F0 | F1 |
|---|---:|---:|
| Measure calls/reuses | 2/511 | 2/511 |
| Assignments restored | 0 | 511 |
| New dirty from assignment | 512 | 1 |
| Place entry calls | 513 | 513 |
| Place executed/clean returns | 513/0 | 2/511 |
| IFC candidates/installs | 512/512 | 1/1 |
| Sibling plans rebuilt because of paint dirty | 511 | 0 |
| RetainedAuto property observed/reused | 1025/0 | 514/511 |
| RetainedAuto generation observations reused | 0 | 511 |
| Legacy property observed/reused | 1025/0 | 530/495 |
| Legacy generation observations reused | 0 | 495 |

There is still whole-tree work: 1,025 box-model reads, 2,050 dirty-clear visits and 1,025 render-change observations per frame. F1 does not claim that updates are now O(changed nodes) end to end.

### Full-frame comparison

Apple M5/Metal, Cargo test profile (opt-level=1). F0 and F1 each ran five interleaved rounds with detailed diagnostics and the paint profiler off, and no compilation or other tests ran during measurement. 128/512 rows × five updates × two renderers, with 20 warm-up and 60 measured frames per group, 16,000 GPU frames in total. The numbers below are the median of the per-round p50 values. CPU includes the State update, build, layout, render, submit and the cost of the offscreen test. Completed also waits for the GPU to finish. Neither is a GPU timestamp or a window present.

| Renderer | Update | Rows | CPU F0 → F1 (ms) | CPU reduction | GPU completion wall F0 → F1 (ms) | Layout F0 → F1 (ms) |
|---|---|---:|---:|---:|---:|---:|
| Legacy | Text | 128 | 0.7405 → 0.4505 | 39.2% | 1.0226 → 0.7304 | 0.2935 → 0.0360 |
| RetainedAuto | Text | 128 | 0.9329 → 0.6080 | 34.8% | 1.2541 → 0.9157 | 0.2954 → 0.0359 |
| Legacy | Local width | 128 | 0.7394 → 0.4487 | 39.3% | 1.0197 → 0.7295 | 0.2920 → 0.0345 |
| RetainedAuto | Local width | 128 | 0.9400 → 0.6190 | 34.2% | 1.2576 → 0.9242 | 0.2951 → 0.0344 |
| Legacy | Text | 512 | 2.1209 → 0.9117 | 57.0% | 2.5926 → 1.1762 | 1.1935 → 0.1162 |
| RetainedAuto | Text | 512 | 2.6736 → 1.3520 | 49.4% | 3.2011 → 1.6867 | 1.2029 → 0.1179 |
| Legacy | Local width | 512 | 2.1206 → 0.9135 | 56.9% | 2.4359 → 1.1815 | 1.1894 → 0.1162 |
| RetainedAuto | Local width | 512 | 2.6914 → 1.3576 | 49.6% | 3.2237 → 1.6909 | 1.2059 → 0.1170 |

In the color, scroll and unchanged-output scenes, CPU time changed by about −1.1% to +1.0% (change in time taken), with no clear difference. In the text scene with 512 rows on RetainedAuto, property sync went from about 0.3687 to 0.2483 ms, and build from about 0.5759 to 0.4723 ms. Less paint invalidation of siblings also reduces the sync work that follows. The benefit is limited to these list scenes. A benchmark that switches between two values after warm-up does not represent the shaping cost of text that is new.

### Verification, and diagnostics that still fail

- Workspace lib/bins all-features: 1,919 passed, 102 ignored. Five unit regressions were added. They cover comparison of the complete assignment, removing stretch/switching axes/changing size, keeping paint dirty, transition/new layout dirty, repeated measure and the single-use record, and that a really new string rebuilds the IFC of only the changed row.
- Native workspace all-targets/all-features, and examples wasm32 all-features: 0 warnings, 0 errors.
- Every run of the formal benchmark checks that the pixels of Legacy and RetainedAuto match. The 40 saved F0/F1 outputs are byte-for-byte identical. A separate round of 1,600 frames with detailed diagnostics confirmed the work counts above. That round is not part of the performance comparison.
- The new `layout_assignment_regression::incremental_assignment_matches_cold_geometry_and_pixels` actually ran and passed 896 GPU frames: Flow/Flex × row/column, DPR=1/2, and seven updates (new text, line wrapping and intrinsic height, parent size and percentage, font, paint, insertion and deletion, and toggling stretch). Each step confirms, separately for Legacy and RetainedAuto, that the incremental picture matches byte for byte a picture built from scratch by the same renderer. This does not mean that the two renderers match each other in all the extra scenes.
- `retained_controls`: 540 frames passed. TextArea caret/selection/IME: 48 frames passed. IME lifecycle: 132 frames passed. The existing resource slot/unknown host/transition regressions are also part of the workspace unit tests. This batch added no GPU tests for asynchronous resources.
- The new separate diagnostic `intrinsic_assignment_renderer_parity` still fails: with Flow row, auto intrinsic width and stretch, the first picture differs in 352 bytes at DPR=1. A separately named test binary built from the original F0 files also gives 352 bytes in the same initial scene, and at that point no assignment restore has happened yet. The test keeps the real failure. It does not ignore the difference, set a tolerance, or waive it through a renderer fallback.
- The existing dense Flex diagnostic was also rerun: F0 and F1 both differ in 198,372 bytes. These two items are unsolved renderer parity problems and are not counted as passed. F1 did not complete all renderer parity acceptance.

To reproduce the added verification:

```sh
cargo test -p rfgui --test layout_assignment_regression --features renderer-test-support \
  incremental_assignment_matches_cold_geometry_and_pixels -- --ignored --nocapture --test-threads=1
# Separate renderer parity diagnostic that currently fails:
cargo test -p rfgui --test layout_assignment_regression --features renderer-test-support \
  intrinsic_assignment_renderer_parity -- --ignored --nocapture --test-threads=1
```

Follow-up (2026-10-11): neither of the two renderer parity differences above reproduces any more. The 896 frames of `intrinsic_assignment_renderer_parity` match byte for byte. The color, text and size cases of dense Flex also match byte for byte. The only failures left are because the rows are squeezed so far that scrolling or changing the text does not change any pixel. This diagnostic was deleted while preparing to retire Legacy, so the second command above can no longer be run.

The next step is still F2, with box models, dirty clear and local journal/property work, but its first narrow scope should be chosen by the costs that remain after F1. The two renderer parity problems are fixed separately and are not treated as accepted. F1 does not extend into these later changes.

Local evidence: `/tmp/rfgui-f1-comparison.json`, `/tmp/rfgui-f1-{before,after}-round-{0..4}.log`, `/tmp/rfgui-f1-{before,after}-pixels/`, `/tmp/rfgui-f1-diagnostics.log`, `/tmp/rfgui-f1-cold-regression.log`, `/tmp/rfgui-f1-gpu-{controls,textarea,ime}.log`, `/tmp/rfgui-f1-{reference,intrinsic}-parity.log`, `/tmp/rfgui-f1-reference-unique-build.{jsonl,log}`, `/tmp/rfgui-f1-{before,after}-flex.log`, `/tmp/rfgui-f1-workspace-final.log`, `/tmp/rfgui-f1-{native,wasm}-check-final.log`.
