use super::lifecycle_tests::{begin, probe};
use super::*;
use crate::view::frame_graph::slot::InSlot;
use crate::view::frame_graph::texture_resource::TextureResource;
use crate::view::frame_graph::{
    FrameResourceContext, GraphicsColorAttachmentOps, GraphicsPassBuilder,
};
use crate::view::gpu_paint::{GpuPaintGraph, GpuPaintPasses, GpuPaintTexture, GpuPaintWork};
use crate::view::render_pass::{GraphicsCtx, GraphicsPass};
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    static CREATED: Cell<usize> = const { Cell::new(0) };
    static BUILT: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Defect {
    TwoWriters,
    Cycle,
    NoOutput,
    ReadsUnwritten,
    KeepsLastFrame,
    DrawsToSurface,
    TextureTooLarge,
    PanicsInBuild,
    PanicsInSetup,
    PanicsInExecute,
}

/// Adds two colors, each filled into a texture of its own, and copies the sum
/// into the output.
#[derive(Clone, Debug)]
pub(super) struct Sum {
    colors: [[f64; 4]; 2],
    is_reversed: bool,
    defect: Option<Defect>,
}

impl GpuPaintPasses for Sum {
    type Resources = wgpu::RenderPipeline;

    fn create_resources(device: &wgpu::Device) -> Self::Resources {
        CREATED.set(CREATED.get() + 1);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                r#"
                @group(0) @binding(0) var a: texture_2d<f32>;
                @group(0) @binding(1) var b: texture_2d<f32>;
                @vertex fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                    return vec4(vec2(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
                }
                @fragment fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
                    let p = vec2<i32>(at.xy);
                    return max(textureLoad(a, p, 0), textureLoad(b, p, 0));
                }
                "#
                .into(),
            ),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: None,
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: None,
                targets: &[Some(GpuPaintGraph::OUTPUT_FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    fn build(&self, pipeline: &Rc<Self::Resources>, graph: &mut GpuPaintGraph<'_>) {
        BUILT.set(BUILT.get() + 1);
        let output = graph.output();
        let desc = graph.output_desc();
        let [a, b, sum] = [(); 3].map(|()| graph.declare_texture(desc.clone()));
        let fill = |output, color| Fill {
            output: Some(output),
            ops: GraphicsColorAttachmentOps::clear(color),
        };
        let add = |a, b, output| Add {
            sources: [a, b],
            inputs: Default::default(),
            output,
            pipeline: pipeline.clone(),
        };
        if self.is_reversed {
            graph.add_graphics_pass(add(sum, sum, output));
            graph.add_graphics_pass(add(a, b, sum));
            graph.add_graphics_pass(fill(b, self.colors[1]));
            graph.add_graphics_pass(fill(a, self.colors[0]));
            return;
        }
        graph.add_graphics_pass(fill(a, self.colors[0]));
        graph.add_graphics_pass(fill(b, self.colors[1]));
        graph.add_graphics_pass(add(a, b, sum));
        let load = GraphicsColorAttachmentOps::load();
        match self.defect {
            None => {}
            Some(Defect::TwoWriters) => graph.add_graphics_pass(fill(a, self.colors[0])),
            Some(Defect::NoOutput) => return,
            Some(Defect::Cycle) => {
                let [x, y] = [(); 2].map(|()| graph.declare_texture(desc.clone()));
                graph.add_graphics_pass(add(y, y, x));
                graph.add_graphics_pass(add(x, x, y));
                return graph.add_graphics_pass(add(x, y, output));
            }
            Some(Defect::ReadsUnwritten) => {
                let empty = graph.declare_texture(desc);
                return graph.add_graphics_pass(add(empty, empty, output));
            }
            Some(Defect::KeepsLastFrame) => {
                return graph.add_graphics_pass(Fill {
                    output: Some(output),
                    ops: load,
                });
            }
            Some(Defect::DrawsToSurface) => graph.add_graphics_pass(Fill {
                output: None,
                ops: load,
            }),
            Some(Defect::TextureTooLarge) => {
                let large = graph.declare_texture(desc.with_size(1 << 20, 1));
                graph.add_graphics_pass(fill(large, self.colors[0]));
                return graph.add_graphics_pass(add(large, large, output));
            }
            Some(Defect::PanicsInBuild) => panic!("build failed"),
            Some(Defect::PanicsInSetup | Defect::PanicsInExecute) => {
                return graph.add_graphics_pass(Panics {
                    output,
                    in_setup: self.defect == Some(Defect::PanicsInSetup),
                });
            }
        }
        graph.add_graphics_pass(add(sum, sum, output));
    }
}

struct Fill {
    /// The surface if there is none.
    output: Option<GpuPaintTexture>,
    ops: GraphicsColorAttachmentOps,
}
impl GraphicsPass for Fill {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        match &self.output {
            Some(output) => builder.write_color(output, self.ops),
            None => builder.write_surface_color(self.ops),
        }
    }
    fn execute(&mut self, _: &mut GraphicsCtx<'_, '_, '_, '_>) {}
}

struct Add {
    sources: [GpuPaintTexture; 2],
    inputs: [InSlot<TextureResource, ()>; 2],
    output: GpuPaintTexture,
    pipeline: Rc<wgpu::RenderPipeline>,
}
impl GraphicsPass for Add {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        for (input, source) in self.inputs.iter_mut().zip(&self.sources) {
            builder.read_texture(input, source);
        }
        builder.write_color(&self.output, GraphicsColorAttachmentOps::clear([0.0; 4]));
    }
    fn execute(&mut self, ctx: &mut GraphicsCtx<'_, '_, '_, '_>) {
        let [a, b] = self.inputs.map(|input| {
            let handle = input.handle().unwrap();
            ctx.frame_resources().texture_view(handle).unwrap()
        });
        let device = ctx.viewport().device().unwrap();
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&a),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&b),
                },
            ],
        });
        ctx.set_pipeline(&self.pipeline);
        ctx.set_bind_group(0, &bindings, &[]);
        ctx.draw(0..3, 0..1);
    }
}

