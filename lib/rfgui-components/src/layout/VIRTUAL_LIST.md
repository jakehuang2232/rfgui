# F11 Virtualized layout

## F11.1 How it was measured

A vertical list with fixed sizes is used to compare the first frame, scrolling, direct jumps and shrinking data. The tests run through the real `App::build`, RSX reconciliation, NodeArena and layout. In tests without a GPU, `renderer-test-support` lets the test run one layout explicitly. Scroll positions and actual pixels are also verified with native offscreen GPU rendering.

The [integration tests](../../tests/virtual_list.rs) use logical pixels, with a width of 160, a height of 100 and a row height of 20. Each row has one container and one leaf node. The control group uses the same builder function and container, but preloads all rows, so that only the number of rows built differs. The table shows what was observed on the first load.

| Items | Extra rows per side | Row builder calls | Live nodes | measure | place |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | All | 100 | 202 | 202 | 202 |
| 1,000 | All | 1,000 | 2,002 | 2,002 | 2,002 |
| 100 | 2 | 7 | 16 | 16 | 16 |
| 10,000 | 2 | 7 | 16 | 16 | 16 |
| 100,000 | 2 | 7 | 16 | 16 | 16 |

When the list of 100,000 items jumps to scroll position 1,000,003, there is one partly visible row at the top of the window and one at the bottom. Rows 49,998 to 50,007 are built, with 22 live nodes in total. In 50 consecutive jumps to the start of a row, each jump builds 9 rows and has 20 live nodes. These numbers describe the work for this test tree. The actual number of nodes per row and the cost of building them depend on the caller. The memory of a whole app and the frame rate on a real device were not measured.

## F11.2 VirtualList with a fixed row height

The [example](../../../../examples/examples/virtual_list.rs) uses the same list in the native and Web runners. It generates the labels of 100,000 items on demand from their index.

```rust
use rfgui::{ui::{rsx, RsxNode}, view::Text};
use rfgui_components::{VirtualList, VirtualRowBuilder};
use std::rc::Rc;

fn records() -> RsxNode {
    let row: VirtualRowBuilder = Rc::new(|index| {
        rsx! { <Text>{format!("Record {}", index + 1)}</Text> }
    });
    rsx! {
        <VirtualList item_count={100_000} row_height={40.}
            height={520.} overscan={2} render_row={row}/>
    }
}
```

- `height` and `row_height` are in logical pixels. The window height must be finite and non-negative, and the row height must be finite and positive. The content of your rows should fit the fixed row height. When the size of the parent changes, the caller should update `height`.
- `render_row` receives an index that starts at zero. It can capture a shared data source, so the data does not have to be copied each time the list is built. Each row has its own component scope, so you can use hooks inside a row.
- `overscan` defaults to 2 rows on each side. The number of rows built at a time is at most the visible height divided by the row height, rounded up, plus 1, plus the extra rows on both sides. It never exceeds the number of items. If the height or the item count is zero, no rows are built.
- The scroll container holds one content node that stands for the full height. Each mounted row is positioned in content coordinates, and the existing scroll container applies the scroll offset to all of them. Do not subtract the offset from a row's position again.
- `VerticalScrollWindow` records the range of scroll positions that the mounted content covers completely. Moving within that range reuses the mounted rows. Moving beyond it updates a binding of the owning Viewport. If components have already been built for the frame when an animation is sampled, painting and hit testing are first limited to the existing range, and the next commit adds the new rows. The wheel, dragging and scrolling from code share the same process.
- Rows use their index as the key by default. If items can be inserted or sorted, pass the `row_key` described below. The semantic tree currently contains only the mounted rows.

### Acceptance results

- Incremental commits and full rebuilds both passed checks of scroll position and pointer hits at the start, the middle, the end and back at the top. Isolation between two windows while dragging the scrollbar, reversing the scroll, zero overscan, and clearing and growing the list again were also verified.
- The Apple M5 Metal offscreen tests check alternating red and blue rows at 160 × 100 and DPR 1. After a direct jump, pixels inside and at the edge of each row are compared. For wheel animation, each sampled frame is checked line by line for blanks, and the final position is confirmed to be 333 pixels.
- The native demo was compiled on macOS. The example passed cross-compilation checks for Windows, WASM and reduced ARM64 and x86_64 Linux. The library passed compilation checks for iOS and Android ARM64. `rfgui-platform` has no mobile host at present. Nothing was deployed to a phone or an embedded device.

## F11.3 DynamicVirtualList with a dynamic row height

`DynamicVirtualList` lets the layout engine measure each row at the available width. Add `--dynamic` to the desktop example to see 100,000 items of single-line and multi-line text. The Web example uses dynamic row heights by default.

