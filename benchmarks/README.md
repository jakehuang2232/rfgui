# Framework benchmarks

The same scenarios built with RFGUI, Slint, Iced, GPUI and Rune, measured the same way in a real window.

Each framework has its own crate with its own lockfile and target directory, so one framework's dependencies never change another's:

| Crate | Binary |
|---|---|
| `rfgui-bench/` | `bench-rfgui` |
| `slint-bench/` | `bench-slint` |
| `iced-bench/` | `bench-iced` |
| `gpui-bench/` | `bench-gpui` |
| `rune-bench/` | `bench-rune` |

`harness/` is the library they all link: it parses the command line, takes the measurements and holds the scenario content.

## How an app is measured

```
bench-<framework> <scenario> [--n N] [--variant V]
```

| Environment | Meaning | Default |
|---|---|---|
| `BENCH_SECONDS` | Length of the measurement window | 8 |
| `BENCH_WARMUP` | Frames produced before the window opens | 120 |
| `BENCH_OUT` | File the JSON report is written to | stdout |
| `BENCH_SPAWN_NS` | Unix time in nanoseconds just before the process was spawned | none |
| `BENCH_PASS_REPORT` | RFGUI only: index of one frame whose recorded graphics passes and begun render passes are printed to stderr | none |

An app does two things with the harness:

1. Calls `bench_harness::init("<framework>")` first thing in `main` and reads the scenario, `n` and `variant` from the returned `Config`.
2. Calls `bench_harness::tick()` exactly once per frame, where the framework starts producing that frame and before the app changes any state for it. `Tick::frame` is the index of that frame; scenario state is a function of it.

The harness samples wall time and process CPU time (all threads) at every tick. When the measurement window closes it writes the report and exits the process, so an app never has to quit by itself.

Per frame it reports CPU time (mean, p50, p95, p99), the interval between frames (p50, p95, p99, max), the number of late frames (interval over 1.5 times the median) and the frame rate. It also reports the memory footprint. On macOS it also reports the instructions executed per frame and the share of CPU time spent on performance cores. A light frame can run entirely on efficiency cores, where the same work takes several times as long. Compare instructions when a case does not keep the performance cores busy.

Startup is the time from spawn to the second tick, and the CPU time used up to it. By the second tick every framework has built, laid out, drawn and presented its first frame. The first tick is recorded too but is not comparable: the frameworks reach their per-frame hook at different points of their first frame.

`idle` is measured differently: a thread lets the app settle for 3 seconds, then compares CPU time, wakeups and frames produced over the window.

GPU time is not measured. A scene that is limited by the GPU shows up as a lower frame rate and late frames.

## P6.1 RFGUI fixed costs

This opt-in diagnostic is separate from the cross-framework matrix. From the
repository root, use a fresh output directory for each comparison.

```sh
cargo build --release --manifest-path benchmarks/rfgui-bench/Cargo.toml --features fixed-cost
python3 benchmarks/run.py --suite fixed
```

The default suite excludes these cases. Rebuild without `fixed-cost` for the
normal comparison. The feature enables per-viewport phase boundaries without
enabling renderer test support or verbose tracing.

| Case | Work per frame after warmup |
|---|---|
| `empty 0` | Repaint an empty fragment, including the clear and presentation |
| `redraw 1`, `redraw 100` | Repaint a cached scene with one or 100 stationary opaque rectangles |
| `move 1`, `move 100` | Advance the same scene through application state, matching `anim opaque` |

Each case runs four pairs of five seconds (one with `--quick`) after 120 warmup frames per run.
The control counts calls with phase clocks off. The timed run also records
boundaries. Both use the same release binary. The order alternates by pair.
The runner rejects intervals missing a submission or presentation, duplicate
calls, unexpected app builds (one for movement, zero for pure redraw), and
timing totals that disagree with the harness. Failed runs remain in `raw.jsonl`.

Read `summary.md` alongside the per-run `profile` in `raw.jsonl`.

- Start with control CPU and the paired change from turning on the clocks.
  Compare empty with one rectangle, then compare redraw and movement at the
  same size. These differences include any changes to the render plan.
- Process CPU includes background work concurrent with each interval.
  Render thread CPU is a subset, available on macOS and Linux. Wall time
  includes blocking. A long `acquire`, `present` or `poll` interval with little
  thread CPU indicates waiting. None of these clocks measures GPU execution.
- `host` includes tick bookkeeping, input, state changes and request draining.
  `between_redraws` covers the event loop until the next tick. Both belong
  to the same tick interval as the renderer phases.
