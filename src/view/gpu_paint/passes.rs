//! Sources drawn by render passes of their author. The author says which
//! passes there are and what they read and write; the frame graph orders them
//! and provides the resources.
use std::any::{Any, TypeId};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::view::frame_graph::slot::OutSlot;
use crate::view::frame_graph::texture_resource::TextureResource;
use crate::view::frame_graph::{FrameGraph, TextureDesc, panic_message};
use crate::view::render_pass::GraphicsPass;

/// A texture the passes of one source share.
pub type GpuPaintTexture = OutSlot<TextureResource, ()>;

/// The render passes that draw a [`GpuPaintSource`](super::GpuPaintSource).
///
/// Implement it for a type that holds everything the picture depends on, such
/// as positions and colors. As for any source, new values need a new revision.
pub trait GpuPaintPasses: Send + Sync + 'static {
    /// What the passes need for longer than a frame, such as pipelines.
    type Resources: 'static;

    /// Runs once per viewport for all sources of this type, and again after
    /// the viewport lost its device.
    fn create_resources(device: &wgpu::Device) -> Self::Resources;

    /// Adds the passes that draw [`GpuPaintGraph::output`]. It only runs in
    /// frames that have to draw the picture again.
    fn build(&self, resources: &Rc<Self::Resources>, graph: &mut GpuPaintGraph<'_>);
}

/// The part of a frame's graph that belongs to one source.
///
/// The passes run in the order their resources ask for, whichever was added
/// first. A pass whose output nothing reads does not run. Each texture is
/// written by a single pass, which has to clear it, since a texture starts
/// out with undefined contents.
///
/// If the passes break one of these rules, or one of them fails, the source is
/// left out of the frame and everything else is drawn.
pub struct GpuPaintGraph<'a> {
    graph: &'a mut FrameGraph,
    output: GpuPaintTexture,
}

impl GpuPaintGraph<'_> {
    /// The format of the output, for creating pipelines. A source
    /// [with extended output](super::GpuPaintSource::with_extended_output) has
    /// [`EXTENDED_OUTPUT_FORMAT`](Self::EXTENDED_OUTPUT_FORMAT) instead.
    pub const OUTPUT_FORMAT: wgpu::TextureFormat = super::OUTPUT_FORMAT;
    /// The format of an extended output.
    pub const EXTENDED_OUTPUT_FORMAT: wgpu::TextureFormat = super::EXTENDED_OUTPUT_FORMAT;

    /// The format that the output of this source has.
    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output_desc().format()
    }

    /// The picture. It holds premultiplied colors, and is composited like any
    /// other content.
    pub fn output(&self) -> GpuPaintTexture {
        self.output
    }

    /// Describes the output, to derive textures from. Its size is the extent
    /// of the source, or less if the device has no textures of that size.
    pub fn output_desc(&self) -> TextureDesc {
        let output = self.output.handle();
        output
            .and_then(|output| self.graph.texture_desc(output))
            .expect("the output is declared before the passes")
    }

    /// A texture that lasts for this frame. It has exactly the size of
    /// `desc`, so covering clip space covers all of it.
    pub fn declare_texture(&mut self, desc: TextureDesc) -> GpuPaintTexture {
        self.graph.declare_texture(desc.with_exact_extent())
    }

    pub fn add_graphics_pass(&mut self, pass: impl GraphicsPass + 'static) {
        self.graph.add_graphics_pass(pass);
    }
}

pub(crate) type PassResources = Rc<dyn Any>;

/// What `create_resources` returned, or why there is nothing, by the type of
/// the passes.
pub(crate) type PassResourcesByType = FxHashMap<TypeId, Result<PassResources, String>>;

/// [`GpuPaintPasses`] of any type.
pub(crate) trait AnyPasses: Send + Sync {
    /// Identifies the type of the passes, and thereby their resources.
    fn passes_type(&self) -> TypeId;
    fn create_resources(&self, device: &wgpu::Device) -> Result<PassResources, String>;
    fn build(&self, resources: &PassResources, graph: &mut GpuPaintGraph<'_>);
}

impl<P: GpuPaintPasses> AnyPasses for P {
    fn passes_type(&self) -> TypeId {
        TypeId::of::<P>()
    }

    fn create_resources(&self, device: &wgpu::Device) -> Result<PassResources, String> {
        catch_unwind(AssertUnwindSafe(|| {
            Rc::new(P::create_resources(device)) as PassResources
        }))
        .map_err(|payload| {
            let reason = panic_message(&*payload);
            format!("creating its resources failed ({reason})")
        })
    }

    fn build(&self, resources: &PassResources, graph: &mut GpuPaintGraph<'_>) {
        let resources = Rc::clone(resources)
            .downcast()
            .expect("resources are kept by the type of the passes");
        GpuPaintPasses::build(self, &resources, graph);
    }
}

/// Adds the passes that draw `output`, which was just declared. Adds nothing
/// if they cannot be part of a frame, and returns why.
pub(super) fn add_passes(
    passes: &Arc<dyn AnyPasses>,
    graph: &mut FrameGraph,
    output: GpuPaintTexture,
) -> Result<(), String> {
    let resources = match graph.gpu_paint_pass_resources(passes.passes_type()) {
        Some(resources) => resources.clone()?,
        None => return Err("there is no device".into()),
    };
    let start = graph.mark();
    let built = catch_unwind(AssertUnwindSafe(|| {
        passes.build(
            &resources,
            &mut GpuPaintGraph {
                graph: &mut *graph,
                output,
            },
        );
    }));
    let added = match built {
        Ok(()) => graph.adopt_generators(&start, output),
        Err(payload) => Err(format!("it failed ({})", panic_message(&*payload))),
    };
    if added.is_err() {
        graph.roll_back(start);
    }
    added
}
