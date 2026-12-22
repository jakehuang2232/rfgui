//! Splits the declaration into logical passes and numbers resource versions.
//!
//! Consecutive entries of a list share a pass while nothing declared in
//! between needs to run between them. A pass stops accepting entries when
//!
//! - other work uses one of its resources and either side writes, or
//! - a barrier is declared, whether or not it touches the pass's resources.
//!
//! So work can only depend on passes that were already closed. Ordering
//! passes by their last entry therefore satisfies every dependency, and the
//! split can never create a cycle.

use rustc_hash::FxHashMap;

use super::attachments::PassAttachments;
use super::command::{Permits, SideEffects};
use super::declare::{Access, Declaration, DeclaredItem};
use super::error::ScheduleError;
use super::input::{
    InputIndex, ItemSource, ListEntry, ResourceId, TargetClear, TargetCopy, Unit, Work,
};
use crate::view::frame_graph::frame_graph::{ColorAlphaEffect, PassKind};

/// A pass before render passes are merged. Passes are indexed in declaration
/// order, by their last entry.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LogicalPass {
    pub unit: Unit,
    /// For a target's pass, the entries of its list the pass draws.
    pub entries: Vec<usize>,
    pub kind: PassKind,
    pub uses: Vec<ResourceUse>,
    pub attachments: Option<PassAttachments>,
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

impl LogicalPass {
    pub(crate) fn resource_use(&self, resource: ResourceId) -> Option<&ResourceUse> {
        self.uses
            .iter()
            .find(|resource_use| resource_use.resource == resource)
    }

    /// Whether something outside the graph has asked for what the pass writes
    /// into the resource. A command drawing into its list's target exports
    /// only the resources it declares, not the target.
    pub(super) fn exports(&self, resource_use: &ResourceUse) -> bool {
        self.requested
            && self.side_effects.contains(SideEffects::EXTERNAL_OUTPUT)
            && resource_use.writes
            && (matches!(self.unit, Unit::Work(_)) || !resource_use.attachment)
    }
}

/// A pass's use of one resource.
///
/// Version `n` of a resource is what its `n`th write in this frame leaves.
/// Version 0 is what it held before the frame. Versions are only meaningful
/// within one compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResourceUse {
    pub resource: ResourceId,
    /// Attached to the render pass, not bound or copied.
    pub attachment: bool,
    pub reads: bool,
    pub writes: bool,
    pub read_version: Option<u32>,
    pub write_version: Option<u32>,
}

pub(super) fn cut(
    index: &InputIndex<'_>,
    declaration: &Declaration,
) -> Result<Vec<LogicalPass>, ScheduleError> {
    let mut cutter = Cutter {
        index,
        drafts: Vec::new(),
        open_drafts: Vec::new(),
        open_by_target: vec![None; index.input.targets.len()],
        users: vec![OpenUsers::default(); index.resources.len()],
        use_positions: FxHashMap::default(),
    };
    for (position, item) in declaration.items.iter().enumerate() {
        cutter.add_item(position, item, declaration.accesses(item))?;
    }
    let mut drafts = cutter.drafts;
    drafts.sort_unstable_by_key(|draft| draft.last_item);
    let mut passes: Vec<_> = drafts.into_iter().map(|draft| draft.pass).collect();
    number_versions(&mut passes);
    Ok(passes)
}

struct Draft {
    pass: LogicalPass,
    last_item: usize,
    /// Still accepts entries of its target's list.
    open: bool,
}

/// Open passes using a resource. Entries of closed passes may linger.
#[derive(Clone, Default)]
struct OpenUsers {
    writer: Option<usize>,
    /// Readers since the last write.
    readers: Vec<usize>,
}

struct Cutter<'a> {
    index: &'a InputIndex<'a>,
    drafts: Vec<Draft>,
    open_drafts: Vec<usize>,
    open_by_target: Vec<Option<usize>>,
    /// By resource slot.
    users: Vec<OpenUsers>,
    /// Where a draft's `uses` holds a resource slot. Drafts that take a
    /// single item are left out.
    use_positions: FxHashMap<(usize, usize), usize>,
}

