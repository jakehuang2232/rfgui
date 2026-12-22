//! The frame's single declaration order, and who reads what in it.
//!
//! The order is a depth-first walk of drawing order. A child target's whole
//! list comes right before the first entry that composites it, and a
//! generator right before the first work that reads its output. A read sees
//! the latest write declared before it.

use rustc_hash::FxHashMap;

use super::command::{CommandTarget, Permits, WriteAccess};
use super::error::ScheduleError;
use super::input::{
    Aspects, InputIndex, ItemSource, ListEntry, ResourceId, SequenceItem, TargetClear, Unit, Work,
    WorkId,
};
use crate::view::frame_graph::frame_graph::{
    AttachmentLoadOp, PassKind, ResourceUsage, TextureAspectState,
};

/// Everything in the input, in declaration order.
pub(crate) struct Declaration {
    pub items: Vec<DeclaredItem>,
    pub reads: ReadGraph,
    pub dropped_permits: Vec<DroppedPermits>,
    accesses: Vec<Access>,
}

impl Declaration {
    pub(super) fn accesses(&self, item: &DeclaredItem) -> &[Access] {
        &self.accesses[item.first_access..item.end_access]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeclaredItem {
    pub source: ItemSource,
    pub unit: Unit,
    first_access: usize,
    end_access: usize,
}

/// Permits that were declared without the bounds they need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DroppedPermits {
    pub work: WorkId,
    pub permits: Permits,
}

/// Which contents every read sees, before any work is split into passes or
/// culled.
///
/// A list's drawing on top of its own target is not recorded as a read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ReadGraph {
    /// In declaration order.
    pub reads: Vec<DeclaredRead>,
    writers: FxHashMap<ResourceId, Vec<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeclaredRead {
    pub reader: Unit,
    /// Index into `Declaration::items`.
    pub item: usize,
    pub resource: ResourceId,
    /// How many of the resource's writes the read comes after. Zero reads
    /// what the resource held before the frame.
    pub writes_before: usize,
}

impl ReadGraph {
    /// The items writing `resource`, in declaration order.
    pub(crate) fn writers(&self, resource: ResourceId) -> &[usize] {
        self.writers.get(&resource).map_or(&[], Vec::as_slice)
    }

    /// The item whose write the read sees.
    pub(crate) fn writer_of(&self, read: &DeclaredRead) -> Option<usize> {
        self.writers(read.resource)
            .get(read.writes_before.checked_sub(1)?)
            .copied()
    }

