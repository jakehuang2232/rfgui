//! The scheduler's input, and the lookups built from it.

use bitflags::bitflags;
use rustc_hash::{FxHashMap, FxHashSet};

use super::command::RenderCommandDesc;
use super::error::{AttachmentMismatch, ScheduleError};
use crate::view::frame_graph::frame_graph::{
    ColorAlphaEffect, CopyConversion, PassKind, PersistentTextureKey, ResourceKind,
    ResourceLifetime, ResourceUsage, SurfaceDesc,
};
use crate::view::frame_graph::{BufferDesc, TextureDesc};
use crate::view::render_pass::render_target::transient_extent;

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
    Buffer(BufferDesc),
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
    Command(Work),
    /// `work` draws the finished `child` target. The read of the child's
    /// color is implied. A child may be composited more than once.
    Composite {
        child: TargetId,
        work: Work,
    },
    Clear(TargetClear),
}

/// A target and what is drawn into it, in drawing order.
///
/// The first use of each attachment clears it unless an entry already did, so
/// a list never sees what an earlier frame left in a texture. A target reused
/// from an earlier frame has a persistent color and no entries.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TargetList {
    pub id: TargetId,
    pub color: ResourceId,
    pub depth_stencil: Option<ResourceId>,
    pub entries: Vec<ListEntry>,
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

/// Which input a declared item came from.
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

pub(super) struct ResourceInfo<'a> {
    pub(super) id: ResourceId,
    pub(super) kind: ResourceKind,
    pub(super) aspects: Aspects,
    /// As allocated, which is what attachments have to agree on.
    pub(super) extent: (u32, u32),
    pub(super) sample_count: u32,
    /// Contents enter the frame with the resource and leave it again.
    pub(super) carries_over: bool,
    pub(super) decl: Option<&'a ResourceDecl>,
}

/// Dense indices of a target's attachments.
pub(super) struct TargetSlots {
    pub(super) color: usize,
    pub(super) depth_stencil: Option<usize>,
}

/// A checked input. A resource's slot is its position in `resources`.
pub(crate) struct InputIndex<'a> {
    pub(super) input: &'a ScheduleInput,
    pub(super) resources: Vec<ResourceInfo<'a>>,
    /// Parallel to `input.targets`.
    pub(super) target_slots: Vec<TargetSlots>,
    resource_slots: FxHashMap<ResourceId, usize>,
    targets: FxHashMap<TargetId, usize>,
    generators: FxHashMap<ResourceId, usize>,
}

impl<'a> InputIndex<'a> {
    pub(crate) fn new(input: &'a ScheduleInput) -> Result<Self, ScheduleError> {
        let mut index = Self {
            input,
            resources: Vec::with_capacity(input.resources.len() + 2),
            target_slots: Vec::with_capacity(input.targets.len()),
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
        if let Some(surface) = &self.input.surface {
            let info = |id, format, carries_over| ResourceInfo {
                id,
                kind: ResourceKind::Texture,
                aspects: format_aspects(format),
                extent: (surface.width, surface.height),
                sample_count: surface.sample_count,
                carries_over,
                decl: None,
            };
            self.add_resource(info(ResourceId::SurfaceColor, surface.format, true))?;
            if let Some(format) = surface.depth_stencil_format {
                self.add_resource(info(ResourceId::SurfaceDepthStencil, format, false))?;
            }
        }
        let mut stable_keys = FxHashSet::default();
        for decl in &self.input.resources {
            if let Some(key) = decl.stable_key
                && !stable_keys.insert(key)
            {
                return Err(ScheduleError::DuplicateStableKey(key));
            }
            let (kind, aspects, extent, sample_count) = match &decl.desc {
                ResourceDesc::Texture(desc) => (
                    ResourceKind::Texture,
                    format_aspects(desc.format()),
                    if decl.lifetime == ResourceLifetime::Transient {
                        transient_extent(desc)
                    } else {
                        (desc.width(), desc.height())
                    },
                    desc.sample_count(),
                ),
                ResourceDesc::Buffer(_) => (ResourceKind::Buffer, Aspects::COLOR, (0, 0), 1),
            };
            self.add_resource(ResourceInfo {
                id: ResourceId::Declared(decl.id),
                kind,
                aspects,
                extent,
                sample_count,
                carries_over: decl.lifetime != ResourceLifetime::Transient,
                decl: Some(decl),
            })?;
        }
        Ok(())
    }

    fn add_resource(&mut self, info: ResourceInfo<'a>) -> Result<(), ScheduleError> {
        let id = info.id;
        let slot = self.resources.len();
        self.resources.push(info);
        match self.resource_slots.insert(id, slot) {
            None => Ok(()),
            Some(_) => Err(ScheduleError::DuplicateResource(id)),
        }
    }

    fn add_targets(&mut self) -> Result<(), ScheduleError> {
        let mut attached = vec![false; self.resources.len()];
        for (position, target) in self.input.targets.iter().enumerate() {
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
                if let Some(mismatch) = self.attachment_mismatch(color, slot) {
                    return Err(ScheduleError::MismatchedTarget(target.id, mismatch));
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
        for (position, work) in self.input.generators.iter().enumerate() {
            for write in &work.desc.resources.writes {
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

    pub(super) fn info(&self, id: ResourceId) -> Option<&ResourceInfo<'a>> {
        self.resource_slots
            .get(&id)
            .map(|&slot| &self.resources[slot])
    }

    pub(super) fn carries_over(&self, id: ResourceId) -> bool {
        self.info(id).is_some_and(|info| info.carries_over)
    }

    /// The generator that writes `id`.
    pub(super) fn generator(&self, id: ResourceId) -> Option<usize> {
        self.generators.get(&id).copied()
    }

    /// The work behind an item, or `None` for a clear, and the target it
    /// composites.
    pub(super) fn work(&self, source: ItemSource) -> (Option<&'a Work>, Option<TargetId>) {
        match source {
            ItemSource::Entry { target, entry } => {
                match &self.input.targets[target].entries[entry] {
                    ListEntry::Command(work) => (Some(work), None),
                    ListEntry::Composite { child, work } => (Some(work), Some(*child)),
                    ListEntry::Clear(_) => (None, None),
                }
            }
            ItemSource::Generator(position) => (Some(&self.input.generators[position]), None),
            ItemSource::Pass(position) => match &self.input.sequence[position] {
                SequenceItem::Pass(work) => (Some(work), None),
                SequenceItem::Target(_) => (None, None),
            },
        }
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

    /// What keeps two textures from being attached to one render pass.
    pub(super) fn attachment_mismatch(
        &self,
        first: usize,
        other: usize,
    ) -> Option<AttachmentMismatch> {
        let (first, other) = (&self.resources[first], &self.resources[other]);
        if first.sample_count != other.sample_count {
            Some(AttachmentMismatch::SampleCount(other.id))
        } else if first.extent != other.extent {
            Some(AttachmentMismatch::Extent(other.id))
        } else {
            None
        }
    }
}

fn format_aspects(format: wgpu::TextureFormat) -> Aspects {
    let mut aspects = Aspects::empty();
    aspects.set(Aspects::DEPTH, format.has_depth_aspect());
    aspects.set(Aspects::STENCIL, format.has_stencil_aspect());
    if aspects.is_empty() {
        Aspects::COLOR
    } else {
        aspects
    }
}