```rust
use rfgui::{ui::{rsx, RsxNode}, view::Text};
use rfgui_components::{DynamicVirtualList, VirtualRowBuilder, VirtualRowKey};
use std::rc::Rc;

fn messages(data: Rc<[(u64, String)]>, revision: u64) -> RsxNode {
    let count = data.len();
    let records = data.clone();
    let key: VirtualRowKey = Rc::new(move |i| records[i].0);
    let row: VirtualRowBuilder = Rc::new(move |i| {
        rsx! { <Text>{data[i].1.clone()}</Text> }
    });
    rsx! {
        <DynamicVirtualList item_count={count} estimated_row_height={32.}
            height={520.} row_key={key} revision={revision} render_row={row}/>
    }
}
```

- `estimated_row_height` must be finite and at least 1, in logical pixels. The minimum height of a row is 1. Rows that have not been measured use the estimate, so the scrollbar length and the position of a jump may shift as rows are measured.
- Each list instance keeps the difference between measured and estimated heights in a sparse Fenwick tree. Updating it, looking up a cumulative height and finding an index from a position all take O(log N). Only the current range has mounted nodes. The cache grows with the range that has been measured, up to O(N) in the worst case.
- The height cache is rebuilt when the available width, the item count, the estimate or `revision` changes. Heights are recorded by index, so update `revision` if you reorder items or change content that is not mounted. This does not reset the state of rows that stay mounted with the same key.
- When a row above the visible area grows, the index of the topmost visible row and the offset within it stay the same. If the list was scrolled to the bottom, it stays aligned to the bottom as the last rows are measured. The height of skipped rows counts toward the layout position of the mounted rows, so painting and pointer hits share the same coordinates.
- If the first estimate is too large, the mounted rows may not fill the view for a moment. The list uses the average measured row height of that area to estimate how many rows are missing and adds them in later commits. If heights vary a lot, this may take several updates.

The [dynamic row height tests](../../tests/virtual_list/dynamic.rs) check line wrapping, cache invalidation, the boundaries at both ends and hit positions. The Metal offscreen test adds 37 pixels above index 50, then confirms that the same row is still cut off by 7 pixels at the top of the view. It also checks the pixels after a jump to index 50,000.

## F11.4 Data identity and isolated state

Both the fixed and the dynamic list accept `row_key`, which returns a stable `u64` identifier that is unique within the list. At run time, only the mounted rows are checked for duplicates, so the whole data set is not walked. Without it, the index is the identifier, which suits data with a fixed order.

The [identity and isolation tests](../../tests/virtual_list/identity.rs) verify that after inserting and reordering, an item that stays mounted keeps its node, hook state and focus. Deleting a row or scrolling it out of the mounted range unmounts it and invalidates its old bindings. Mounting it again creates new state, so keep values that must survive unmounting in your data model. Different Viewports manage row state separately, even with the same keys.

## F11.5 Keyboard, focus and accessibility

In both lists, the container receives Tab focus. The up and down arrows move by one row, and Home and End go to the start and the end. Page Up and Page Down move by the visible height divided by the fixed or estimated row height, rounded down, and by at least one row. Composition, keys with modifiers and keys for child controls take their usual input path.

- The container remembers the current index. Navigation first builds a range that contains the target row, then scrolls it into view using its actual height. A row taller than the visible area is aligned to the top.
- The wheel can scroll the current row out of the mounted range. Focus then stays on the container, and the semantic tree drops the `active_descendant` that is no longer valid. Keyboard navigation can mount the target again. The pointer and reactivating the window keep the current scroll position, and an active row that is still mounted stays in the semantic tree. The container records its navigation position by index, while component state inside a row follows `row_key`.
- Only mounted rows have semantic nodes. Each row provides its position, starting at 1, and the full item count. On the Web these become `aria-posinset`, `aria-setsize` and `aria-level`. AccessKit puts the total on the container, and positions and levels are converted to start at 0. See the [semantic tree contract](../../../../src/view/viewport/SEMANTICS.md).

## F11.6 TreeView and Select

- Pass `virtual_height={280.}` to TreeView to get a scroll area with a fixed window height. Leave it out to keep sizing to the content and the original focus navigation. In virtual mode, the tree walks the expanded data to build a navigation index, but creates nodes, events and the ancestor paths needed for dragging only for mounted rows. The up and down arrows, Home and End skip disabled items. The left and right arrows expand and collapse, enter a child or return to the parent. Enter or Space selects the item and toggles its branch.
- Select shares its data source and builds options only for the mounted range. The menu takes up at most half the window height, and 18 logical pixels is the minimum row height of an option. When the minimum total height of all options exceeds 336 logical pixels, the menu height is also capped at 336. Focus stays on the trigger. The menu opens at the selected value, and previewing with the keyboard does not change the value. Pressing Enter or clicking an option commits it.
- Both components still accept a `Vec`. The expanded index of TreeView and the search for the selected value in Select still depend on the amount of data. To generate data on demand by index, use VirtualList or DynamicVirtualList directly.
- The [integration tests](../../tests/virtual_list/navigation.rs) cover lists and menus with 100,000 items and a tree with 10,000 top-level nodes. They include long jumps, pointer hits, disabled items, selection, expanding, collapsing and focusing again.