impl Cutter<'_> {
    fn add_item(
        &mut self,
        position: usize,
        item: &DeclaredItem,
        accesses: &[Access],
    ) -> Result<(), ScheduleError> {
        let (work, _) = self.index.work(item.source);
        // Clears are the scheduler's own work, so they carry both permits.
        let permits = work.map_or(Permits::MERGE | Permits::ORDER_BY_RESOURCES, |work| {
            work.desc.effective_permits()
        });
        let barrier = !permits.contains(Permits::ORDER_BY_RESOURCES);
        let mergeable = !barrier && permits.contains(Permits::MERGE);
        if barrier {
            for draft in self.open_drafts.drain(..) {
                self.drafts[draft].open = false;
            }
        }

        let own_target = match (item.source, item.unit) {
            (ItemSource::Entry { target, .. }, Unit::Target(_)) => Some(target),
            _ => None,
        };
        let joined = own_target
            .and_then(|target| self.open_by_target[target])
            .filter(|&draft| {
                mergeable
                    && self.drafts[draft].open
                    && work.is_some_and(|work| self.can_join(draft, work, accesses))
            });
        for access in accesses {
            self.close_conflicting(access, joined);
        }

        let draft = match (joined, item.source) {
            (Some(draft), ItemSource::Entry { entry, .. }) => {
                let Draft {
                    pass, last_item, ..
                } = &mut self.drafts[draft];
                *last_item = position;
                pass.entries.push(entry);
                if let Some(work) = work {
                    pass.side_effects |= work.desc.side_effects;
                    pass.requested |= work.is_requested();
                    if work.alpha_effect == ColorAlphaEffect::Unknown {
                        pass.alpha_effect = ColorAlphaEffect::Unknown;
                    }
                    if let Some(attachments) = &mut pass.attachments {
                        attachments.include_access(work.desc.resources.target);
                    }
                }
                pass.full_target_copy = None;
                draft
            }
            _ => {
                let attachments = self.attachments(item, accesses)?;
                let entries = match (item.source, own_target) {
                    (ItemSource::Entry { entry, .. }, Some(_)) => vec![entry],
                    _ => Vec::new(),
                };
                self.drafts.push(Draft {
                    pass: LogicalPass {
                        unit: item.unit,
                        entries,
                        kind: work.map_or(PassKind::Graphics, |work| work.kind),
                        uses: Vec::with_capacity(accesses.len()),
                        attachments,
                        mergeable,
                        barrier,
                        side_effects: work
                            .map_or(SideEffects::empty(), |work| work.desc.side_effects),
                        requested: work.is_some_and(|work| work.is_requested()),
                        alpha_effect: work
                            .map_or(ColorAlphaEffect::PreservesOpaque, |work| work.alpha_effect),
                        full_target_copy: work.and_then(|work| work.full_target_copy),
                    },
                    last_item: position,
                    open: false,
                });
                let draft = self.drafts.len() - 1;
                if let Some(target) = own_target
                    && mergeable
                {
                    self.drafts[draft].open = true;
                    self.open_drafts.push(draft);
                    self.open_by_target[target] = Some(draft);
                }
                draft
            }
        };
        self.add_uses(draft, accesses);
        Ok(())
    }

    /// The attachments of a pass that starts with the item.
    fn attachments(
        &self,
        item: &DeclaredItem,
        accesses: &[Access],
    ) -> Result<Option<PassAttachments>, ScheduleError> {
        let mut attachments = match (item.source, item.unit) {
            (ItemSource::Entry { target, entry }, Unit::Target(_)) => {
                let (clear, (depth, stencil)) =
                    match &self.index.input.targets[target].entries[entry] {
                        ListEntry::Clear(clear) => (*clear, (None, None)),
                        ListEntry::Command(work) | ListEntry::Composite { work, .. } => (
                            TargetClear::default(),
                            work.desc.resources.target.depth_stencil(),
                        ),
                    };
                Some(PassAttachments::for_target(
                    self.index, target, clear, depth, stencil,
                ))
            }
            (source, _) => match self.index.work(source) {
                (Some(work), _) => PassAttachments::for_work(self.index, work)?,
                (None, _) => None,
            },
        };
        if let Some(attachments) = &mut attachments {
            for access in accesses {
                attachments.clear_empty(self.index.resources[access.slot].id, access.empty);
            }
        }
        Ok(attachments)
    }

    /// Whether a command of the draft's own list can be drawn in its pass.
    fn can_join(&self, draft: usize, work: &Work, accesses: &[Access]) -> bool {
        let pass = &self.drafts[draft].pass;
        let (depth, stencil) = work.desc.resources.target.depth_stencil();
        let same_attachments = pass
            .attachments
            .as_ref()
            .is_some_and(|open| open.aspects() == (depth.is_some(), stencil.is_some()));
        // Within a render pass a resource is either attached, only read, or
        // written by a single command.
        let resources_agree = accesses
            .iter()
            .filter(|access| !access.attachment)
            .all(|access| {
                self.use_positions
                    .get(&(draft, access.slot))
                    .map(|&position| &pass.uses[position])
                    .is_none_or(|used| !used.attachment && !used.writes && !access.writes)
            });
        let clears = accesses.iter().any(|access| !access.empty.is_empty());
        same_attachments && resources_agree && !clears
    }

    /// Closes the open passes, other than the one the access joins, that have
    /// to run before it.
    fn close_conflicting(&mut self, access: &Access, joined: Option<usize>) {
        let users = &mut self.users[access.slot];
        if let Some(writer) = users.writer
            && joined != Some(writer)
        {
            self.drafts[writer].open = false;
            users.writer = None;
        }
        if access.writes {
            for reader in users.readers.drain(..) {
                if joined != Some(reader) {
                    self.drafts[reader].open = false;
                }
            }
        }
    }

    fn add_uses(&mut self, draft: usize, accesses: &[Access]) {
        let stays_open = self.drafts[draft].open;
        let uses = &mut self.drafts[draft].pass.uses;
        for access in accesses {
            let position = self.use_positions.get(&(draft, access.slot)).copied();
            match position {
                // What the pass needs from earlier work is settled by its
                // first use of the resource.
                Some(position) => uses[position].writes |= access.writes,
                None => {
                    if stays_open {
                        self.use_positions.insert((draft, access.slot), uses.len());
                    }
                    uses.push(ResourceUse {
                        resource: self.index.resources[access.slot].id,
                        attachment: access.attachment,
                        reads: access.reads,
                        writes: access.writes,
                        read_version: None,
                        write_version: None,
                    });
                }
            }
            if stays_open {
                let users = &mut self.users[access.slot];
                if access.writes {
                    users.writer = Some(draft);
                } else if position.is_none() {
                    users.readers.push(draft);
                }
            }
        }
    }
}

fn number_versions(passes: &mut [LogicalPass]) {
    let mut latest = FxHashMap::<ResourceId, u32>::default();
    for resource_use in passes.iter_mut().flat_map(|pass| &mut pass.uses) {
        let version = latest.entry(resource_use.resource).or_default();
        if resource_use.reads {
            resource_use.read_version = Some(*version);
        }
        if resource_use.writes {
            *version += 1;
            resource_use.write_version = Some(*version);
        }
    }
}
