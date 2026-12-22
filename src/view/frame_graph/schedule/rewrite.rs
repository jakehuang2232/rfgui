//! Drawing the root target straight into the surface.
//!
//! When a pass copies a whole texture to the surface, and drawing into the
//! surface instead would present the same pixels, the texture's writers are
//! pointed at the surface and the copy is dropped. Each condition is a
//! separate check, so the result can name the one that failed.
//!
//! Most conditions only depend on the structure and are settled with it. The
//! ones about sizes, formats and a clear value are checked every frame.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::attachments::{AspectAttachment, ColorAttachment, DepthStencilAttachment};
use super::command::SideEffects;
use super::cut::LogicalPass;
use super::input::{ResourceDesc, ResourceId, TargetCopy};
use super::values::FrameValues;
use crate::view::frame_graph::frame_graph::{AttachmentLoadOp, ColorAlphaEffect, CopyConversion};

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

/// A rewrite the structure allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ForwardingCandidate {
    forwarding: Rc<SurfaceForwarding>,
    /// The copy divides by alpha, so the writers have to start from alpha 1.
    needs_opaque_clear: bool,
}

/// Checks every condition that sizes, formats and clear values have no part
/// in. `carried_over` are the resources that outlive the frame.
pub(super) fn find_candidate(
    has_surface: bool,
    carried_over: &FxHashSet<ResourceId>,
    passes: &[LogicalPass],
    live: &[bool],
) -> Result<ForwardingCandidate, ForwardingRefusal> {
    if !has_surface {
        return Err(ForwardingRefusal::NoSurface);
    }
    let rules = Rules {
        carried_over,
        passes,
        live,
    };
    let (copy_pass, copy) = rules.surface_copy()?;
    let source = copy.source;
    rules.check_copy_does_nothing_else(copy_pass, source)?;
    rules.check_source_ends_with_copy(copy_pass, source)?;
    let writers = rules.source_writers(copy_pass, source)?;
    rules.check_writers_draw_only_source(&writers, source)?;
    let chain = rules.chain_from_clear(copy_pass, source)?;
    rules.check_all_writers_copied(&writers, &chain)?;
    rules.check_alpha_is_preserved(&chain, copy.conversion)?;
    let depth_stencil = rules.shared_depth_stencil(&chain)?;
    if let Some(resource) = depth_stencil {
        rules.check_depth_stencil_is_private(&chain, resource)?;
        rules.check_depth_stencil_starts_cleared(&chain)?;
    }
    let new_root = *chain.last().ok_or(ForwardingRefusal::NotStartedByClear)?;
    Ok(ForwardingCandidate {
        forwarding: Rc::new(SurfaceForwarding {
            color: source,
            depth_stencil,
            rebound_passes: chain,
            removed_pass: copy_pass,
            new_root,
        }),
        needs_opaque_clear: copy.conversion != CopyConversion::Identity,
    })
}

impl ForwardingCandidate {
    /// Checks the remaining conditions. `passes` are the ones the candidate
    /// was found in.
    pub(super) fn settle(
        &self,
        passes: &[LogicalPass],
        values: &FrameValues<'_>,
    ) -> Result<Rc<SurfaceForwarding>, ForwardingRefusal> {
        let forwarding = &self.forwarding;
        let surface = values
            .input
            .surface
            .as_ref()
            .ok_or(ForwardingRefusal::NoSurface)?;
        let matches_surface = |resource: ResourceId, format: wgpu::TextureFormat| {
            let Some(ResourceDesc::Texture(desc)) = values.decl(resource).map(|decl| &decl.desc)
            else {
                return false;
            };
            desc.format() == format
                && desc.width() == surface.width
                && desc.height() == surface.height
                && desc.origin() == (0, 0)
                && desc.dimension() == wgpu::TextureDimension::D2
                && desc.raster_scale().is_none()
                && desc.sample_count() == surface.sample_count
        };
        if surface.sample_count != 1 || !matches_surface(forwarding.color, surface.format) {
            return Err(ForwardingRefusal::SourceDiffersFromSurface);
        }
        if self.needs_opaque_clear {
            let first = forwarding.rebound_passes.first();
            let clear = first.map(|&position| values.clear_values(&passes[position]).color(0));
            if !clear.is_some_and(|[.., alpha]| alpha == 1.0) {
                return Err(ForwardingRefusal::AlphaMayChange);
            }
        }
        // A surface without a depth/stencil attachment has no format to match.
        if let Some(resource) = forwarding.depth_stencil
            && !surface
                .depth_stencil_format
                .is_some_and(|format| matches_surface(resource, format))
        {
            return Err(ForwardingRefusal::DepthStencilDiffersFromSurface);
        }
        Ok(Rc::clone(forwarding))
    }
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
    carried_over: &'a FxHashSet<ResourceId>,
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
        matches!(resource, ResourceId::Declared(_)) && !self.carried_over.contains(&resource)
    }

    fn is_exported(&self, resource: ResourceId) -> bool {
        self.live_passes().any(|(_, pass)| {
            pass.resource_use(resource)
                .is_some_and(|resource_use| pass.exports(resource_use))
        })
    }

    /// Other uses of the surface refuse the rewrite anyway, so at most one
    /// copy can qualify.
    fn surface_copy(&self) -> Result<(usize, TargetCopy), ForwardingRefusal> {
        let mut copies = self.live_passes().filter_map(|(position, pass)| {
            let copy = pass.traits.full_target_copy?;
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
            && SideEffects::EXTERNAL_OUTPUT.contains(pass.traits.side_effects)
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
                .map(|color| color.declared_load_op)
                .ok_or(ForwardingRefusal::WriterDrawsMore)?;
            match (load_op, previous) {
                (AttachmentLoadOp::Load, Some(_)) => version = previous,
                (AttachmentLoadOp::Clear(()), None) => break,
                (AttachmentLoadOp::Load, None) | (AttachmentLoadOp::Clear(()), Some(_)) => {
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

    /// Whether alpha starts at 1 is left to [`ForwardingCandidate::settle`].
    fn check_alpha_is_preserved(
        &self,
        chain: &[usize],
        conversion: CopyConversion,
    ) -> Result<(), ForwardingRefusal> {
        let is_preserved = chain.iter().all(|&position| {
            self.passes[position].traits.alpha_effect == ColorAlphaEffect::PreservesOpaque
        });
        if conversion == CopyConversion::Identity || is_preserved {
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
        let clears = |aspect: Option<AspectAttachment>| {
            aspect.is_some_and(|aspect| aspect.declared_load_op == AttachmentLoadOp::Clear(()))
        };
        let (clears_depth, clears_stencil) = (clears(first.depth), clears(first.stencil));
        if attachments.all(|used| {
            (clears_depth || used.depth.is_none()) && (clears_stencil || used.stencil.is_none())
        }) {
            Ok(())
        } else {
            Err(ForwardingRefusal::DepthStencilNotCleared)
        }
    }
}