- `record` and `plan` cover artifact recording and surface planning.
  `graph` includes pass construction. `compile` excludes pass preparation
  and the batched upload flush. `execute` excludes surface acquisition and
  `surface_draw` (binding and encoding the final full-screen draw).
  `present` is the queue presentation call.
- Repeated visits to a phase are added within a frame. Missing phases count
  as zero. Only per-run means add up to the complete interval. Percentiles
  and medians across runs cannot be added.

### P6.2 submission and background CPU

Use the same `fixed` suite. Run `python3 benchmarks/run.py --suite fixed --compact`
to work alongside the diagnostic window. The compact host requests an inactive,
click-through window in the lower right above ordinary windows. On macOS it
also disables activation over another app and runs without a Dock icon.
It waits for a first presentation before starting warmup and exits if the
window gains keyboard focus. The fixed suite exits on occlusion after its
first presentation. Keep each retry in a fresh directory.

Compact mode keeps the standard window's surface size and scale. Only the
layer that shows it on screen is small. The report records the surface's
physical pixel dimensions. Compare runs with matching window modes and
sizes. Other activity on the host can change scheduling and clock speeds.
Treat compact numbers as diagnostics.

`--suite frames --compact` runs the frame scenarios in the same window,
RFGUI only. It needs the `fixed-cost` build, which reports the first
presentation.

The previous `finish` interval now spans three exclusive buckets. Add
`finish` (bookkeeping), `staging_finish` (only with an active staging belt)
and `encoder_finish` (wgpu command encoding) within each timed run to
compare it with P6.1. `submit`, `present`, `cleanup` and `poll` stay separate.

For each timed run, subtract the sum of the render thread CPU means from
the process CPU mean to estimate other threads' CPU per frame. This requires
a valid thread clock for every phase. A background task can overlap any
renderer phase. Use separate on-CPU stack samples to identify that work.

For example, from the repository root on macOS with Xcode installed, use
a fresh output directory and capture only the launched benchmark process.

```sh
mkdir -p benchmarks/results
out=$(mktemp -d "$PWD/benchmarks/results/p6-2-XXXXXX")
xcrun xctrace record --template 'Time Profiler' --output "$out/rect.trace" \
  --time-limit 25s --env BENCH_OUT="$out/rect.json" --env BENCH_PHASES=0 \
  --env BENCH_SECONDS=12 --env BENCH_WARMUP=120 --env BENCH_FIXED_COMPACT=1 \
  --launch -- "$PWD/benchmarks/rfgui-bench/target/release/bench-rfgui" fixed --variant redraw --n 1
xcrun xctrace export --input "$out/rect.trace" \
  --xpath '/trace-toc/run[@number="1"]/data/table[@schema="time-profile"]' \
  --output "$out/rect.xml"
```

Check that `profile.invalid_frames` is zero and that submissions and
presents both match the frame count. Exclude startup and shutdown from
the trace. Count each running stack once within each thread group. Keep
unresolved worker samples separate. Stack proportions are statistical
estimates and do not measure GPU execution or count command buffers.

## Rules

- Release build with Cargo's default release profile. No profile overrides.
- The newest stable release of each framework, with its default renderer and vsync left on. Rune has no release yet, so a commit is pinned.
- A 1280 by 800 logical pixel window titled `bench-<framework>`.
- Each scenario is written the way the framework's own documentation would write it. A documented optimization that changes the structure of the app, such as a virtual list, is a separate variant and never the default.
- Every frame's state comes from application state that changes at the tick. No framework-specific declarative animation.
- A scenario a framework cannot express prints `unsupported: <reason>` to stderr and exits with status 3. No stand-ins.

## Scenarios

Colors, sizes, strings and per-frame values come from `bench_harness::scene`. Text is the framework's default UI font at 14 px in `TEXT` unless stated. The window background is `BACKGROUND`.

A button is the framework's standard push button when it ships one. Otherwise it is a rounded rectangle (`BUTTON`, `BUTTON_HOVER` when hovered, radius 4, padding 4 by 10) with a click handler that does nothing.

Static scenarios still ask for a new frame after every frame, so the harness sees ticks and can close the window. `idle` is the exception.

### `min`

The text `Hello` with 16 px of padding.

### `medium`

A vertical scroller that fills the window. Its content is a 40 px high header with the text `Settings` at 20 px, centered vertically with 12 px of horizontal padding, then `MEDIUM_ROWS` rows.

