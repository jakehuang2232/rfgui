//! Drawing the root target straight into the surface.
//!
//! When a pass copies a whole texture to the surface, and drawing into the
//! surface instead would present the same pixels, the texture's writers are
//! pointed at the surface and the copy is dropped. Each condition is a
//! separate check, so the result can name the one that failed.

use rustc_hash::FxHashMap;

use super::attachments::{ColorAttachment, DepthStencilAttachment};
use super::command::SideEffects;
use super::cut::LogicalPass;
use super::input::{InputIndex, ResourceDesc, ResourceId, TargetCopy};
use crate::view::frame_graph::frame_graph::{
    AttachmentLoadOp, ColorAlphaEffect, CopyConversion, ResourceLifetime, SurfaceDesc,
};

/// The change the rewrite makes to the live passes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceForwarding {
    /// The texture drawn into the surface instead of being allocated.
    pub color: ResourceId,
    /// The texture replaced by the surface's depth/stencil attachment.
    pub depth_stencil: Option<ResourceId>,
    /// The passes now drawing into the surface, in version order.
    pub rebound_passes: Vec<usize>,
    /// The copy, which no longer runs.
    pub removed_pass: usize,
    /// The pass that leaves the surface's final contents in its place.
    pub new_root: usize,
}

/// The condition that kept the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForwardingRefusal {
    NoSurface,
    /// Not exactly one live pass is a full copy to the surface.
    NoSingleSurfaceCopy,
    /// The copy uses more than its source and the surface color, or does
    /// something it does not declare.
    CopyDoesMore,
    /// The source is not transient, is used outside the graph, or is written
    /// again after the copy.
    SourceOutlivesCopy,
    /// The source does not match the surface texel for texel.
    SourceDiffersFromSurface,
    /// Something other than color attachment writes uses the source, or
    /// another pass uses the surface.
    SourceOrSurfaceShared,
    /// A writer has other color attachments or draws multisampled.
    WriterDrawsMore,
    /// The source's contents do not start from a declared clear.
    NotStartedByClear,
    /// A live writer's result does not reach the copied version.
    WriterNotCopied,
    /// The copy divides by alpha, and alpha may not be 1 everywhere.
    AlphaMayChange,
    /// The writers use several depth/stencil textures, or one that outlives
    /// the frame.
    DepthStencilOutlivesWriters,
    /// The depth/stencil texture does not match the surface's.
    DepthStencilDiffersFromSurface,
    /// Something else uses the depth/stencil texture.
    DepthStencilShared,
    /// The first use does not clear every aspect the writers use, and the
    /// surface's attachment holds stale contents.
    DepthStencilNotCleared,
}

pub(super) fn plan(
    index: &InputIndex<'_>,
    passes: &[LogicalPass],
    live: &[bool],
) -> Result<SurfaceForwarding, ForwardingRefusal> {
    let surface = index
        .input
        .surface
        .as_ref()
        .ok_or(ForwardingRefusal::NoSurface)?;
    let rules = Rules {
        index,
        surface,
        passes,
        live,
    };
    let (copy_pass, copy) = rules.surface_copy()?;
    let source = copy.source;
    rules.check_copy_does_nothing_else(copy_pass, source)?;
    rules.check_source_ends_with_copy(copy_pass, source)?;
    rules.check_source_matches_surface(source)?;
    let writers = rules.source_writers(copy_pass, source)?;
    rules.check_writers_draw_only_source(&writers, source)?;
    let chain = rules.chain_from_clear(copy_pass, source)?;
    rules.check_all_writers_copied(&writers, &chain)?;
    rules.check_alpha_stays_opaque(&chain, copy.conversion)?;
    let depth_stencil = rules.shared_depth_stencil(&chain)?;
    if let Some(resource) = depth_stencil {
        rules.check_depth_stencil_matches_surface(resource)?;
        rules.check_depth_stencil_is_private(&chain, resource)?;
        rules.check_depth_stencil_starts_cleared(&chain)?;
    }
    let new_root = *chain.last().ok_or(ForwardingRefusal::NotStartedByClear)?;
    Ok(SurfaceForwarding {
        color: source,
        depth_stencil,
        rebound_passes: chain,
        removed_pass: copy_pass,
        new_root,
    })
}