struct Panics {
    output: GpuPaintTexture,
    in_setup: bool,
}
impl GraphicsPass for Panics {
    fn setup(&mut self, builder: &mut GraphicsPassBuilder<'_, '_>) {
        assert!(!self.in_setup, "setup failed");
        builder.write_color(&self.output, GraphicsColorAttachmentOps::clear([1.0; 4]));
    }
    fn execute(&mut self, _: &mut GraphicsCtx<'_, '_, '_, '_>) {
        panic!("execute failed");
    }
}

const RED: [f64; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f64; 4] = [0.0, 1.0, 0.0, 1.0];

fn sum(colors: [[f64; 4]; 2]) -> Sum {
    Sum {
        colors,
        is_reversed: false,
        defect: None,
    }
}

/// A viewport with a host drawn by passes, next to a native element.
fn viewport(passes: Sum) -> (Viewport, NodeKey) {
    let (arena, root, host, _) = scene();
    let mut v = Viewport::new();
    v.install_single_viewport_scene_for_test(arena, root);
    change(&mut v, host, passes);
    (v, host)
}

fn change(v: &mut Viewport, host: NodeKey, passes: Sum) {
    let mut node = v.node_arena().get_mut(host).unwrap();
    let host = node.element.as_any_mut().downcast_mut::<GpuHost>().unwrap();
    host.passes = Some(passes);
    host.revision += 1;
    host.dirty = DirtyFlags::PAINT;
}

/// Renders a frame, and checks the host and the element beside it.
fn expect(
    v: &mut Viewport,
    gpu: &NativeGpu,
    host: [u8; 4],
    what: &str,
) -> Result<Option<GpuPaintWork>, String> {
    begin(v, gpu, 1)?;
    let observed = v.render_single_viewport_scene_for_test()?;
    let pixels = read_submitted_texture(&observed.texture, gpu, [80, 64])?;
    probe(&pixels, 1, [8, 12], host, what);
    probe(&pixels, 1, [44, 12], [0, 0, 255, 128], what);
    let sources = v.gpu_paint_observations();
    Ok(sources.first().and_then(|source| source.work))
}

/// The passes run in the order of what they read, only when the revision
/// changes, and share what lasts longer than a frame.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn passes_draw_a_source_when_its_revision_changes() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().unwrap();
    let yellow = [255, 255, 0, 128];
    let (mut v, host) = viewport(sum([RED, GREEN]));
    let counts = || (CREATED.get(), BUILT.get());
    let start = counts();
    let since = || (counts().0 - start.0, counts().1 - start.1);

    let work = expect(&mut v, gpu, yellow, "the first frame")?;
    assert_eq!((work, since()), (Some(GpuPaintWork::Rendered), (1, 1)));
    expect(&mut v, gpu, yellow, "an unchanged frame")?;
    assert_eq!(since(), (1, 1));

    change(&mut v, host, sum([RED, RED]));
    expect(&mut v, gpu, [255, 0, 0, 128], "another revision")?;
    assert_eq!(since(), (1, 2));

    let reversed = Sum {
        is_reversed: true,
        ..sum([RED, GREEN])
    };
    change(&mut v, host, reversed);
    expect(&mut v, gpu, yellow, "added in reverse")?;

    v.release_render_resource_caches();
    expect(&mut v, gpu, yellow, "after the resources are gone")?;
    assert_eq!(since(), (2, 4));
    Ok(())
}

/// Whatever is wrong with the passes of a source, the rest of the frame is
/// drawn, and an earlier picture of the source is not.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn defective_passes_leave_out_only_their_source() -> Result<(), String> {
    let gpu = native_gpu_test_context()?;
    let gpu = gpu.as_ref().unwrap();
    for defect in [
        Defect::TwoWriters,
        Defect::Cycle,
        Defect::NoOutput,
        Defect::ReadsUnwritten,
        Defect::KeepsLastFrame,
        Defect::DrawsToSurface,
        Defect::TextureTooLarge,
        Defect::PanicsInBuild,
        Defect::PanicsInSetup,
        Defect::PanicsInExecute,
    ] {
        let good = sum([RED, GREEN]);
        let (mut v, host) = viewport(good.clone());
        let what = format!("{defect:?}");
        expect(&mut v, gpu, [255, 255, 0, 128], &what)?;
        let defective = Sum {
            defect: Some(defect),
            ..good.clone()
        };
        change(&mut v, host, defective);
        for _ in 0..2 {
            expect(&mut v, gpu, [0; 4], &what)?;
        }
        change(&mut v, host, good);
        expect(&mut v, gpu, [255, 255, 0, 128], &what)?;
    }
    Ok(())
}