A row is `MEDIUM_ROW_HEIGHT` high, `ROW_EVEN` or `ROW_ODD` by index, laid out horizontally with a 12 px gap and 12 px of horizontal padding, its children centered vertically:

1. a 16 by 16 square in `palette(i)`, radius 3
2. `medium_label(i)`, 140 px wide
3. `medium_description(i)` in `TEXT_DIM`, taking the remaining width
4. a button `Edit`
5. a button `Reset`

### `idle`

The `medium` page, but the app asks for no frames of its own. It still calls `tick()` for every frame the framework produces.

### `list` (`--n` rows, `--variant full|virtual`)

A vertical scroller that fills the window, holding `n` rows. Every frame the app sets the scroll offset to `list_scroll_offset(frame, n)`.

A row is `LIST_ROW_HEIGHT` high, `ROW_EVEN` or `ROW_ODD` by index, laid out horizontally with a 12 px gap and 12 px of horizontal padding, its children centered vertically:

1. a `LIST_ICON` square in `palette(i)`, radius 4
2. a column of `list_title(i)` and, at 12 px in `TEXT_DIM`, `list_subtitle(i)`
3. a spacer taking the remaining width
4. a button `Open`

`full` builds all `n` rows. `virtual` uses the framework's own virtual list.

### `partial` (`--n` cells)

`n` cells as a column of rows, `PARTIAL_COLUMNS` cells to a row, with 4 px of padding around the grid. A cell is a `PARTIAL_CELL` square in `CELL`; cells and rows are `PARTIAL_GAP` apart. Cell `partial_active(frame, n)` is `CELL_ACTIVE` instead.

### `text-layout` (`--n` paragraphs)

A vertical scroller that fills the window with 16 px of padding, holding `paragraph(i)` for each `i`, wrapped to the available width, 8 px apart. The content never changes; the first frame is what is measured.

### `text-recolor` (`--n` rows)

A vertical scroller that fills the window, holding `n` rows `RECOLOR_ROW_HEIGHT` high with the text `recolor_text(i)`. Every row's text color is `recolor_color(frame)`.

### `anim` (`--n` boxes)

`n` squares of `ANIM_BOX`, each placed absolutely at `anim_box(i, n, frame)` with that opacity and color.

### `pages` (`--n` cards)

An app that switches between pages of different complexity. Every frame shows another page, `page(frame)`: simple, medium, complex, medium, and again. Only the page on screen exists in the tree. The frames are not alike, so read the percentiles: half of them build the medium page, which p50 shows, and a quarter the complex one, which p95 shows.

- Simple: 24 px of padding around a column with a 12 px gap of the text `Welcome` at 20 px, the text `Pick a page to get started` in `TEXT_DIM` and a button `Get started`.
- Medium: the `medium` page.
- Complex: a vertical scroller that fills the window, holding `n` cards, `CARD_COLUMNS` to a row, with 12 px between cards and between rows and 16 px of padding around them all.

A card is `CARD_WIDTH` wide, `ROW_EVEN` with a 1 px border in `BUTTON` and radius 8, a column with 12 px of padding and an 8 px gap:

1. a row with a 12 px gap, centered vertically: a `LIST_ICON` square in `palette(i)` with radius 4, `list_title(i)` taking the remaining width and a button `View`
2. `card_value(i)` at 20 px
3. a bar chart `CARD_CHART` high: `CARD_BARS` bars in `palette(i)`, each `CARD_BAR_WIDTH` wide and `card_bar(i, bar)` high, 4 px apart and aligned at the bottom
4. the `CARD_TAGS` at 12 px, 6 px apart, each on `BUTTON` with radius 4 and padding 2 by 6

### `table` (`--n` rows)

A table of live figures. A vertical scroller that fills the window holds a header with the column names in `TEXT_DIM`, then `n` rows, `ROW_EVEN` or `ROW_ODD` by index. The header and the rows are `TABLE_ROW_HEIGHT` high with 12 px of horizontal padding, and `TABLE_COLUMNS` gives the width of each cell. Text is centered vertically.

Row `i` shows `table_row(i, table_version(i, frame))`, its third column in `change_color`. Every frame one row in `TABLE_PERIOD` changes, spread over the whole table, on screen or not.

### `feed` (`--n` messages)

A list of messages, newest first, in a vertical scroller that fills the window. Every frame a new message arrives at the top and the oldest leaves, so every other message moves. A framework that can identify a row by a key uses the id of its message.