impl SurfaceForwarding {
    pub(super) fn apply(&self, passes: &mut [LogicalPass], live: &mut [bool]) {
        live[self.removed_pass] = false;
        let depth_stencil = self
            .depth_stencil
            .map(|resource| (resource, ResourceId::SurfaceDepthStencil));
        for &position in &self.rebound_passes {
            let pass = &mut passes[position];
            for (from, to) in
                std::iter::once((self.color, ResourceId::SurfaceColor)).chain(depth_stencil)
            {
                for resource_use in &mut pass.uses {
                    if resource_use.resource == from {
                        resource_use.resource = to;
                    }
                }
                if let Some(attachments) = &mut pass.attachments {
                    attachments.rebind(from, to);
                }
            }
        }
    }
}

struct Rules<'a> {
    index: &'a InputIndex<'a>,
    surface: &'a SurfaceDesc,
    passes: &'a [LogicalPass],
    live: &'a [bool],
}

impl<'a> Rules<'a> {
    fn live_passes(&self) -> impl Iterator<Item = (usize, &'a LogicalPass)> + use<'a> {
        let live = self.live;
        self.passes
            .iter()
            .enumerate()
            .filter(move |(position, _)| live[*position])
    }

    /// The pass's color attachment, if it has exactly one.
    fn only_color(&self, position: usize) -> Option<&'a ColorAttachment> {
        match self.passes[position]
            .attachments
            .as_ref()?
            .colors
            .as_slice()
        {
            [color] => Some(color),
            _ => None,
        }
    }

    fn depth_stencil(&self, position: usize) -> Option<DepthStencilAttachment> {
        self.passes[position].attachments.as_ref()?.depth_stencil
    }

    fn is_transient(&self, resource: ResourceId) -> bool {
        self.index
            .info(resource)
            .and_then(|info| info.decl)
            .is_some_and(|decl| decl.lifetime == ResourceLifetime::Transient)
    }

    fn is_exported(&self, resource: ResourceId) -> bool {
        self.live_passes().any(|(_, pass)| {
            pass.resource_use(resource)
                .is_some_and(|resource_use| pass.exports(resource_use))
        })
    }

    fn matches_surface(&self, resource: ResourceId, format: Option<wgpu::TextureFormat>) -> bool {
        let decl = self.index.info(resource).and_then(|info| info.decl);
        let Some(ResourceDesc::Texture(desc)) = decl.map(|decl| &decl.desc) else {
            return false;
        };
        Some(desc.format()) == format
            && desc.width() == self.surface.width
            && desc.height() == self.surface.height
            && desc.origin() == (0, 0)
            && desc.dimension() == wgpu::TextureDimension::D2
            && desc.raster_scale().is_none()
            && desc.sample_count() == self.surface.sample_count
    }

    /// Other uses of the surface refuse the rewrite anyway, so at most one
    /// copy can qualify.
    fn surface_copy(&self) -> Result<(usize, TargetCopy), ForwardingRefusal> {
        let mut copies = self.live_passes().filter_map(|(position, pass)| {
            let copy = pass.full_target_copy?;
            let attachments = pass.attachments.as_ref()?;
            attachments
                .attaches(ResourceId::SurfaceColor)
                .then_some((position, copy))
        });
        match (copies.next(), copies.next()) {
            (Some(copy), None) => Ok(copy),
            _ => Err(ForwardingRefusal::NoSingleSurfaceCopy),
        }
    }

    fn check_copy_does_nothing_else(
        &self,
        copy_pass: usize,
        source: ResourceId,
    ) -> Result<(), ForwardingRefusal> {
        let pass = &self.passes[copy_pass];
        // The copy writes nothing but the surface, so an external output it
        // declares is the presentation, which the rewrite keeps.
        let draws_only_surface = self
            .only_color(copy_pass)
            .is_some_and(|color| color.resource == ResourceId::SurfaceColor);
        let samples_source = pass
            .resource_use(source)
            .is_some_and(|resource_use| !resource_use.attachment && !resource_use.writes);
        if draws_only_surface
            && samples_source
            && pass.uses.len() == 2
            && SideEffects::EXTERNAL_OUTPUT.contains(pass.side_effects)
        {
            Ok(())
        } else {
            Err(ForwardingRefusal::CopyDoesMore)
        }
    }

