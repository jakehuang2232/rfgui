//! Everything the structure of a schedule depends on.
//!
//! An [`Outline`] owns what it holds, so it can be compared with that of a
//! later frame. It leaves out what the structure must not depend on: clear
//! values and the size, origin and stable key of textures.
//! [`values`](super::values) reads those from the input every frame.

use std::rc::Rc;

use super::command::{CommandTarget, Permits, ResourceRead, SideEffects};
use super::input::{
    Aspects, ResourceDesc, ResourceId, ScheduleInput, SequenceItem, TargetCopy, TargetId,
    TargetList, Work, WorkId, format_aspects,
};
use super::summary::ListSummary;
use crate::view::frame_graph::frame_graph::{
    AttachmentStoreOp, ColorAlphaEffect, PassKind, ResourceKind, ResourceLifetime, ResourceUsage,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Outline {
    /// The surface's attachments, if there is a surface, and then the
    /// declared resources in input order.
    pub(super) resources: Vec<ResourceInfo>,
    /// Parallel to `ScheduleInput::targets`.
    pub(super) targets: Vec<TargetOutline>,
    /// Parallel to `ScheduleInput::generators`.
    pub(super) generators: Vec<OwnPass>,
    /// Parallel to `ScheduleInput::sequence`.
    pub(super) sequence: Vec<SequenceOutline>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ResourceInfo {
    pub(super) id: ResourceId,
    pub(super) kind: ResourceKind,
    pub(super) aspects: Aspects,
    pub(super) sample_count: u32,
    /// Contents enter the frame with the resource and leave it again.
    pub(super) carries_over: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TargetOutline {
    pub(super) id: TargetId,
    pub(super) color: ResourceId,
    pub(super) depth_stencil: Option<ResourceId>,
    pub(super) summary: Rc<ListSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SequenceOutline {
    Target(TargetId),
    Pass(OwnPass),
}

/// Work that forms a pass of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnPass {
    pub(super) work: WorkOutline,
    pub(super) traits: PassTraits,
    pub(super) dropped_permits: Permits,
}

/// What a unit of work uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkOutline {
    pub(super) id: WorkId,
    pub(super) kind: PassKind,
    pub(super) target: CommandTarget,
    /// The target the work composites.
    pub(super) child: Option<TargetId>,
    pub(super) reads: Vec<ResourceRead>,
    pub(super) writes: Vec<WriteOutline>,
}

/// A write without the value an attachment is cleared to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WriteOutline {
    pub(super) resource: ResourceId,
    pub(super) usage: ResourceUsage,
    /// False for an attachment that is cleared.
    pub(super) keeps_contents: bool,
    pub(super) store_op: AttachmentStoreOp,
}

/// What a pass takes over from the work in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PassTraits {
    /// May share a render pass with compatible neighbours.
    pub mergeable: bool,
    /// Everything declared before the pass runs before it, and everything
    /// after runs after.
    pub barrier: bool,
    pub side_effects: SideEffects,
    /// Holds work whose side effects have been asked for.
    pub requested: bool,
    pub alpha_effect: ColorAlphaEffect,
    pub full_target_copy: Option<TargetCopy>,
}

impl Outline {
    pub(super) fn new(
        input: &ScheduleInput,
        mut summarize: impl FnMut(&TargetList) -> Rc<ListSummary>,
    ) -> Self {
        Self {
            resources: resource_infos(input),
            targets: input
                .targets
                .iter()
                .map(|list| TargetOutline {
                    id: list.id,
                    color: list.color,
                    depth_stencil: list.depth_stencil,
                    summary: summarize(list),
                })
                .collect(),
            generators: input
                .generators
                .iter()
                .map(|work| OwnPass::new(work, None))
                .collect(),
            sequence: input
                .sequence
                .iter()
                .map(|item| match item {
                    SequenceItem::Target(target) => SequenceOutline::Target(*target),
                    SequenceItem::Pass(work) => SequenceOutline::Pass(OwnPass::new(work, None)),
                })
                .collect(),
        }
    }
}

fn resource_infos(input: &ScheduleInput) -> Vec<ResourceInfo> {
    let mut infos = Vec::with_capacity(input.resources.len() + 2);
    if let Some(surface) = &input.surface {
        let info = |id, format, carries_over| ResourceInfo {
            id,
            kind: ResourceKind::Texture,
            aspects: format_aspects(format),
            sample_count: surface.sample_count,
            carries_over,
        };
        infos.push(info(ResourceId::SurfaceColor, surface.format, true));
        infos.extend(
            surface
                .depth_stencil_format
                .map(|format| info(ResourceId::SurfaceDepthStencil, format, false)),
        );
    }
    infos.extend(input.resources.iter().map(|decl| {
        let (kind, aspects, sample_count) = match &decl.desc {
            ResourceDesc::Texture(desc) => (
                ResourceKind::Texture,
                format_aspects(desc.format()),
                desc.sample_count(),
            ),
            ResourceDesc::Buffer => (ResourceKind::Buffer, Aspects::COLOR, 1),
        };
        ResourceInfo {
            id: ResourceId::Declared(decl.id),
            kind,
            aspects,
            sample_count,
            carries_over: decl.lifetime != ResourceLifetime::Transient,
        }
    }));
    infos
}

impl OwnPass {
    pub(super) fn new(work: &Work, child: Option<TargetId>) -> Self {
        Self {
            work: WorkOutline::new(work, child),
            traits: PassTraits::of(work),
            dropped_permits: work.desc.dropped_permits(),
        }
    }
}

impl WorkOutline {
    pub(super) fn new(work: &Work, child: Option<TargetId>) -> Self {
        let resources = &work.desc.resources;
        Self {
            id: work.id,
            kind: work.kind,
            target: resources.target,
            child,
            reads: resources.reads.clone(),
            writes: resources
                .writes
                .iter()
                .map(|write| WriteOutline {
                    resource: write.resource,
                    usage: write.access.usage(),
                    keeps_contents: write.access.keeps_contents(),
                    store_op: write.access.store_op(),
                })
                .collect(),
        }
    }
}

impl PassTraits {
    /// Of plain drawing. A clear is the scheduler's own work, so it carries
    /// both permits too.
    pub(super) const PLAIN: Self = Self {
        mergeable: true,
        barrier: false,
        side_effects: SideEffects::empty(),
        requested: false,
        alpha_effect: ColorAlphaEffect::PreservesOpaque,
        full_target_copy: None,
    };

    pub(super) fn of(work: &Work) -> Self {
        let permits = work.desc.effective_permits();
        Self {
            mergeable: permits.contains(Permits::MERGE | Permits::ORDER_BY_RESOURCES),
            barrier: !permits.contains(Permits::ORDER_BY_RESOURCES),
            side_effects: work.desc.side_effects,
            requested: work.is_requested(),
            alpha_effect: work.alpha_effect,
            full_target_copy: work.full_target_copy,
        }
    }

    /// Adds mergeable work that is drawn after everything in the pass.
    pub(super) fn include(&mut self, later: &Self) {
        self.side_effects |= later.side_effects;
        self.requested |= later.requested;
        if later.alpha_effect == ColorAlphaEffect::Unknown {
            self.alpha_effect = ColorAlphaEffect::Unknown;
        }
        self.full_target_copy = None;
    }
}
