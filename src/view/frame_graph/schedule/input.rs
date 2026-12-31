//! The scheduler's input, and the lookups built from its outline.

use std::rc::Rc;

use bitflags::bitflags;
use rustc_hash::FxHashMap;

use super::command::RenderCommandDesc;
use super::error::ScheduleError;
use super::outline::{Outline, ResourceInfo};
use crate::view::frame_graph::TextureDesc;
use crate::view::frame_graph::frame_graph::{
    ColorAlphaEffect, CopyConversion, PassKind, PersistentTextureKey, ResourceKind,
    ResourceLifetime, ResourceUsage, SurfaceDesc, TextureAspectState,
};

/// Names a resource. The caller assigns the number of a declared resource;
/// the surface is always available when the frame has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ResourceId {
    SurfaceColor,
    /// The frame's surface-sized depth/stencil attachment.
    SurfaceDepthStencil,
    Declared(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TargetId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct WorkId(pub u64);

/// What a pass or a declared item belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Unit {
    /// Drawing that a target's list puts into the target.
    Target(TargetId),
    /// Work that forms a pass of its own: a generator, a pass added directly
    /// to the graph, or a list command that does not draw into the target.
    Work(WorkId),
}

#[derive(Clone)]
pub(crate) enum ResourceDesc {
    Texture(TextureDesc),
    Buffer,
}

#[derive(Clone)]
pub(crate) struct ResourceDecl {
    /// Accesses name the resource `ResourceId::Declared(id)`.
    pub id: u32,
    pub desc: ResourceDesc,
    /// Imported and persistent resources hold contents from before the frame,
    /// so reading one that nothing writes this frame is legal, and what the
    /// frame leaves in them is kept.
    pub lifetime: ResourceLifetime,
    /// Finds a persistent texture's allocation again in a later frame.
    pub stable_key: Option<PersistentTextureKey>,
}

/// Declares that a graphics pass copies `source` over its entire color
/// target, sampling one source texel per target texel, and does nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TargetCopy {
    pub source: ResourceId,
    pub conversion: CopyConversion,
}

/// One unit of GPU work.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Work {
    pub id: WorkId,
    pub kind: PassKind,
    pub desc: RenderCommandDesc,
    /// The work's side effects have been asked for and not yet delivered.
    /// Meaningful only for work with side effects.
    pub request_pending: bool,
    pub alpha_effect: ColorAlphaEffect,
    pub full_target_copy: Option<TargetCopy>,
}

impl Work {
    /// Whether the work has to run even if nothing in the graph reads it.
    pub(crate) fn is_requested(&self) -> bool {
        self.request_pending && !self.desc.side_effects.is_empty()
    }
}

/// Clears the named parts of a target. The others keep their contents.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TargetClear {
    pub color: Option<[f64; 4]>,
    pub depth: Option<f32>,
    pub stencil: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ListEntry {
    /// Drawing that uses nothing but the target, with this access to its
    /// depth and stencil, and that is described like any built-in command
    /// otherwise: it has the permits to merge and to be ordered by resources,
    /// and no side effects. Most entries are, so they are kept short.
    Plain {
        depth: Option<TextureAspectState>,
        stencil: Option<TextureAspectState>,
        /// What the entry writes to the stencil, if it does.
        mask: Option<MaskChange>,
    },
    Command(Box<Work>),
    /// `work` draws the finished `child` target. The read of the child's
    /// color is implied. A child may be composited more than once.
    Composite {
        child: TargetId,
        work: Box<Work>,
    },
    Clear(TargetClear),
}

/// Masks nest. Without one open, the stencil is as empty as after a clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MaskChange {
    Opens,
    Closes,
}

/// A target and what is drawn into it, in drawing order.
///
/// Depth only orders what a render pass draws. A later one is in front of all
/// of that, so it never needs the depth that is there.
///
/// The first use of each attachment clears it unless an entry already did, so
/// a list never sees what an earlier frame left in a texture. A target reused
/// from an earlier frame has a persistent color and no entries.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TargetList {
    pub id: TargetId,
    pub color: ResourceId,
    pub depth_stencil: Option<ResourceId>,
    /// Shared, so that a list handed over again is known to be unchanged.
    pub entries: Rc<[ListEntry]>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SequenceItem {
    Target(TargetId),
    Pass(Work),
}

/// Everything one compile sees.
///
/// Targets and generators the sequence does not reach are declared after it,
/// in input order. Requested work in them still runs; the rest is culled.
#[derive(Clone, Default)]
pub(crate) struct ScheduleInput {
    pub surface: Option<SurfaceDesc>,
    pub resources: Vec<ResourceDecl>,
    pub targets: Vec<TargetList>,
    /// Work that writes a resource of its own, declared once, right before
    /// the first work that reads it.
    pub generators: Vec<Work>,
    /// The root target and the passes added directly to the graph.
    pub sequence: Vec<SequenceItem>,
}

/// Where the input holds the work an item or a pass begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemSource {
    /// Indices into `ScheduleInput::targets` and that target's entries.
    Entry { target: usize, entry: usize },
    /// Index into `ScheduleInput::generators`.
    Generator(usize),
    /// Index into `ScheduleInput::sequence`.
    Pass(usize),
}

bitflags! {
    /// Parts of a resource that can hold contents separately. `COLOR` is all
    /// of a buffer or a color texture.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Aspects: u8 {
        const COLOR = 1;
        const DEPTH = 2;
        const STENCIL = 4;
    }
}

/// Dense indices of a target's attachments.
pub(super) struct TargetSlots {
    pub(super) color: usize,
    pub(super) depth_stencil: Option<usize>,
}