    /// Whether the resource is written again after the read, so its final
    /// contents are not the ones the read sees.
    pub(crate) fn reads_intermediate(&self, read: &DeclaredRead) -> bool {
        read.writes_before < self.writers(read.resource).len()
    }
}

/// One item's use of one resource.
#[derive(Clone, Copy, Debug)]
pub(super) struct Access {
    pub(super) slot: usize,
    /// Attached to the render pass, not bound or copied.
    pub(super) attachment: bool,
    /// Needs what the resource held before. False for a load that finds
    /// nothing to load.
    pub(super) reads: bool,
    pub(super) writes: bool,
    /// Attached aspects that are loaded but hold nothing yet, so the pass
    /// clears them.
    pub(super) empty: Aspects,
}

pub(crate) fn declare(index: &InputIndex<'_>) -> Result<Declaration, ScheduleError> {
    let input = index.input;
    let mut declarer = Declarer {
        index,
        items: Vec::new(),
        accesses: Vec::new(),
        reads: Vec::new(),
        writers: vec![Vec::new(); index.resources.len()],
        contents: vec![Aspects::empty(); index.resources.len()],
        pending: Vec::new(),
        pending_at: vec![(usize::MAX, 0); index.resources.len()],
        targets: vec![Progress::Waiting; input.targets.len()],
        generators: vec![Progress::Waiting; input.generators.len()],
        dropped_permits: Vec::new(),
    };
    for (position, item) in input.sequence.iter().enumerate() {
        match item {
            SequenceItem::Target(id) => {
                let target = index.target(*id)?;
                if declarer.targets[target] != Progress::Waiting {
                    return Err(ScheduleError::TargetDeclaredTwice(*id));
                }
                declarer.walk_target(target)?;
            }
            SequenceItem::Pass(_) => declarer.walk(Frame::item(ItemSource::Pass(position)))?,
        }
    }
    for target in 0..input.targets.len() {
        if declarer.targets[target] == Progress::Waiting {
            declarer.walk_target(target)?;
        }
    }
    for generator in 0..input.generators.len() {
        if declarer.generators[generator] == Progress::Waiting {
            declarer.generators[generator] = Progress::Walking;
            declarer.walk(Frame::item(ItemSource::Generator(generator)))?;
        }
    }
    let writers = index
        .resources
        .iter()
        .map(|info| info.id)
        .zip(declarer.writers)
        .filter(|(_, writers)| !writers.is_empty())
        .collect();
    Ok(Declaration {
        items: declarer.items,
        accesses: declarer.accesses,
        reads: ReadGraph {
            reads: declarer.reads,
            writers,
        },
        dropped_permits: declarer.dropped_permits,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Progress {
    Waiting,
    Walking,
    Declared,
}

/// One level of the walk. The walk keeps its own stack because targets nest
/// as deep as the scene does.
enum Frame {
    List {
        target: usize,
        next: usize,
    },
    Item {
        source: ItemSource,
        next_need: usize,
    },
}

impl Frame {
    fn item(source: ItemSource) -> Self {
        Self::Item {
            source,
            next_need: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct PendingAccess {
    slot: usize,
    kind: PendingKind,
}

#[derive(Clone, Copy)]
enum PendingKind {
    Attachment {
        attached: Aspects,
        cleared: Aspects,
        drawn: Aspects,
    },
    Read(ResourceUsage),
    Write {
        usage: ResourceUsage,
        keeps_contents: bool,
    },
}

impl PendingKind {
    fn attach(aspect: Aspects, clears: bool, draws: bool) -> Self {
        let when = |condition| {
            if condition { aspect } else { Aspects::empty() }
        };
        Self::Attachment {
            attached: aspect,
            cleared: when(clears),
            drawn: when(draws),
        }
    }

    /// Both uses as one, if a single pass can make them.
    fn with(self, other: Self) -> Option<Self> {
        match (self, other) {
            (
                Self::Attachment {
                    attached,
                    cleared,
                    drawn,
                },
                Self::Attachment {
                    attached: other_attached,
                    cleared: other_cleared,
                    drawn: other_drawn,
                },
            ) if !attached.intersects(other_attached) => Some(Self::Attachment {
                attached: attached | other_attached,
                cleared: cleared | other_cleared,
                drawn: drawn | other_drawn,
            }),
            (Self::Read(usage), Self::Read(other)) if usage == other => Some(self),
            (
                Self::Write {
                    usage,
                    keeps_contents,
                },
                Self::Write {
                    usage: other_usage,
                    keeps_contents: other_keeps,
                },
            ) if usage == other_usage => Some(Self::Write {
                usage,
                keeps_contents: keeps_contents || other_keeps,
            }),
            _ => None,
        }
    }
}

struct Declarer<'a> {
    index: &'a InputIndex<'a>,
    items: Vec<DeclaredItem>,
    accesses: Vec<Access>,
    reads: Vec<DeclaredRead>,
    /// By slot: the items writing the resource so far.
    writers: Vec<Vec<usize>>,
    /// By slot: what the resource holds because of a write this frame.
    contents: Vec<Aspects>,
    /// Accesses of the item being declared.
    pending: Vec<PendingAccess>,
    /// By slot: the last item that used it, and where in `pending`.
    pending_at: Vec<(usize, usize)>,
    targets: Vec<Progress>,
    generators: Vec<Progress>,
    dropped_permits: Vec<DroppedPermits>,
}

impl Declarer<'_> {
    fn walk_target(&mut self, target: usize) -> Result<(), ScheduleError> {
        self.targets[target] = Progress::Walking;
        self.walk(Frame::List { target, next: 0 })
    }

    fn walk(&mut self, root: Frame) -> Result<(), ScheduleError> {
        let mut stack = vec![root];
        while let Some(frame) = stack.last_mut() {
            match frame {
                Frame::List { target, next } => {
                    let (target, entry) = (*target, *next);
                    if entry == self.index.input.targets[target].entries.len() {
                        self.targets[target] = Progress::Declared;
                        stack.pop();
                    } else {
                        *next += 1;
                        stack.push(Frame::item(ItemSource::Entry { target, entry }));
                    }
                }
                Frame::Item { source, next_need } => {
                    let source = *source;
                    if let Some(needed) = self.next_unmet_need(source, next_need)? {
                        stack.push(needed);
                    } else {
                        stack.pop();
                        self.declare_item(source)?;
                        if let ItemSource::Generator(generator) = source {
                            self.generators[generator] = Progress::Declared;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The next child target or generator that has to be declared before
    /// `source`. `next_need` remembers how far the search got.
    fn next_unmet_need(
        &mut self,
        source: ItemSource,
        next_need: &mut usize,
    ) -> Result<Option<Frame>, ScheduleError> {
        let index = self.index;
        let (work, child) = index.work(source);
        if *next_need == 0 {
            *next_need = 1;
            if let Some(child) = child {
                let target = index.target(child)?;
                match self.targets[target] {
                    Progress::Declared => {}
                    Progress::Walking => return Err(ScheduleError::TargetCycle(child)),
                    Progress::Waiting => {
                        self.targets[target] = Progress::Walking;
                        return Ok(Some(Frame::List { target, next: 0 }));
                    }
                }
            }
        }
        let Some(work) = work else {
            return Ok(None);
        };
        let resources = &work.desc.resources;
        while *next_need <= resources.reads.len() + resources.writes.len() {
            let position = *next_need - 1;
            *next_need += 1;
            let needed = match resources.reads.get(position) {
                Some(read) => Some(read.resource),
                None => resources
                    .writes
                    .get(position - resources.reads.len())
                    .filter(|write| write.access.keeps_contents())
                    .map(|write| write.resource),
            };
            let Some(generator) = needed.and_then(|resource| index.generator(resource)) else {
                continue;
            };
            if source == ItemSource::Generator(generator) {
                continue;
            }
            match self.generators[generator] {
                Progress::Declared => {}
                Progress::Walking => {
                    let id = index.input.generators[generator].id;
                    return Err(ScheduleError::GeneratorCycle(id));
                }
                Progress::Waiting => {
                    self.generators[generator] = Progress::Walking;
                    return Ok(Some(Frame::item(ItemSource::Generator(generator))));
                }
            }
        }
        Ok(None)
    }

    fn declare_item(&mut self, source: ItemSource) -> Result<(), ScheduleError> {
        let index = self.index;
        let (work, child) = index.work(source);
        let unit = match (source, work) {
            (ItemSource::Entry { target, entry }, None) => {
                let list = &index.input.targets[target];
                if let ListEntry::Clear(clear) = &list.entries[entry] {
                    self.attach_target(target, *clear, None, None)?;
                }
                Unit::Target(list.id)
            }
            (ItemSource::Entry { target, .. }, Some(work)) => match work.desc.resources.target {
                CommandTarget::Inherited { depth, stencil } => {
                    let unit = Unit::Target(index.input.targets[target].id);
                    if work.kind != PassKind::Graphics {
                        return Err(ScheduleError::AttachmentOutsideGraphicsPass(work.id));
                    }
                    self.attach_target(target, TargetClear::default(), depth, stencil)?;
                    if self.use_declared_resources(work, unit)? {
                        return Err(ScheduleError::AttachmentInInheritedTarget(work.id));
                    }
                    unit
                }
                CommandTarget::Own | CommandTarget::Surface => self.declare_own_pass(work)?,
            },
            (_, Some(work)) => self.declare_own_pass(work)?,
            (_, None) => return Ok(()),
        };
        if let Some(child) = child {
            let color = index.target_slots[index.target(child)?].color;
            self.add(color, PendingKind::Read(ResourceUsage::SampledRead), unit)?;
        }
        if let Some(work) = work {
            let permits = work.desc.dropped_permits();
            if !permits.is_empty() {
                self.dropped_permits.push(DroppedPermits {
                    work: work.id,
                    permits,
                });
            }
        }
        self.finish_item(source, unit);
        Ok(())
    }

    /// Declares work that forms a pass of its own.
    fn declare_own_pass(&mut self, work: &Work) -> Result<Unit, ScheduleError> {
        let resources = &work.desc.resources;
        let draws_surface = resources.writes.iter().any(|write| {
            write.resource == ResourceId::SurfaceColor
                && matches!(write.access, WriteAccess::Color(_))
        });
        let targets_surface = match resources.target {
            CommandTarget::Inherited { .. } => {
                return Err(ScheduleError::InheritedOutsideList(work.id));
            }
            CommandTarget::Own => false,
            CommandTarget::Surface => true,
        };
        if draws_surface != targets_surface {
            return Err(ScheduleError::SurfaceTargetMismatch(work.id));
        }
        let unit = Unit::Work(work.id);
        let attaches = self.use_declared_resources(work, unit)?;
        match (work.kind, attaches) {
            (PassKind::Graphics, false) => Err(ScheduleError::NoAttachment(work.id)),
            (PassKind::Compute | PassKind::Transfer, true) => {
                Err(ScheduleError::AttachmentOutsideGraphicsPass(work.id))
            }
            _ => Ok(unit),
        }
    }

    /// Adds the attachments a list entry uses in its own target.
    fn attach_target(
        &mut self,
        target: usize,
        clear: TargetClear,
        depth: Option<TextureAspectState>,
        stencil: Option<TextureAspectState>,
    ) -> Result<(), ScheduleError> {
        let index = self.index;
        let id = index.input.targets[target].id;
        let slots = &index.target_slots[target];
        self.add(
            slots.color,
            PendingKind::attach(Aspects::COLOR, clear.color.is_some(), true),
            Unit::Target(id),
        )?;
        for (aspect, clears, access) in [
            (Aspects::DEPTH, clear.depth.is_some(), depth),
            (Aspects::STENCIL, clear.stencil.is_some(), stencil),
        ] {
            if !clears && access.is_none() {
                continue;
            }
            let slot = slots
                .depth_stencil
                .ok_or(ScheduleError::MissingDepthStencil(id))?;
            if !index.resources[slot].aspects.contains(aspect) {
                return Err(ScheduleError::AttachmentFormat(index.resources[slot].id));
            }
            let draws = access == Some(TextureAspectState::Write);
            self.add(
                slot,
                PendingKind::attach(aspect, clears, draws),
                Unit::Target(id),
            )?;
        }
        Ok(())
    }

    /// Adds the reads and writes a description lists. Returns whether any of
    /// them is an attachment.
    fn use_declared_resources(&mut self, work: &Work, unit: Unit) -> Result<bool, ScheduleError> {
        let index = self.index;
        let mut attaches = false;
        for read in &work.desc.resources.reads {
            let slot = index.slot(read.resource)?;
            index.check_usage(slot, read.usage)?;
            let kind = match read.usage {
                ResourceUsage::DepthRead => PendingKind::attach(Aspects::DEPTH, false, false),
                ResourceUsage::StencilRead => PendingKind::attach(Aspects::STENCIL, false, false),
                ResourceUsage::SampledRead
                | ResourceUsage::CopySrc
                | ResourceUsage::UniformRead
                | ResourceUsage::VertexRead
                | ResourceUsage::IndexRead
                | ResourceUsage::StorageRead => PendingKind::Read(read.usage),
                ResourceUsage::Produced
                | ResourceUsage::BufferWrite
                | ResourceUsage::ColorAttachmentWrite
                | ResourceUsage::DepthWrite
                | ResourceUsage::StencilWrite
                | ResourceUsage::CopyDst
                | ResourceUsage::StorageWrite => {
                    return Err(ScheduleError::UsageMismatch {
                        resource: read.resource,
                        usage: read.usage,
                    });
                }
            };
            attaches |= matches!(kind, PendingKind::Attachment { .. });
            self.add(slot, kind, unit)?;
        }
        for write in &work.desc.resources.writes {
            let slot = index.slot(write.resource)?;
            let usage = write.access.usage();
            index.check_usage(slot, usage)?;
            let kind = match write.access {
                WriteAccess::Color(ops) => {
                    PendingKind::attach(Aspects::COLOR, ops.load_op != AttachmentLoadOp::Load, true)
                }
                WriteAccess::Depth { load_op, .. } => {
                    PendingKind::attach(Aspects::DEPTH, load_op != AttachmentLoadOp::Load, true)
                }
                WriteAccess::Stencil { load_op, .. } => {
                    PendingKind::attach(Aspects::STENCIL, load_op != AttachmentLoadOp::Load, true)
                }
                WriteAccess::Copy { keeps_contents }
                | WriteAccess::Storage { keeps_contents }
                | WriteAccess::Buffer { keeps_contents } => PendingKind::Write {
                    usage,
                    keeps_contents,
                },
            };
            attaches |= matches!(kind, PendingKind::Attachment { .. });
            self.add(slot, kind, unit)?;
        }
        Ok(attaches)
    }

    fn add(&mut self, slot: usize, kind: PendingKind, unit: Unit) -> Result<(), ScheduleError> {
        let item = self.items.len();
        let (last_item, position) = self.pending_at[slot];
        if last_item == item {
            let pending = &mut self.pending[position];
            pending.kind = pending
                .kind
                .with(kind)
                .ok_or(ScheduleError::ConflictingUsage {
                    unit,
                    resource: self.index.resources[slot].id,
                })?;
        } else {
            self.pending_at[slot] = (item, self.pending.len());
            self.pending.push(PendingAccess { slot, kind });
        }
        Ok(())
    }

    /// Turns the pending accesses into the item's accesses, and records what
    /// they leave in each resource.
    fn finish_item(&mut self, source: ItemSource, unit: Unit) {
        let item = self.items.len();
        let first_access = self.accesses.len();
        let mut pending = std::mem::take(&mut self.pending);
        for PendingAccess { slot, kind } in pending.drain(..) {
            let info = &self.index.resources[slot];
            let attachment = matches!(kind, PendingKind::Attachment { .. });
            let draws_into_own_target = attachment && matches!(unit, Unit::Target(_));
            let mut held = self.contents[slot];
            // A list is always drawn whole, so what an earlier frame left in
            // its target is not something it builds on.
            if info.carries_over && !draws_into_own_target {
                held = info.aspects;
            }
            let access = match kind {
                PendingKind::Attachment {
                    attached,
                    cleared,
                    drawn,
                } => {
                    let empty = attached - cleared - held;
                    let loaded = attached - cleared - empty;
                    let written = cleared | empty | drawn;
                    // An aspect that is not attached keeps its contents.
                    let kept = held - attached;
                    self.contents[slot] |= written;
                    Access {
                        slot,
                        attachment,
                        reads: !loaded.is_empty() || !(written.is_empty() || kept.is_empty()),
                        writes: !written.is_empty(),
                        empty,
                    }
                }
                PendingKind::Read(_) => Access {
                    slot,
                    attachment,
                    reads: true,
                    writes: false,
                    empty: Aspects::empty(),
                },
                PendingKind::Write { keeps_contents, .. } => {
                    self.contents[slot] = info.aspects;
                    Access {
                        slot,
                        attachment,
                        reads: keeps_contents && !held.is_empty(),
                        writes: true,
                        empty: Aspects::empty(),
                    }
                }
            };
            if access.reads && !draws_into_own_target {
                self.reads.push(DeclaredRead {
                    reader: unit,
                    item,
                    resource: info.id,
                    writes_before: self.writers[slot].len(),
                });
            }
            if access.writes {
                self.writers[slot].push(item);
            }
            self.accesses.push(access);
        }
        self.pending = pending;
        self.items.push(DeclaredItem {
            source,
            unit,
            first_access,
            end_access: self.accesses.len(),
        });
    }
}
