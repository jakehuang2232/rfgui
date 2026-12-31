# Custom components under RetainedAuto

This guide helps third-party component authors choose an integration path without weakening the `RetainedAuto` correctness boundary.

## Choose the component class

Use the first class that fits:

1. **Native composition** — compose built-in nodes and styles. This gives the broadest retained coverage with the least custom paint code.
2. **Custom retained leaf/wrapper** — use the narrow typed rectangle recorder when custom self-paint is property-neutral.
3. **Custom GPU leaf** — freeze one shader draw, or a set of your own render passes, as a `GpuPaintSource` during paint preparation. The engine renders it into its own texture and composites that texture like any other retained content.

`RetainedAuto` is the only renderer. If none of the classes above expresses the effect exactly, the effect needs a new engine-owned typed operation; do not approximate a shader, texture, or clip operation with an unrelated retained command.

There is no layer promotion to opt into: the engine decides surfaces from the property trees. Implement one of the typed contracts above.

## Common host obligations

Every `ElementTrait` host must keep these values coherent:

- `stable_id()` is immutable and unique while the host is alive.
- `box_model_snapshot().node_id` equals `stable_id()` and its geometry describes the final placed frame.
- placement is in layout space: under a scroll container, the `LayoutPlacement` a host receives and the frame it reports sit where they would with every scroll offset above at zero. Compare them with a viewport point only through the engine's conversions: event `local_x`/`local_y`, `EventTarget` bounds, or `Viewport::frame_box_models()`.
- `children()` mirrors canonical arena order; `sync_children_mirror()` copies it exactly.
- mutations mark the correct dirty/topology state through arena-aware invalidation paths.
- animation uses the `now` supplied to tick hooks.
- resource state is frozen in `prepare_paint_resources()` after layout; topology changes wait for the next pre-layout `sync_arena()`.

Retained hooks are pure reads. They can be called during capability probing, metadata preflight, and full recording, so never consume pending state or vary output by call count.

## Custom retained leaf

A v1 custom leaf has no children and records exactly one finite fill covering the engine-provided bounds.

```rust
use rfgui::view::base_component::{
    CustomLeafPaintContext, CustomLeafPaintRecorder, ElementTrait,
};

impl ElementTrait for StatusSwatch {
    // stable_id, box_model_snapshot, as_any/as_any_mut, and the inherited
    // Layoutable/EventTarget contracts are implemented elsewhere.

    fn record_custom_leaf_paint(
        &self,
        context: CustomLeafPaintContext,
        recorder: &mut CustomLeafPaintRecorder,
    ) {
        recorder.fill_rect(context.bounds(), self.linear_rgba, self.opacity);
    }
}
```

The leaf paints nothing when it has:

- zero or multiple commands;
- a rectangle that differs bitwise from `context.bounds()`;
- NaN/infinite geometry;
- non-finite color/opacity or channels outside `0..=1`;
- children, active animator/runtime layout state, deferred paint, borders, rounded clips, box shadows, scrolling, or non-neutral property state.

Do not cache the context or recorder. The engine owns the generated chunk identity and property state.

## Custom retained wrapper

A wrapper may record self-paint before and/or after its canonical arena children. The engine traverses the children exactly once.

```rust
use rfgui::view::base_component::{
    CustomWrapperPaintContext, CustomWrapperPaintRecorder, ElementTrait,
};
use rfgui::view::NodeKey;

impl ElementTrait for PanelHost {
    fn record_custom_wrapper_paint(
        &self,
        context: CustomWrapperPaintContext,
        recorder: &mut CustomWrapperPaintRecorder,
    ) {
        let bounds = context.bounds();
        recorder.fill_rect_before_children(bounds, self.background_rgba, 1.0);
        recorder.fill_rect_after_children(bounds, self.overlay_rgba, self.overlay_opacity);
    }

    fn children(&self) -> &[NodeKey] {
        &self.children
    }

    fn sync_children_mirror(&mut self, children: &[NodeKey]) {
        self.children.clear();
        self.children.extend_from_slice(children);
    }
}
```

The sample omits the other required supertrait methods to focus on retained paint.

Each command must cover the exact provided bounds and use finite linear-RGBA/opacity values in `0..=1`. Append order is canonical slot order within the selected before/after phase. At least one command is required, and a phase cannot exceed `u16` slot capacity.

Never paint children from the retained hook. Manual traversal would duplicate or reorder paint because the engine owns child traversal and property application.

## Custom GPU leaf

A GPU leaf supplies immutable inputs for one triangle-list draw: a validated WGSL program, one uniform block, and one vertex stream. The engine owns the output texture, schedules the draw, and applies every scene property (transform, clip, scroll, opacity group) when compositing. The source never sees the parent target.

### Program

Validate the program once, without a GPU, and share it:

```rust
use rfgui::view::gpu_paint::GpuPaintProgram;
use std::sync::{Arc, OnceLock};

fn program() -> Arc<GpuPaintProgram> {
    static PROGRAM: OnceLock<Arc<GpuPaintProgram>> = OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            GpuPaintProgram::new(
                include_str!("swirl.wgsl").into(),
                16,
                wgpu::VertexStepMode::Vertex,
                Arc::from([wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 0,
                }]),
            )
            .expect("valid GPU paint program")
        })
        .clone()
}
```

