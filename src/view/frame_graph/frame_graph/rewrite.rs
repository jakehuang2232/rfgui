//! Graph rewrites: compile-time changes to how the declared graph executes.
//!
//! Rules read the declared graph and the live-pass set and add to one
//! [`RewritePlan`]. The declared passes, usages and textures are never
//! changed; later compile stages consume the plan instead.

use super::*;

/// An external target the compiler renders a declared texture into, in place
/// of allocating the texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalTextureBinding {
    /// The frame's surface color image.
    SurfaceColor,
    /// The frame's surface-sized depth/stencil attachment.
    SurfaceDepthStencil,
}

impl ExternalTextureBinding {
    fn attachment_target(self) -> AttachmentTarget {
        match self {
            Self::SurfaceColor | Self::SurfaceDepthStencil => AttachmentTarget::Surface,
        }
    }
}

pub(super) type TextureBindings = FxHashMap<TextureHandle, ExternalTextureBinding>;

/// What the rewrite stage decided for one compile.
#[derive(Clone, Debug, Default)]
pub(super) struct RewritePlan {
    /// Live passes that do not run.
    pub(super) eliminated_passes: FxHashSet<usize>,
    /// Passes whose output now leaves the graph, each mapped to the
    /// eliminated root pass it replaces.
    pub(super) promoted_roots: FxHashMap<usize, usize>,
    /// Declared textures rendered into an external target.
    pub(super) texture_bindings: TextureBindings,
}

impl RewritePlan {
    fn binds_surface(&self) -> bool {
        self.texture_bindings
            .values()
            .any(|binding| binding.attachment_target() == AttachmentTarget::Surface)
    }

    fn rewrite_target(&self, target: AttachmentTarget) -> AttachmentTarget {
        match target {
            AttachmentTarget::Texture(handle) => self
                .texture_bindings
                .get(&handle)
                .map_or(target, |binding| binding.attachment_target()),
            AttachmentTarget::Surface => target,
        }
    }

    /// `sinks` with each one on an eliminated pass moved to the pass that
    /// replaces it.
    pub(super) fn retarget_sinks(&self, sinks: &[ExternalSink]) -> Vec<ExternalSink> {
        sinks
            .iter()
            .map(|sink| {
                let ExternalSinkTarget::Pass(PassHandle(pass)) = sink.target else {
                    return *sink;
                };
                let replacement = self
                    .promoted_roots
                    .iter()
                    .find_map(|(&promoted, &replaced)| (replaced == pass).then_some(promoted));
                match replacement {
                    Some(promoted) => ExternalSink {
                        target: ExternalSinkTarget::Pass(PassHandle(promoted)),
                        ..*sink
                    },
                    None => *sink,
                }
            })
            .collect()
    }

    /// Point every attachment of a bound texture at its external target.
    pub(super) fn apply_to_descriptor(&self, descriptor: &mut PassDescriptor) {
        if self.texture_bindings.is_empty() {
            return;
        }
        let PassDetails::Graphics(graphics) = &mut descriptor.details else {
            return;
        };
        for attachment in &mut graphics.color_attachments {
            attachment.target = self.rewrite_target(attachment.target);
        }
        if let Some(attachment) = graphics.depth_stencil_attachment.as_mut() {
            attachment.target = self.rewrite_target(attachment.target);
        }
    }
}

/// Inputs every rule sees.
struct RewriteInputs<'a> {
    graph: &'a FrameGraph,
    live_passes: &'a FxHashSet<usize>,
    version_producers: &'a FxHashMap<ResourceVersionId, usize>,
    latest_resource_versions: &'a FxHashMap<ResourceHandle, ResourceVersionId>,
}

impl RewriteInputs<'_> {
    fn is_running(&self, plan: &RewritePlan, pass: usize) -> bool {
        self.live_passes.contains(&pass) && !plan.eliminated_passes.contains(&pass)
    }

    fn graphics(&self, pass: usize) -> Option<&GraphicsPassDescriptor> {
        match &self.graph.passes[pass].descriptor.details {
            PassDetails::Graphics(graphics) => Some(graphics),
            PassDetails::Compute(_) | PassDetails::Transfer(_) => None,
        }
    }

    fn is_sink_resource(&self, handle: TextureHandle) -> bool {
        self.graph.external_sinks.iter().any(|sink| {
            sink.target == ExternalSinkTarget::Resource(ResourceHandle::Texture(handle))
        })
    }
}

