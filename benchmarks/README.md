# Framework benchmarks

The same scenarios built with RFGUI, Slint, Iced and GPUI, measured the same way in a real window.

Each framework has its own crate with its own lockfile and target directory, so one framework's dependencies never change another's:

| Crate | Binary |
|---|---|
| `rfgui-bench/` | `bench-rfgui` |
| `slint-bench/` | `bench-slint` |
| `iced-bench/` | `bench-iced` |
| `gpui-bench/` | `bench-gpui` |

`harness/` is the library all four link: it parses the command line, takes the measurements and holds the scenario content.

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

An app does two things with the harness:

1. Calls `bench_harness::init("<framework>")` first thing in `main` and reads the scenario, `n` and `variant` from the returned `Config`.
2. Calls `bench_harness::tick()` exactly once per frame, where the framework starts producing that frame and before the app changes any state for it. `Tick::frame` is the index of that frame; scenario state is a function of it.

The harness samples wall time and process CPU time (all threads) at every tick. When the measurement window closes it writes the report and exits the process, so an app never has to quit by itself.

Per frame it reports CPU time (mean, p50, p95, p99), the interval between frames (p50, p95, p99, max), the number of late frames (interval over 1.5 times the median) and the frame rate. It also reports the memory footprint.

Startup is the time from spawn to the second tick, and the CPU time used up to it. By the second tick every framework has built, laid out, drawn and presented its first frame. The first tick is recorded too but is not comparable: the frameworks reach their per-frame hook at different points of their first frame.

`idle` is measured differently: a thread lets the app settle for 3 seconds, then compares CPU time, wakeups and frames produced over the window.

GPU time is not measured. A scene that is limited by the GPU shows up as a lower frame rate and late frames.

## Rules

- Release build with Cargo's default release profile. No profile overrides.
- The newest stable release of each framework, with its default renderer and vsync left on.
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

## Running

Build each app with `cargo build --release` inside its directory, then:

```
python3 run.py                                # every suite, every framework
python3 run.py --suite frames --frameworks rfgui,gpui
python3 run.py --summarize results/<run>      # rebuild summary.md only
```

A run writes `results/<timestamp>/raw.jsonl` and `summary.md`.

Every run opens a real window. For the numbers to mean anything:

- Leave the machine otherwise idle, on mains power, with Low Power Mode off.
- Keep the display awake and unlocked, and the benchmark window in front. A hidden window is not rendered, and GPUI limits an inactive window to about 30 fps.
- Keep the pointer off the window. Hover changes cause extra frames, which matters most for `idle`.

## How each framework is hosted

| | Version | Renderer | Where `tick()` is called |
|---|---|---|---|
| RFGUI | this repository | wgpu on Metal | The host's `RedrawRequested` handler, before the frame is built |
| Slint | 1.19.1 | FemtoVG on OpenGL (the default for the winit backend) | The `BeforeRendering` rendering notifier |
| Iced | 0.14.0 | wgpu on Metal | `boot` for the first frame, then `update` on each `window::frames()` message |
| GPUI | 0.3.0 | Metal | The top of the root view's `render` |

Notes that affect how the results read:

- **RFGUI** has no call to set a scroll offset from application code, so `list` sends a wheel event of the exact distance each frame, in the momentum phase so it applies at once. Every scenario but `idle` runs in a minimal winit host in `rfgui-bench/src/main.rs`; `idle` runs in the repository's example runner. `partial --variant rows` puts each grid row behind a component boundary, so only the rows the highlight enters or leaves render again. `anim --variant opaque` leaves the opacity out, to tell its cost from the cost of moving. `anim --variant transform` also leaves it out and moves each box with a `transform` instead of `left` and `top`; every transformed box gets a compositing layer and peaks at about 2.8 MB while the boxes are first drawn (5.7 GB at 2,000), so it is not in `run.py` and should stay at or below 2,000 boxes. A frame with nothing to change is not drawn, so the static scenarios set an unread piece of state each frame to get one.
- **Slint** uses its default `fluent` widget style. FemtoVG repaints the whole window every frame. `partial` binds every cell's color to the active index, so all cells re-evaluate each frame. In `list --variant virtual` a new offset moves the rows one frame later.
- **Iced** ships no virtual list, so `list --variant virtual` is unsupported. It has no opacity for widgets, so `anim` puts the opacity in the color's alpha. Its default text size is 16 px and is set to 14. Every message rebuilds the whole view.
- **GPUI** core has no push button, so buttons are styled `div`s. Its default line height is 1.618, so text is taller than in the others. Every frame rebuilds the whole element tree. It needs the first-party `gpui_platform` crate with the `font-kit` feature to draw text on macOS.
- Line height is each framework's default, so wrapped text does not have the same total height everywhere.