The first row is message `feed_newest(frame, n)`, and ids fall by one from row to row. A row is `ROW_EVEN` or `ROW_ODD` by id, with 8 px of vertical and 12 px of horizontal padding and a 12 px gap:

1. a circle `FEED_AVATAR` across in `palette(id)`
2. a column with a 4 px gap that takes the remaining width: `feed_author(id)` and, 8 px after it at 12 px in `TEXT_DIM`, `feed_time(id)`; below them `feed_body(id)`, wrapped

### `split` (`--n` paragraphs)

Dragging the divider between two panes. The left pane is `split_width(frame)` wide and holds `SPLIT_ITEMS` rows `SPLIT_ITEM_HEIGHT` high, `ROW_EVEN` or `ROW_ODD` by index, each with a 16 by 16 square in `palette(i)` with radius 3 and `medium_label(i)`, a 12 px gap and 12 px of horizontal padding. A divider `SPLIT_DIVIDER` wide in `BUTTON` follows, then the `text-layout` page in the remaining width. Every frame moves the divider by 4 px, so all `n` paragraphs wrap to a new width.

## Running

Build each app with `cargo build --release` inside its directory, then:

```
python3 run.py                                # every suite, every framework
python3 run.py --quick                        # the same, one run a case
python3 run.py --suite frames --frameworks rfgui,gpui
python3 run.py --summarize results/<run>      # rebuild summary.md only
```

Each case runs four times and the summary takes the medians; `--quick` runs each once, for a first look. `list` and `anim` run at 1000 and 10000.

A run writes `results/<timestamp>/raw.jsonl` and `summary.md`.

Every run opens a real window. For the numbers to mean anything:

- Leave the machine otherwise idle, on mains power, with Low Power Mode off.
- Keep the display awake and unlocked, and the benchmark window in front. A hidden window is not rendered, and GPUI limits an inactive window to about 30 fps.
- Keep the pointer off the window. Hover changes cause extra frames, which matters most for `idle`.

## RFGUI pixel dump

`bench-pixel-dump` renders the RFGUI scenarios offscreen, with no window, and writes one hash of each frame's RGBA pixels. Two builds of the engine that should draw the same thing must produce the same file. It is not a benchmark and measures no time.

```
cd rfgui-bench
cargo build --release --features pixel-dump --bin bench-pixel-dump
./target/release/bench-pixel-dump --out pixels.txt --stats frames.txt
diff baseline/pixels.txt pixels.txt
```

Always build it with `--bin bench-pixel-dump`. The feature turns on rfgui's renderer test support, and building every binary with it would replace `bench-rfgui` with one that `run.py` must not measure.

Every scenario above but `idle` runs at a small `n` (`anim` 200 in all three variants, `list` 300 in both, `partial` 500 in both, `text-layout` and `text-recolor` 60, `pages` 16, `table` 60, `feed` 40, `split` 12), plus `coverage`, a scene that exists only here: a moving card with a gradient, border, rounded corners and outer shadow holding text, an opacity group, a rounded clip whose oversized child moves inside it, an inline run with a decorated span, a scroll container scrolled every frame and a text area; a translated, rotated and scaled element with text; a scroll container scrolled by a fractional amount every frame, holding a nested scroll container scrolled the same way and a rotated element with a shadow, with its scrollbar shown by hovering it; and an absolutely positioned badge that moves by itself inside a static panel. Things move by fractional logical pixels every frame. Each scene renders at device pixel ratios 1, 2 and 1.5, at the window size, for 12 frames in one viewport, so every frame after the first takes the retained, incremental path. Frames are driven as in the window host: the input of frame `k`, then a rebuild only when state asks for one, then the frame, at a semantic time of `k` × 16.667 ms.

- `--out FILE`: one line per frame, `<scenario> <variant> dpr=<dpr> frame=<k> <hash>` (`-` for no variant). The hash is 64-bit FNV-1a with fixed constants, so it is stable across builds and processes. Standard output without it.
- `--stats FILE`: per frame, whether the frame rebuilt the tree, how many nodes were left out of paint (`left_out`, nonzero when the renderer isolated a node it could not draw), retained surfaces re-rasterized and reused, and the recording and planning cache hits. These numbers change when caching changes, so keep them out of the pixel comparison. Standard error without it.
- `--frames K`: frames per scene and DPR, 12 by default.
- `--scene NAME` or `--scene NAME:VARIANT`, repeatable: run only those scenes. Each scene starts from an empty glyph atlas, so a subset hashes as it does in a full run.
- `--png-dir DIR`, with `--png-frame K` repeatable: save frames as PNG (straight alpha over transparent), to look at a mismatch. Without `--png-frame`, every frame.