    fn check_source_ends_with_copy(
        &self,
        copy_pass: usize,
        source: ResourceId,
    ) -> Result<(), ForwardingRefusal> {
        let copied = self.passes[copy_pass]
            .resource_use(source)
            .and_then(|resource_use| resource_use.read_version);
        let latest = self
            .passes
            .iter()
            .filter_map(|pass| pass.resource_use(source)?.write_version)
            .max();
        if self.is_transient(source)
            && !self.is_exported(source)
            && copied.is_some()
            && copied == latest
        {
            Ok(())
        } else {
            Err(ForwardingRefusal::SourceOutlivesCopy)
        }
    }

    fn check_source_matches_surface(&self, source: ResourceId) -> Result<(), ForwardingRefusal> {
        if self.surface.sample_count == 1 && self.matches_surface(source, Some(self.surface.format))
        {
            Ok(())
        } else {
            Err(ForwardingRefusal::SourceDiffersFromSurface)
        }
    }

    /// The live passes that write the source.
    fn source_writers(
        &self,
        copy_pass: usize,
        source: ResourceId,
    ) -> Result<Vec<usize>, ForwardingRefusal> {
        let mut writers = Vec::new();
        for (position, pass) in self.live_passes().filter(|(pass, _)| *pass != copy_pass) {
            for resource_use in &pass.uses {
                match resource_use.resource {
                    ResourceId::SurfaceColor | ResourceId::SurfaceDepthStencil => {
                        return Err(ForwardingRefusal::SourceOrSurfaceShared);
                    }
                    resource if resource != source => {}
                    _ if resource_use.attachment => writers.push(position),
                    _ => return Err(ForwardingRefusal::SourceOrSurfaceShared),
                }
            }
        }
        Ok(writers)
    }

    fn check_writers_draw_only_source(
        &self,
        writers: &[usize],
        source: ResourceId,
    ) -> Result<(), ForwardingRefusal> {
        let draws_only_source = |&position: &usize| {
            self.only_color(position)
                .is_some_and(|color| color.resource == source)
                && self.passes[position]
                    .attachments
                    .as_ref()
                    .is_some_and(|attachments| attachments.sample_count == 1)
        };
        if writers.iter().all(draws_only_source) {
            Ok(())
        } else {
            Err(ForwardingRefusal::WriterDrawsMore)
        }
    }

    /// Walks the source's versions back from the copied one to the clear they
    /// start from, and returns their writers in version order.
    ///
    /// Only a declared clear counts. Loading a texture that holds nothing
    /// starts from transparent, which the surface would not show.
    fn chain_from_clear(
        &self,
        copy_pass: usize,
        source: ResourceId,
    ) -> Result<Vec<usize>, ForwardingRefusal> {
        let producers: FxHashMap<u32, usize> = self
            .live_passes()
            .filter_map(|(position, pass)| {
                Some((pass.resource_use(source)?.write_version?, position))
            })
            .collect();
        let mut chain = Vec::new();
        let mut version = self.passes[copy_pass]
            .resource_use(source)
            .and_then(|resource_use| resource_use.read_version);
        loop {
            // Versions only decrease along the walk, so it ends.
            let writer = version
                .and_then(|version| producers.get(&version).copied())
                .ok_or(ForwardingRefusal::NotStartedByClear)?;
            chain.push(writer);
            let previous = self.passes[writer]
                .resource_use(source)
                .and_then(|resource_use| resource_use.read_version);
            let load_op = self
                .only_color(writer)
                .map(|color| color.declared.load_op)
                .ok_or(ForwardingRefusal::WriterDrawsMore)?;
            match (load_op, previous) {
                (AttachmentLoadOp::Load, Some(_)) => version = previous,
                (AttachmentLoadOp::Clear(_), None) => break,
                (AttachmentLoadOp::Load, None) | (AttachmentLoadOp::Clear(_), Some(_)) => {
                    return Err(ForwardingRefusal::NotStartedByClear);
                }
            }
        }
        chain.reverse();
        Ok(chain)
    }