type RewriteRule = fn(&RewriteInputs<'_>, &mut RewritePlan);

/// Rules run in this order; each sees what earlier rules decided.
const REWRITE_RULES: &[RewriteRule] = &[forward_full_target_copy_to_surface];

impl FrameGraph {
    pub(super) fn plan_graph_rewrites(
        &self,
        live_passes: &FxHashSet<usize>,
        version_producers: &FxHashMap<ResourceVersionId, usize>,
        latest_resource_versions: &FxHashMap<ResourceHandle, ResourceVersionId>,
    ) -> RewritePlan {
        let inputs = RewriteInputs {
            graph: self,
            live_passes,
            version_producers,
            latest_resource_versions,
        };
        let mut plan = RewritePlan::default();
        for rule in REWRITE_RULES {
            rule(&inputs, &mut plan);
        }
        plan
    }
}

/// Render the source of a full-surface copy directly into the surface and
/// drop the copy, when that cannot change a presented pixel.
fn forward_full_target_copy_to_surface(inputs: &RewriteInputs<'_>, plan: &mut RewritePlan) {
    let Some(surface) = inputs.graph.surface_desc else {
        return;
    };
    if plan.binds_surface() {
        return;
    }
    // Forwarding requires the copy to be the only pass touching the surface,
    // so at most one surface copy can qualify; checking one keeps the rule
    // linear in the graph.
    let mut surface_copies = inputs
        .live_passes
        .iter()
        .copied()
        .filter(|&pass| inputs.is_running(plan, pass))
        .filter(|&pass| {
            inputs.graphics(pass).is_some_and(|graphics| {
                graphics.full_target_copy.is_some()
                    && graphics
                        .color_attachments
                        .iter()
                        .any(|attachment| attachment.target == AttachmentTarget::Surface)
            })
        });
    let (Some(copy_pass), None) = (surface_copies.next(), surface_copies.next()) else {
        return;
    };
    let Some(forwarding) = surface_forwarding(inputs, plan, &surface, copy_pass) else {
        return;
    };
    plan.eliminated_passes.insert(copy_pass);
    plan.promoted_roots
        .insert(forwarding.final_writer, copy_pass);
    plan.texture_bindings
        .insert(forwarding.color, ExternalTextureBinding::SurfaceColor);
    if let Some(depth_stencil) = forwarding.depth_stencil {
        plan.texture_bindings
            .insert(depth_stencil, ExternalTextureBinding::SurfaceDepthStencil);
    }
}

struct SurfaceForwarding {
    color: TextureHandle,
    depth_stencil: Option<TextureHandle>,
    /// The pass producing the color version the copy read.
    final_writer: usize,
}

/// Proves that rendering `copy_pass`'s source into the surface presents the
/// same pixels as running the copy.
fn surface_forwarding(
    inputs: &RewriteInputs<'_>,
    plan: &RewritePlan,
    surface: &SurfaceDesc,
    copy_pass: usize,
) -> Option<SurfaceForwarding> {
    let graph = inputs.graph;
    let copy_graphics = inputs.graphics(copy_pass)?;
    let copy = copy_graphics.full_target_copy?;
    let source = copy.source;
    let source_resource = ResourceHandle::Texture(source);

    // The copy writes exactly the surface and reads exactly its source.
    if copy_graphics.color_attachments.len() != 1
        || copy_graphics.color_attachments[0].target != AttachmentTarget::Surface
        || copy_graphics.depth_stencil_attachment.is_some()
    {
        return None;
    }
    let copy_usages = &graph.passes[copy_pass].usages;
    let [copy_read] = copy_usages.as_slice() else {
        return None;
    };
    if copy_read.resource != source_resource || copy_read.usage != ResourceUsage::SampledRead {
        return None;
    }
    // The source is frame-local, leaves the graph only through the copy, and
    // the copy reads its final contents.
    if graph.resource_metadata(source_resource).lifetime != ResourceLifetime::Transient
        || inputs.is_sink_resource(source)
    {
        return None;
    }
    let copied_version = copy_read.read_version?;
    if inputs.latest_resource_versions.get(&source_resource) != Some(&copied_version) {
        return None;
    }

    // The source matches the surface texel for texel.
    let desc = graph.textures.get(source.0 as usize)?;
    if desc.format() != surface.format
        || desc.width() != surface.width
        || desc.height() != surface.height
        || desc.origin() != (0, 0)
        || desc.dimension() != wgpu::TextureDimension::D2
        || desc.raster_scale().is_some()
        || desc.sample_count() != 1
        || surface.sample_count != 1
    {
        return None;
    }

    // Every other running use of the source is a color attachment write, and
    // nothing else touches the surface, whose contents are not versioned.
    let mut writers = Vec::new();
    for (pass, node) in graph.passes.iter().enumerate() {
        if pass == copy_pass || !inputs.is_running(plan, pass) {
            continue;
        }
        let mut writes_source = false;
        for usage in &node.usages {
            if usage.resource != source_resource {
                continue;
            }
            match usage.usage {
                ResourceUsage::ColorAttachmentWrite | ResourceUsage::Produced => {
                    writes_source = true
                }
                _ => return None,
            }
        }
        if let PassDetails::Graphics(graphics) = &node.descriptor.details
            && (graphics
                .color_attachments
                .iter()
                .any(|attachment| attachment.target == AttachmentTarget::Surface)
                || graphics
                    .depth_stencil_attachment
                    .is_some_and(|attachment| attachment.target == AttachmentTarget::Surface))
        {
            return None;
        }
        if writes_source {
            writers.push(pass);
        }
    }

    // Walk the source's versions back from the copied one. Each writer draws
    // only into the source, single-sampled, and either loads the previous
    // version or clears; the walk must reach every running writer.
    let requires_opaque = match copy.conversion {
        CopyConversion::Identity => false,
        CopyConversion::Unpremultiply => true,
    };
    let mut chain = Vec::new();
    let mut in_chain = vec![false; graph.passes.len()];
    let mut version = copied_version;
    loop {
        let writer = *inputs.version_producers.get(&version)?;
        if std::mem::replace(&mut in_chain[writer], true) {
            return None;
        }
        let graphics = inputs.graphics(writer)?;
        let [attachment] = graphics.color_attachments.as_slice() else {
            return None;
        };
        if attachment.target != AttachmentTarget::Texture(source)
            || resolve_target_for_attachment(attachment.target, graphics.sample_count).is_some()
            || resolve_pass_sample_count(graphics.sample_count) != 1
        {
            return None;
        }
        if requires_opaque && graphics.color_alpha_effect != ColorAlphaEffect::PreservesOpaque {
            return None;
        }
        chain.push(writer);
        let previous = graph.passes[writer]
            .usages
            .iter()
            .filter(|usage| usage.resource == source_resource)
            .find_map(|usage| usage.read_version);
        match (attachment.load_op, previous) {
            (AttachmentLoadOp::Load, Some(previous)) => version = previous,
            // A load with no earlier version starts from the compiler's
            // transparent clear, which the surface would not get.
            (AttachmentLoadOp::Load, None) => return None,
            (AttachmentLoadOp::Clear(color), None) => {
                if requires_opaque && color[3] != 1.0 {
                    return None;
                }
                break;
            }
            (AttachmentLoadOp::Clear(_), Some(_)) => return None,
        }
    }
    if chain.len() != writers.len() {
        return None;
    }
    chain.reverse();

    let depth_stencil = forwardable_depth_stencil(inputs, plan, surface, &chain, &in_chain)?;
    Some(SurfaceForwarding {
        color: source,
        depth_stencil,
        final_writer: *chain.last()?,
    })
}

/// The depth/stencil texture the source's writers share, when it can become
/// the surface's depth/stencil attachment. `Some(None)` means the writers use
/// none; `None` means forwarding is not possible.
fn forwardable_depth_stencil(
    inputs: &RewriteInputs<'_>,
    plan: &RewritePlan,
    surface: &SurfaceDesc,
    writers_in_order: &[usize],
    is_writer: &[bool],
) -> Option<Option<TextureHandle>> {
    let graph = inputs.graph;
    let mut depth_stencil = None;
    let mut uses_depth = false;
    let mut uses_stencil = false;
    for &writer in writers_in_order {
        let Some(attachment) = inputs.graphics(writer)?.depth_stencil_attachment else {
            continue;
        };
        let AttachmentTarget::Texture(handle) = attachment.target else {
            return None;
        };
        if depth_stencil.is_some_and(|existing| existing != handle) {
            return None;
        }
        depth_stencil = Some(handle);
        uses_depth |= attachment.depth.is_some();
        uses_stencil |= attachment.stencil.is_some();
    }
    let Some(handle) = depth_stencil else {
        return Some(None);
    };
    let resource = ResourceHandle::Texture(handle);
    if graph.resource_metadata(resource).lifetime != ResourceLifetime::Transient
        || inputs.is_sink_resource(handle)
    {
        return None;
    }
    let desc = graph.textures.get(handle.0 as usize)?;
    if surface.depth_stencil_format != Some(desc.format())
        || desc.width() != surface.width
        || desc.height() != surface.height
        || desc.origin() != (0, 0)
        || desc.dimension() != wgpu::TextureDimension::D2
        || desc.raster_scale().is_some()
        || desc.sample_count() != surface.sample_count
    {
        return None;
    }
    // Only the source's writers use it, and only as their depth/stencil.
    for (pass, node) in graph.passes.iter().enumerate() {
        if !inputs.is_running(plan, pass) {
            continue;
        }
        for usage in node
            .usages
            .iter()
            .filter(|usage| usage.resource == resource)
        {
            if !matches!(
                usage.usage,
                ResourceUsage::DepthRead
                    | ResourceUsage::DepthWrite
                    | ResourceUsage::StencilRead
                    | ResourceUsage::StencilWrite
            ) || !is_writer[pass]
            {
                return None;
            }
        }
    }
    // The surface depth/stencil holds stale contents, so the first use clears
    // every aspect any use reads or writes.
    let first = writers_in_order.iter().find_map(|&writer| {
        inputs
            .graphics(writer)
            .and_then(|graphics| graphics.depth_stencil_attachment)
    })?;
    let clears_depth = first
        .depth
        .is_some_and(|depth| matches!(depth.load_op, AttachmentLoadOp::Clear(_)));
    let clears_stencil = first
        .stencil
        .is_some_and(|stencil| matches!(stencil.load_op, AttachmentLoadOp::Clear(_)));
    if (uses_depth && !clears_depth) || (uses_stencil && !clears_stencil) {
        return None;
    }
    Some(Some(handle))
}