The existing [Metal control tests](../../tests/retained_controls.rs) also verify the actual pixels of the menu. After End and then the up arrow, if the previous option is already in view, only the highlight should move. The menu reserves enough items based on the minimum row height, so that a second round of adding rows does not make the scroll position jump.

## F11.7 Performance and cross-platform acceptance

The [Release test](../../tests/virtual_list/performance.rs) uses 100,000 items with row heights of 56, 40, 32 and 32 in turn. Each row has a background and one or two lines of text. The test runs 210 frames in one 360 × 480 Viewport at DPR 1. It scrolls continuously, then jumps to the end and returns to the top. Every frame is checked for a completed commit, the number of omitted paints and the opacity of each line at x = 300.

Timing starts at the scroll request and includes building RSX, layout, painting, submission and waiting for the GPU to finish. Reading back pixels and assertions are not timed. Each run starts its own process. The first frame is listed separately from the 200 samples that remain after the first 10 frames are excluded. These numbers cover only the offscreen process, not presentation in a system window or input latency.

### 2026-12-17, macOS, Apple M5, Metal

| Run | First frame ms | p50 ms | p95 ms | p99 ms | Slowest after warm-up ms | Peak RSS MiB | Process peak footprint MiB |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 23.215 | 1.137 | 1.332 | 1.407 | 1.448 | 50.66 | 226.75 |
| 2 | 19.221 | 1.120 | 1.204 | 1.237 | 1.245 | 50.94 | 227.16 |
| 3 | 19.378 | 1.112 | 1.204 | 1.251 | 1.384 | 50.92 | 227.44 |

- Each run covers scroll positions 0 to 3,999,520, with at most 52 live nodes. The line-by-line samples passed in all 630 frames of the three runs. The persistent textures used by the execution graph peaked at 10,368,000 bytes (9.89 MiB) in a single frame, and the tallest target was 7,200 pixels.
- Memory was taken from `/usr/bin/time -l` on macOS. It covers the test process, graphics resources and pixel readback. RSS, process footprint and textures per frame measure different things and cannot be added up. The test generates its data on demand, so the cost of an app that loads 100,000 items up front is not included.
- The table shows three separate processes, run after other compilation had finished. Each measurement starts after the device is created and the font is registered, and system caches were not cleared. An earlier exploratory test once had a first frame of 204.684 ms, and the cause has not been found. The first-frame times in the table are not an upper bound for the first run after installation.
- The workspace libraries and binaries had 1,815 tests passed and 109 ignored. The 20 regular virtual list tests passed with default features both on and off. The 2 Metal pixel tests and the performance test above were run as well. The 3 existing control tests and 1 pixel regression test for incremental layout all passed.
- Local tests on macOS and cross-compilation checks for Windows, iOS, Android ARM64, WASM, and ARM64 and x86_64 Linux are done. Touch, screen readers and frame times on real devices of the other platforms still have to be accepted.

## Rerunning

```sh
cargo run --locked -p examples --example virtual_list
cargo run --locked -p examples --example virtual_list -- --dynamic
cargo test --locked -p rfgui --lib scroll_window
cargo test --locked -p rfgui-components --lib --test virtual_list -- --nocapture --test-threads=1
cargo test --locked -p rfgui-platform --features accessibility
cargo test --locked -p rfgui-components --test retained_controls -- --ignored --test-threads=1
cargo test --locked -p rfgui --features renderer-test-support --test layout_assignment_regression -- --ignored --test-threads=1
cargo test --locked --release -p rfgui-components --test virtual_list -- --ignored --nocapture --test-threads=1
```

The cross-platform checks need the matching Rust targets installed. The Linux example turns off the default desktop features to cover reduced systems.

```sh
cargo check --locked --workspace --all-targets --all-features
cargo check --locked -p examples --example virtual_list --target wasm32-unknown-unknown --target aarch64-apple-ios --target x86_64-pc-windows-msvc
cargo check --locked -p examples --no-default-features --example virtual_list --target aarch64-unknown-linux-gnu --target x86_64-unknown-linux-gnu
cargo check --locked -p examples --example virtual_list --target aarch64-linux-android
```

To measure the process memory of a single run, first get the path of the binary with `cargo test --locked --release -p rfgui-components --test virtual_list --no-run`, then run this command on macOS.

```sh
/usr/bin/time -l "$TEST_BINARY" --ignored --exact performance::mixed_rows_long_scroll --nocapture --test-threads=1
```