    fn check_all_writers_copied(
        &self,
        writers: &[usize],
        chain: &[usize],
    ) -> Result<(), ForwardingRefusal> {
        // Every pass in the chain is a live writer, so equal counts mean
        // equal sets.
        if writers.len() == chain.len() {
            Ok(())
        } else {
            Err(ForwardingRefusal::WriterNotCopied)
        }
    }

    fn check_alpha_stays_opaque(
        &self,
        chain: &[usize],
        conversion: CopyConversion,
    ) -> Result<(), ForwardingRefusal> {
        if conversion == CopyConversion::Identity {
            return Ok(());
        }
        let starts_opaque = chain
            .first()
            .and_then(|&position| self.only_color(position))
            .is_some_and(|color| {
                matches!(color.declared.load_op, AttachmentLoadOp::Clear([.., alpha]) if alpha == 1.0)
            });
        let stays_opaque = chain.iter().all(|&position| {
            self.passes[position].alpha_effect == ColorAlphaEffect::PreservesOpaque
        });
        if starts_opaque && stays_opaque {
            Ok(())
        } else {
            Err(ForwardingRefusal::AlphaMayChange)
        }
    }

    /// The one depth/stencil texture the writers use, if they use any.
    fn shared_depth_stencil(
        &self,
        chain: &[usize],
    ) -> Result<Option<ResourceId>, ForwardingRefusal> {
        let mut used = chain
            .iter()
            .filter_map(|&position| self.depth_stencil(position))
            .map(|attachment| attachment.resource);
        let Some(resource) = used.next() else {
            return Ok(None);
        };
        if used.all(|other| other == resource)
            && self.is_transient(resource)
            && !self.is_exported(resource)
        {
            Ok(Some(resource))
        } else {
            Err(ForwardingRefusal::DepthStencilOutlivesWriters)
        }
    }

    fn check_depth_stencil_matches_surface(
        &self,
        resource: ResourceId,
    ) -> Result<(), ForwardingRefusal> {
        // A surface without a depth/stencil attachment has no format to match.
        if self.surface.depth_stencil_format.is_some()
            && self.matches_surface(resource, self.surface.depth_stencil_format)
        {
            Ok(())
        } else {
            Err(ForwardingRefusal::DepthStencilDiffersFromSurface)
        }
    }

    fn check_depth_stencil_is_private(
        &self,
        chain: &[usize],
        resource: ResourceId,
    ) -> Result<(), ForwardingRefusal> {
        let mut users = 0;
        for (_, pass) in self.live_passes() {
            match pass.resource_use(resource) {
                Some(resource_use) if !resource_use.attachment => {
                    return Err(ForwardingRefusal::DepthStencilShared);
                }
                Some(_) => users += 1,
                None => {}
            }
        }
        let writers = chain
            .iter()
            .filter(|&&position| self.depth_stencil(position).is_some())
            .count();
        if users == writers {
            Ok(())
        } else {
            Err(ForwardingRefusal::DepthStencilShared)
        }
    }

    fn check_depth_stencil_starts_cleared(&self, chain: &[usize]) -> Result<(), ForwardingRefusal> {
        let mut attachments = chain
            .iter()
            .filter_map(|&position| self.depth_stencil(position))
            .peekable();
        let Some(&first) = attachments.peek() else {
            return Ok(());
        };
        let clears_depth = first
            .depth
            .is_some_and(|depth| matches!(depth.declared_load_op, AttachmentLoadOp::Clear(_)));
        let clears_stencil = first
            .stencil
            .is_some_and(|stencil| matches!(stencil.declared_load_op, AttachmentLoadOp::Clear(_)));
        if attachments.all(|used| {
            (clears_depth || used.depth.is_none()) && (clears_stencil || used.stencil.is_none())
        }) {
            Ok(())
        } else {
            Err(ForwardingRefusal::DepthStencilNotCleared)
        }
    }
}
