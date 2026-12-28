# Architecture

How RFGUI turns a tree of components into GPU passes: where the code lives, how styles are modeled, and what happens in a frame.

## Project Layout

```text
.
├── src/
│   ├── app.rs         # the App trait a host runs
│   ├── platform/      # input types, the Platform trait, asset loading and headless adapters
│   ├── style/         # typed style model + parsing/computation
│   ├── ui/            # RSX tree, components, hooks, events, focus, shortcuts, semantics
│   ├── view/          # elements, layout, viewport, paint recording, compositor, frame graph
│   ├── transition/    # animation/transition system
│   ├── time/          # timers
│   └── shader/        # WGSL shaders
├── rsx-macro/         # rfgui-rsx: the rsx! and #[component] proc macros
├── lib/
│   ├── rfgui-components/  # widget library
│   ├── rfgui-platform/    # windows and browser canvases that run an App
│   └── rfgui-segmenter/   # word, grapheme and line-break segmentation
├── examples/          # runnable demos
├── tests/             # integration tests and benchmarks
├── guides/            # guides for app, component and host authors
├── changelogs/        # release notes, one file per version
└── scripts/           # platform-boundary, browser and GPU acceptance checks
```

## Style Model

- Parsed Style: typed external style input (`PropertyId` + typed values)
- ComputedStyle: structured engine-level style (no string parsing)
- LayoutState: solver output only (position/size/baseline, etc.)

## Rendering Pipeline

Every frame goes through one pipeline, `RetainedAuto`:

1. **Layout** measures and places the node arena.
2. **Paint recording** captures what each node paints as typed paint operations (`src/view/paint/`). Transforms, clips, scrolling, and opacity live in compositor property trees (`src/view/compositor/`).
3. **Raster planning** groups the content into surfaces and keeps a surface's raster from an earlier frame when nothing it depends on changed. Content that cannot be reused is drawn again this frame.
4. **Frame Graph** compiles the remaining raster and composite work into render passes and executes them on `wgpu`.

Kept surfaces are only a cache. A surface the cache cannot keep, for example past its 128 MiB budget, is drawn into a frame-local texture and dropped after the frame; nothing falls back to another renderer or skips a frame. If compiling or executing the graph fails, the frame is discarded and the next frame paints again.

To see what the cache did, enable `ViewportDebugOptions::retained_auto_overlay` (or `RFGUI_DEBUG_RETAINED_AUTO=1`): every surface is outlined on its owner node in green (reused), orange (drawn again and kept) or red (drawn and not kept), labelled with its size and raster scale. In the example runner, F9 prints the same information for the next frame.

## Frame Graph

`src/view/frame_graph/` manages render-stage dependencies and resources.

Key files:
- `frame_graph.rs` (core graph/execution)
- `builder.rs` (graph construction)
- `render_node.rs` (node contracts)
- `texture_resource.rs`, `buffer_resource.rs` (resources)
- `slot.rs` (node input/output slots)

An element adds passes of its own through `GpuPaintSource::from_passes`. They declare textures and buffers like the engine's passes, join the same graph, and draw the texture that the element shows. See [Several passes](custom-retained-components.md#several-passes) in the guide to custom components.