A full run takes about 2 seconds. Two runs of the same binary are byte-identical.

A build with the `phases` feature also splits the instructions by frame phase, from the engine's phase boundaries. It is a build of its own, so its totals are slightly above the plain build's; use it for the shares.

```
cargo build --release --features phases --bin bench-pixel-dump
./target/release/bench-pixel-dump --measure --scene partial --n 5000
```

A sampling profiler with a fixed interval locks onto a loop this regular: at 1 ms, and to a lesser degree at other intervals, the same phases of the frame are hit every time and the shares come out wrong. `--jitter` sleeps a varying 0 to 2 ms after each frame to break that. Use it only for sampling, not for the per-frame figures.

```
./target/release/bench-pixel-dump --measure --jitter --scene anim:opaque --n 1000 --frames 8000 &
sample $! 8 1 -file anim.sample.txt
```

`--fresh` renders every frame in a viewport of its own instead of continuing from the previous frame, for the scenes whose frames depend only on the frame number (all but `list` and `coverage`, which it skips). Its output must equal the same lines of a normal run: a difference is retained state that went stale.

```
./target/release/bench-pixel-dump --out pixels.txt --stats frames.txt
./target/release/bench-pixel-dump --fresh --out fresh.txt --stats /dev/null
grep -v '^list \|^coverage ' pixels.txt | diff - fresh.txt
```

The `inside` scene holds elements that move inside containers whose own paint depends on where their children are: an opacity group, a scroll container whose content grows, a rotated container, a flow column whose rows are pushed, insets that switch edges or size the box, and a parent that rests while its child moves inside a rounded clip.

The `turns` scene holds transforms that change between frames: a translation that carries a box out of the viewport and back, a rotation that rests, a scale, a rotation alternating with a recolor, a transform that comes and goes, a changing transform origin, a turning parent around a transformed child and the reverse, and a turning box with a rounded clip, an opacity and a moving child.

The `moves` scene holds what a position change can come with: an element that leaves the viewport and returns, one that alternates moving, recoloring and resizing, one that moves, rests and moves again, a moving parent whose child moves against it around an opacity group, a child crossing a rounded clip, an element whose transform and position both change, a moving container of wrapped text, and static siblings of all of them.

### Measuring without a window

`--measure` renders the same scenes offscreen and reports what one frame cost instead of hashing it. Use it to compare the work of two builds where no window can be shown (a locked screen, a remote session).

```
./target/release/bench-pixel-dump --measure --scene anim:opaque --n 1000
./target/release/bench-pixel-dump --measure --scene list --n 1000 --frames 600
```

Each scene renders `--warmup` frames (default 60), then `--frames` more (default 300) at `--dpr` (default 2), and prints one line: millions of instructions and of cycles per frame for the whole process, and wall time per frame. `--n` replaces the scene's own count. Nothing is read back and nothing paces the frames, so the time is not a frame time and none of the numbers compare with the windowed runs: acquiring and presenting a surface is not in them. Compare `minstr/frame` between two builds of this tool.

### Latency of single operations

The scenarios above change on every frame. `bench-latency` measures the opposite: a page at rest, one input event, and the time until the GPU has finished the frame that shows its result. RFGUI only, offscreen, so a window, a compositor and vsync are not in it. A display at 120 Hz leaves 8.3 ms.

```
cd rfgui-bench
cargo build --release --features pixel-dump --bin bench-latency
./target/release/bench-latency --json ../results/latency.jsonl
./target/release/bench-latency --rows 3000 --op type --op menu
```

The page is a dashboard: a sidebar, a toolbar and `--rows` records, 30, 300, 1000 and 3000 by default, about 13 elements each. All of them are in the tree. A list this long should be a virtual one in an app; here it shows which operations pay for what they do not touch.

| Operation | Ways | What changes |
|---|---|---|
| `hover-row`, `hover-nav` | `down`, `up` | the highlight moves to the next row or sidebar item |
| `type` | `insert`, `delete` | one character of a field nothing else reads |
| `select` | `on`, `off` | one row |
| `menu` | `open`, `close` | a menu of 8 items over the page |
| `scroll` | `down`, `up` | the list, by one wheel event of 120 px |
| `sort` | `sort`, `restore` | the order of every row |
| `filter` | `on`, `off` | a quarter of the rows stay; the others return |
| `search` | `hide-all`, `restore` | every row goes; every row returns |
| `page` | `away`, `back` | the records page is replaced and built again |
| `resize` | `narrow`, `widen` | the window's width, by 100 px |