/// A checked outline. A resource's slot is its position in `resources`.
pub(crate) struct InputIndex<'a> {
    pub(super) outline: &'a Outline,
    pub(super) resources: &'a [ResourceInfo],
    /// Parallel to `outline.targets`.
    pub(super) target_slots: Vec<TargetSlots>,
    resource_slots: FxHashMap<ResourceId, usize>,
    targets: FxHashMap<TargetId, usize>,
    generators: FxHashMap<ResourceId, usize>,
}

impl<'a> InputIndex<'a> {
    pub(crate) fn new(outline: &'a Outline) -> Result<Self, ScheduleError> {
        let mut index = Self {
            outline,
            resources: &outline.resources,
            target_slots: Vec::with_capacity(outline.targets.len()),
            resource_slots: FxHashMap::default(),
            targets: FxHashMap::default(),
            generators: FxHashMap::default(),
        };
        index.add_resources()?;
        index.add_targets()?;
        index.add_generators()?;
        Ok(index)
    }

    fn add_resources(&mut self) -> Result<(), ScheduleError> {
        self.resource_slots.reserve(self.resources.len());
        for (slot, info) in self.resources.iter().enumerate() {
            if self.resource_slots.insert(info.id, slot).is_some() {
                return Err(ScheduleError::DuplicateResource(info.id));
            }
        }
        Ok(())
    }

    fn add_targets(&mut self) -> Result<(), ScheduleError> {
        let mut attached = vec![false; self.resources.len()];
        for (position, target) in self.outline.targets.iter().enumerate() {
            if self.targets.insert(target.id, position).is_some() {
                return Err(ScheduleError::DuplicateTarget(target.id));
            }
            let color = self.slot(target.color)?;
            let depth_stencil = target.depth_stencil.map(|id| self.slot(id)).transpose()?;
            for slot in std::iter::once(color).chain(depth_stencil) {
                if std::mem::replace(&mut attached[slot], true) {
                    return Err(ScheduleError::SharedAttachment(self.resources[slot].id));
                }
            }
            if self.resources[color].kind != ResourceKind::Texture
                || self.resources[color].aspects != Aspects::COLOR
            {
                return Err(ScheduleError::AttachmentFormat(target.color));
            }
            if let Some(slot) = depth_stencil {
                let info = &self.resources[slot];
                if info.kind != ResourceKind::Texture || info.aspects.contains(Aspects::COLOR) {
                    return Err(ScheduleError::AttachmentFormat(info.id));
                }
            }
            self.target_slots.push(TargetSlots {
                color,
                depth_stencil,
            });
        }
        Ok(())
    }

    fn add_generators(&mut self) -> Result<(), ScheduleError> {
        for (position, generator) in self.outline.generators.iter().enumerate() {
            for write in &generator.work.writes {
                if self
                    .generators
                    .insert(write.resource, position)
                    .is_some_and(|other| other != position)
                {
                    return Err(ScheduleError::MultipleGenerators(write.resource));
                }
            }
        }
        Ok(())
    }

    pub(super) fn slot(&self, id: ResourceId) -> Result<usize, ScheduleError> {
        self.resource_slots
            .get(&id)
            .copied()
            .ok_or(ScheduleError::UnknownResource(id))
    }

    pub(super) fn target(&self, id: TargetId) -> Result<usize, ScheduleError> {
        self.targets
            .get(&id)
            .copied()
            .ok_or(ScheduleError::UnknownTarget(id))
    }

    /// The slots by id.
    pub(super) fn into_resource_slots(self) -> FxHashMap<ResourceId, usize> {
        self.resource_slots
    }

    /// The generator that writes `id`.
    pub(super) fn generator(&self, id: ResourceId) -> Option<usize> {
        self.generators.get(&id).copied()
    }

    /// Checks that a resource of this kind and format can be used this way.
    pub(super) fn check_usage(
        &self,
        slot: usize,
        usage: ResourceUsage,
    ) -> Result<(), ScheduleError> {
        let info = &self.resources[slot];
        let is_texture = info.kind == ResourceKind::Texture;
        let mismatch = Err(ScheduleError::UsageMismatch {
            resource: info.id,
            usage,
        });
        let attached_as = match usage {
            ResourceUsage::SampledRead if is_texture => return Ok(()),
            ResourceUsage::UniformRead
            | ResourceUsage::VertexRead
            | ResourceUsage::IndexRead
            | ResourceUsage::BufferWrite
                if !is_texture =>
            {
                return Ok(());
            }
            ResourceUsage::StorageRead
            | ResourceUsage::StorageWrite
            | ResourceUsage::CopySrc
            | ResourceUsage::CopyDst => return Ok(()),
            ResourceUsage::ColorAttachmentWrite if is_texture => Aspects::COLOR,
            ResourceUsage::DepthRead | ResourceUsage::DepthWrite if is_texture => Aspects::DEPTH,
            ResourceUsage::StencilRead | ResourceUsage::StencilWrite if is_texture => {
                Aspects::STENCIL
            }
            _ => return mismatch,
        };
        if info.aspects.contains(attached_as) {
            Ok(())
        } else {
            Err(ScheduleError::AttachmentFormat(info.id))
        }
    }
}

pub(super) fn format_aspects(format: wgpu::TextureFormat) -> Aspects {
    let mut aspects = Aspects::empty();
    aspects.set(Aspects::DEPTH, format.has_depth_aspect());
    aspects.set(Aspects::STENCIL, format.has_stencil_aspect());
    if aspects.is_empty() {
        Aspects::COLOR
    } else {
        aspects
    }
}
