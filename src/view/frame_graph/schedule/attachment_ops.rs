//! What each pass does with its attachments when it begins and ends.

use rustc_hash::{FxHashMap, FxHashSet};

use super::attachments::{LoadKind, PassAttachments};
use super::cut::LogicalPass;
use super::input::{Aspects, ResourceId};
use super::structure::Structure;
use crate::view::frame_graph::frame_graph::{AttachmentLoadOp, AttachmentStoreOp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ColorOps {
    pub resource: ResourceId,
    pub load_op: LoadKind,
    pub store_op: AttachmentStoreOp,
    /// Resolve the multisampled contents when the pass ends.
    pub resolve: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AspectOps {
    pub load_op: LoadKind,
    pub store_op: AttachmentStoreOp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DepthStencilOps {
    pub resource: ResourceId,
    pub depth: Option<AspectOps>,
    pub stencil: Option<AspectOps>,
}

impl DepthStencilOps {
    /// Whether nothing comes from before the render pass or is left after it.
    pub(crate) fn is_scratch(&self) -> bool {
        [self.depth, self.stencil].iter().all(|aspect| {
            aspect.is_some_and(|ops| {
                ops.load_op == AttachmentLoadOp::Clear(())
                    && ops.store_op == AttachmentStoreOp::Discard
            })
        })
    }

    /// Clears those of `aspects` that would be loaded, and returns them.
    pub(super) fn clear_loaded(&mut self, aspects: Aspects) -> Aspects {
        let mut cleared = Aspects::empty();
        for (aspect, ops) in self.aspects_mut() {
            if aspects.contains(aspect) && ops.load_op == AttachmentLoadOp::Load {
                ops.load_op = AttachmentLoadOp::Clear(());
                cleared |= aspect;
            }
        }
        cleared
    }

    pub(super) fn discard(&mut self, aspects: Aspects) {
        for (aspect, ops) in self.aspects_mut() {
            if aspects.contains(aspect) {
                ops.store_op = AttachmentStoreOp::Discard;
            }
        }
    }

    fn aspects_mut(&mut self) -> impl Iterator<Item = (Aspects, &mut AspectOps)> {
        let depth = self.depth.as_mut().map(|ops| (Aspects::DEPTH, ops));
        let stencil = self.stencil.as_mut().map(|ops| (Aspects::STENCIL, ops));
        depth.into_iter().chain(stencil)
    }
}

/// A render pass's attachments with their final operations. The values they
/// are cleared to are in `Schedule::clear_values`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RenderPassOps {
    pub colors: Vec<ColorOps>,
    pub depth_stencil: Option<DepthStencilOps>,
    pub sample_count: u32,
}

impl RenderPassOps {
    /// Whether `resource` is this render pass's depth/stencil, and holds
    /// nothing outside of it.
    pub(super) fn uses_as_scratch(&self, resource: ResourceId) -> bool {
        self.depth_stencil
            .is_some_and(|ops| ops.resource == resource && ops.is_scratch())
    }

    /// Makes a render pass that begins as `self` does end as `last` does.
    /// Both have the same attachments.
    pub(super) fn end_with(&mut self, last: &Self) {
        fn end_like(first: &mut Option<AspectOps>, last: &Option<AspectOps>) {
            if let (Some(first), Some(last)) = (first, last) {
                first.store_op = last.store_op;
            }
        }
        for (first, last) in self.colors.iter_mut().zip(&last.colors) {
            first.store_op = last.store_op;
            first.resolve = last.resolve;
        }
        if let (Some(first), Some(last)) = (&mut self.depth_stencil, &last.depth_stencil) {
            end_like(&mut first.depth, &last.depth);
            end_like(&mut first.stencil, &last.stencil);
        }
    }
}

/// What passes later in the order need from a resource.
#[derive(Clone, Copy, Default)]
struct LaterUse {
    /// Some later pass writes the resource.
    written: bool,
    /// Some later pass reads the resource, whichever version.
    read: bool,
    /// A later pass reads the depth or stencil left by the current one.
    depth: bool,
    stencil: bool,
}

/// The operations of every graphics pass in `order`, by pass index.
///
/// A color attachment is discarded only when nothing reads the resource
/// again at all. Depth and stencil are discarded as soon as what the pass
/// leaves is not read, because they are cleared often and never presented.
pub(super) fn attachment_ops(
    structure: &Structure,
    passes: &[LogicalPass],
    order: &[usize],
) -> Vec<Option<RenderPassOps>> {
    let mut sampled = FxHashSet::default();
    let mut exported = FxHashSet::default();
    for &position in order {
        let pass = &passes[position];
        for resource_use in &pass.uses {
            if !resource_use.attachment
                && let Some(version) = resource_use.read_version
            {
                sampled.insert((resource_use.resource, version));
            }
            if pass.exports(resource_use) {
                exported.insert(resource_use.resource);
            }
        }
    }

    let mut ops = vec![None; passes.len()];
    let mut later_uses = FxHashMap::<ResourceId, LaterUse>::default();
    for &position in order.iter().rev() {
        let pass = &passes[position];
        if let Some(attachments) = &pass.attachments {
            let store = |resource: ResourceId, needed_later: bool, declared: AttachmentStoreOp| {
                let outlives_frame = exported.contains(&resource)
                    || (structure.carries_over(resource) && declared == AttachmentStoreOp::Store);
                if needed_later || outlives_frame {
                    AttachmentStoreOp::Store
                } else {
                    AttachmentStoreOp::Discard
                }
            };
            let later =
                |resource: ResourceId| later_uses.get(&resource).copied().unwrap_or_default();
            let colors = attachments
                .colors
                .iter()
                .map(|color| {
                    let resource = color.resource;
                    let later = later(resource);
                    let is_sampled = pass
                        .resource_use(resource)
                        .and_then(|resource_use| resource_use.write_version)
                        .is_some_and(|version| sampled.contains(&(resource, version)));
                    ColorOps {
                        resource,
                        load_op: color.load_op,
                        store_op: store(resource, later.read, color.declared_store_op),
                        // The last version always resolves: what leaves the
                        // frame is the resolved texture.
                        resolve: attachments.sample_count > 1 && (is_sampled || !later.written),
                    }
                })
                .collect();
            let depth_stencil = attachments.depth_stencil.map(|attachment| {
                let resource = attachment.resource;
                let later = later(resource);
                DepthStencilOps {
                    resource,
                    depth: attachment.depth.map(|depth| AspectOps {
                        load_op: depth.load_op,
                        store_op: store(resource, later.depth, depth.declared_store_op),
                    }),
                    stencil: attachment.stencil.map(|stencil| AspectOps {
                        load_op: stencil.load_op,
                        store_op: store(resource, later.stencil, stencil.declared_store_op),
                    }),
                }
            });
            ops[position] = Some(RenderPassOps {
                colors,
                depth_stencil,
                sample_count: attachments.sample_count,
            });
        }
        for resource_use in &pass.uses {
            let later = later_uses.entry(resource_use.resource).or_default();
            later.written |= resource_use.writes;
            later.read |= resource_use.reads;
            if resource_use.attachment {
                need_aspects_before(pass.attachments.as_ref(), resource_use.resource, later);
            } else {
                later.depth = resource_use.reads;
                later.stencil = resource_use.reads;
            }
        }
    }
    ops
}

/// Moves `later` from after the pass to before it. An aspect the pass does
/// not attach passes through.
fn need_aspects_before(
    attachments: Option<&PassAttachments>,
    resource: ResourceId,
    later: &mut LaterUse,
) {
    let Some(attachment) = attachments
        .and_then(|attachments| attachments.depth_stencil)
        .filter(|attachment| attachment.resource == resource)
    else {
        return;
    };
    if let Some(depth) = &attachment.depth {
        later.depth = depth.load_op == AttachmentLoadOp::Load;
    }
    if let Some(stencil) = &attachment.stencil {
        later.stencil = stencil.load_op == AttachmentLoadOp::Load;
    }
}