The two ways of an operation are never mixed: removing rows and building them cost very different amounts, and a median over both describes neither. Moving the pointer to a button and pressing it come before the clock starts; the release that makes the click starts it.

Per way it prints the median and 95th percentile of the latency, the median until the frame was submitted (`cpu p50`) and the median of the instructions, which vary least between runs. `frames` is how many frames it took until the pixels changed.

Before measuring, and again after, it reads the pixels back. An operation that changes nothing on screen stops the run. Two messages on standard error mean that something is wrong: the page went on changing after the measured frame, or the same operation no longer gives the pixels it gave the first time.

`--samples K` sets the round trips (40), `--dpr D` the device pixel ratio (2) and `--png-dir DIR` saves the page after each way.

### Rune without a window

`bench-rune-offscreen` measures the Rune scenes the same way: the same content at the same size, the same warmup, the GPU done with a frame before the next one starts, and the same counters. Its numbers do compare with those of `bench-pixel-dump --measure`. The other frameworks have no offscreen mode here.

```
cd rune-bench
cargo build --release
./target/release/bench-rune-offscreen --scene list:virtual --n 1000
```

`--png FILE` saves the last frame. For RFGUI name the plain variant with a trailing colon (`--scene anim:`), or it runs the others too, and its peak memory is then theirs.

## How each framework is hosted

| | Version | Renderer | Where `tick()` is called |
|---|---|---|---|
| RFGUI | this repository | wgpu on Metal | The host's `RedrawRequested` handler, before the frame is built |
| Slint | 1.19.1 | FemtoVG on OpenGL (the default for the winit backend) | The `BeforeRendering` rendering notifier. The state of the next frame is set in `AfterRendering`: by `BeforeRendering` the elements of the frame are already created and placed |
| Iced | 0.14.0 | wgpu on Metal | `boot` for the first frame, then `update` on each `window::frames()` message |
| GPUI | 0.3.0 | Metal | The top of the root view's `render` |
| Rune | commit `fe9b5cfd` (pre-release) | Metal | `AppSpec::poll`, which runs at the start of a frame, before the view. `idle` counts drawn frames in `App::on_frame_drawn` |

Notes that affect how the results read:

- **RFGUI** has no call to set a scroll offset from application code, so `list` sends a wheel event of the exact distance each frame, in the momentum phase so it applies at once. Every scenario but `idle` runs in a minimal winit host in `rfgui-bench/src/main.rs`; `idle` runs in the repository's example runner. `partial --variant rows` puts each grid row behind a component boundary, so only the rows the highlight enters or leaves render again. `anim --variant opaque` leaves the opacity out, to tell its cost from the cost of moving. `anim --variant transform` also leaves it out and moves each box with a `transform` instead of `left` and `top`; every transformed box gets a compositing layer and peaks at about 2.8 MB while the boxes are first drawn (5.7 GB at 2,000), so it is not in `run.py` and should stay at or below 2,000 boxes. A frame with nothing to change is not drawn, so the static scenarios set an unread piece of state each frame to get one.
- **Slint** uses its default `fluent` widget style. FemtoVG repaints the whole window every frame. `partial` binds every cell's color to the active index, so all cells re-evaluate each frame.
- **Iced** ships no virtual list, so `list --variant virtual` is unsupported. Its `keyed_column` finds rows that were added or removed by comparing the lengths, so in `feed`, where one row comes and one goes, every row takes the state of its neighbor and lays its text out again. It has no opacity for widgets, so `anim` puts the opacity in the color's alpha. Its default text size is 16 px and is set to 14. Every message rebuilds the whole view.
- **GPUI** core has no push button, so buttons are styled `div`s. Its default line height is 1.618, so text is taller than in the others. Every frame rebuilds the whole element tree. It needs the first-party `gpui_platform` crate with the `font-kit` feature to draw text on macOS.
- **Rune** springs a changed position, size, color or opacity to its new value by default, so every frame asks for its change to land at once (`Tx::instant`). `list` sets the scroll offset without a new view, since no state the view reads has changed; the other scenarios build the view anew every frame. Buttons come from `rune-kit`, the component crate in the same repository. Text is Inter, which Rune embeds, and not the system font. `cargo build --release --features tooling --target-dir <dir>` makes a build that draws a scene without a window: `bench-rune anim -- --snap out.png --at 0.5`. Do not measure that build.
- Line height is each framework's default, so wrapped text does not have the same total height everywhere.