`GpuPaintProgram::new` rejects a shader unless:

- it has exactly the entry points `vs_main` and `fs_main`;
- its only resource is one uniform struct at group 0, binding 0, of at most 64 KiB;
- the vertex layout has at most 16 `Float32`–`Float32x4` attributes, 4-byte aligned, with a stride that is a multiple of 4 and at most 2048, and `vs_main` reads every attribute;
- `fs_main` writes one premultiplied linear-RGBA color. The engine converts to the sRGB target and blends premultiplied.

A program has no textures, storage buffers, or further draws. A picture that needs them is drawn by [several passes](#several-passes).

### Frozen source

Build the source in `prepare_paint_resources()`, the one per-frame point after final layout, and return it from `prepared_gpu_paint_source()`:

```rust
use rfgui::view::base_component::{ElementTrait, Layoutable, PaintResourcePreparationContext};
use rfgui::view::gpu_paint::{GpuPaintSource, GpuPaintSourceId};

impl Layoutable for Swirl {
    fn requires_paint_resource_preparation(&self) -> bool {
        true
    }

    fn prepare_paint_resources(&mut self, context: PaintResourcePreparationContext) {
        if self.prepared_frame == Some(context.frame_number) {
            return;
        }
        self.prepared_frame = Some(context.frame_number);
        let extent = [
            (self.layout_w * context.device_scale).ceil() as u32,
            (self.layout_h * context.device_scale).ceil() as u32,
        ];
        // Keep the source, and its revision, while nothing changed.
        if !self.animating
            && self.scale_bits == context.device_scale.to_bits()
            && self.source.as_ref().is_some_and(|source| source.extent() == extent)
        {
            return;
        }
        self.scale_bits = context.device_scale.to_bits();
        self.revision += 1;
        self.source = GpuPaintSource::new(
            self.source_id, // GpuPaintSourceId::new(), created once per host
            self.revision,
            extent,
            context.device_scale,
            program(),
            Arc::from(bytemuck::bytes_of(&self.uniforms_at(context.now))),
            Arc::from(bytemuck::cast_slice(&self.vertices)),
            self.vertices.len() as u32,
            1,
        )
        .ok();
        self.dirty = self.dirty.union(DirtyFlags::PAINT);
    }
    // measure, place, ...
}

impl ElementTrait for Swirl {
    fn prepared_gpu_paint_source(&self) -> Option<&GpuPaintSource> {
        self.source.as_ref()
    }
    fn retained_paint_signature(&self) -> u64 {
        self.source.as_ref().map_or(0, GpuPaintSource::revision)
    }
    fn retained_paint_signature_is_complete(&self) -> bool {
        self.source.is_some() || !self.box_model_snapshot().should_render
    }
    // stable_id, box_model_snapshot, dirty flags, ...
}
```

`GpuPaintSource::new` rejects:

- a zero revision, or a zero extent on either axis;
- a non-finite or non-positive scale;
- uniform bytes that differ from the program's uniform size;
- a vertex count that is not a multiple of 3, or more than 1,000,000 vertices or instances;
- vertex bytes that differ from stride × count (vertices for `Vertex` step, instances for `Instance` step), or exceed 64 MiB.

An extent longer than the device's texture limit is accepted: the source renders into a texture scaled down as a whole to fit, and is stretched back over its bounds when composited. The program draws in clip space, so it needs no change; anything it sizes in pixels comes out coarser.

Bump the revision whenever any input byte changes. The engine still compares the full bytes, so the revision is not a substitute for equality, but it is the host's paint signature. Advance any simulation only here: recording, retries, and reuse read the same frozen source. An idle host that keeps its source and revision lets the engine reuse the texture; a continuously animating host returns `AnimationFrameRequest::NextFrame` from `animation_frame_request()`.

Setting `supports_retained_command_replay()` to `true` is safe for a GPU leaf, because the replay identity includes the revision and payload bytes.

The picture has 8 bits a channel and the colors of sRGB. For more, such as highlights brighter than white, call `with_extended_output()` on the source. Its shader then returns linear sRGB with channels below 0 or above 1, in a texture of 16-bit floats. On a screen that supports HDR, the window puts out 16-bit color while it shows such a source; elsewhere the colors end where sRGB does. What is brighter than `Screen::max_brightness`, or than the limit that the app sets in `AppConfig::colors`, is cut off. `<Image>` fits such parts under the limit instead, as it knows how bright the whole picture is.

### Where it records

A hidden host (`should_render` false) has no paint work and needs no source. A visible host is recorded only when:

- it has no children;
- it has no own border, border radius, box shadow, rounded clip, or scroll container, and its own opacity is 1;
- the source extent equals the layout size times the device scale, rounded up on each axis.

Ancestor transforms, clips, scrolling, and opacity groups are fine. A host that returns `true` from `is_deferred_to_root_viewport_render()` records in the late phase, over the rest of the scene and clipped to the viewport rather than its ancestors. A visible host that breaks a rule, or has no source, paints nothing; its children still paint.

`examples/bin/01_window/pages/custom_gpu/particle_demo.rs` is a complete GPU leaf.

### Several passes

A blur, a glow, or anything else that reads what was drawn a step earlier takes more than one pass. `GpuPaintSource::from_passes` makes a source from a type that adds them. Everything else in this chapter stays the same: when to build the source, how to raise its revision, and where it records.

```rust
use rfgui::view::gpu_paint::{GpuPaintGraph, GpuPaintPasses};
use std::rc::Rc;

struct Glow {
    shapes: Arc<[Shape]>,
}

impl GpuPaintPasses for Glow {
    type Resources = Pipelines;

    fn create_resources(device: &wgpu::Device) -> Pipelines {
        Pipelines::new(device, GpuPaintGraph::OUTPUT_FORMAT)
    }

    fn build(&self, pipelines: &Rc<Pipelines>, graph: &mut GpuPaintGraph<'_>) {
        let full = graph.output_desc();
        let half = full.clone().with_size(full.width().div_ceil(2), full.height().div_ceil(2));
        let shapes = graph.declare_texture(full);
        let blurred = graph.declare_texture(half);
        let output = graph.output();
        graph.add_graphics_pass(DrawShapes::new(pipelines, &self.shapes, shapes));
        graph.add_graphics_pass(Blur::new(pipelines, shapes, blurred));
        graph.add_graphics_pass(Combine::new(pipelines, [shapes, blurred], output));
    }
}

// In prepare_paint_resources():
self.source = GpuPaintSource::from_passes(self.source_id, self.revision, extent, scale, glow).ok();
```

- `create_resources` runs once per viewport for all sources of the type, and again after the viewport lost its device. Keep pipelines and samplers there.
- `build` runs only in frames that draw the source again.
- Each pass implements `GraphicsPass`. Its `setup` declares what it reads and writes, `prepare` uploads buffers, and `execute` records the draw calls.
- The output holds premultiplied colors in `GpuPaintGraph::OUTPUT_FORMAT`, or in `EXTENDED_OUTPUT_FORMAT` for a source `with_extended_output()`.
- A texture from `declare_texture` lasts for the frame and has exactly the declared size. It can have any format that the device can draw to, including depths, and several samples per pixel. A pass that reads a multisampled texture gets the resolved one.

The frame graph orders the passes by what they read and write, whichever was added first, and leaves out a pass that nothing reads from. It expects that:

- every texture is written by exactly one pass, which clears it instead of loading what is there;
- nothing reads a texture that no pass writes, and no two passes wait for each other;
- one pass writes the output, and none draws to the window.

If the passes break one of these rules, or one of them fails or panics, the element shows nothing and the reason is logged. The rest of the frame is drawn. The passes cannot read what is behind the element, and there are no compute passes in a source yet.

`examples/bin/01_window/pages/render_passes` is a complete example: a small 3D game with depth buffers, a shadow map, a reflection, multisampling and a glow.

## Resource-backed components

Keep asynchronous state transitions out of recording:

```text
resource completion
    -> queue state/topology change
next frame sync_arena()
    -> commit loading/ready/error children before layout
final layout
    -> prepare_paint_resources(frame_number, device_scale, now)
    -> freeze request/upload snapshot
metadata + full recording
    -> read the same frozen snapshot
```

Include every raster-affecting value in your own stable resource state. Metadata and full recording must read the same frozen snapshot; never re-read live resource state between them.

## Invalidation checklist

When a setter changes visible output, verify that it:

- marks paint dirty for color/opacity/payload/resource-generation changes;
- marks layout/placement/box-model/hit-test as needed for geometry changes;
- marks topology for child insertion, removal, replacement, or reorder;
- repairs the arena subtree dirty cache through the normal invalidation API;
- does not mark the host clean until both element-local and arena-owned state are synchronized.

A conservative always-dirty host is slower but correct. A false-clean host can reuse stale raster output and is not conforming.

## Verification checklist

Add focused tests for:

- recording of the canonical fixture;
- exact metadata/full identity and operation order;
- repeated-hook determinism;
- malformed bounds/color/opacity and empty/extra commands painting nothing;
- unchanged reuse and payload/resource mutation reraster;
- resource loading/ready/error transitions;
- one supplied animation time;
- identical behavior with debug observation enabled and disabled;
- for a GPU leaf, `Viewport::gpu_paint_observations()`: `work` is `Some(Rendered)` when the revision changes and not `Rendered` while it is unchanged, and the pixels inside the bounds change with the source.

Check pixels against an oracle derived from the fixture itself (its geometry, colors, or a fresh viewport drawing the same state), not against a readback of another frame.

When comparing debug on/off behavior, compare artifacts, surface actions, and application output before the optional final diagnostic overlay. `ViewportDebugOptions::retained_auto_overlay` shows what the surface cache did with each surface.

Then run:

```sh
cargo check -q -p rfgui
cargo doc -q -p rfgui --no-deps
git diff --check
```
