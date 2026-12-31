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

use std::ops::Range;

use rustc_hash::FxHashMap;

use super::attachments::PassAttachments;
use super::command::SideEffects;
use super::declare::{Access, Declaration, DeclaredItem, ItemWork};
use super::error::ScheduleError;
use super::input::{Aspects, InputIndex, ItemSource, ResourceId, Unit};
use super::outline::PassTraits;
use super::summary::Drawing;
use crate::view::frame_graph::frame_graph::PassKind;

/// A pass before render passes are merged. Passes are indexed in declaration
/// order, by their last entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogicalPass {
    pub unit: Unit,
    /// The work the pass begins with.
    pub source: ItemSource,
    /// For a target's pass, the entries of its list the pass draws, in order.
    /// Neighbouring ranges have a gap between them.
    pub entries: Vec<Range<usize>>,
    pub kind: PassKind,
    pub uses: Vec<ResourceUse>,
    pub attachments: Option<PassAttachments>,
    /// Contents of its target that it loads but does not need. A render pass
    /// that begins with it can clear them instead.
    pub unneeded: Aspects,
    pub traits: PassTraits,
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
        self.traits.requested
            && self
                .traits
                .side_effects
                .contains(SideEffects::EXTERNAL_OUTPUT)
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
    declaration: &Declaration<'_>,
) -> Result<Vec<LogicalPass>, ScheduleError> {
    let mut cutter = Cutter {
        index,
        drafts: Vec::new(),
        open_drafts: Vec::new(),
        open_by_target: vec![None; index.outline.targets.len()],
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
        item: &DeclaredItem<'_>,
        accesses: &[Access],
    ) -> Result<(), ScheduleError> {
        let traits = item.work.traits();
        if traits.barrier {
            for draft in self.open_drafts.drain(..) {
                self.drafts[draft].open = false;
            }
        }

        let own_target = match item.work {
            ItemWork::Drawing { target, drawing } => Some((target, drawing)),
            ItemWork::Own(_) => None,
        };
        let joined = own_target.and_then(|(target, drawing)| {
            let draft = self.open_by_target[target]?;
            let joins = traits.mergeable
                && self.drafts[draft].open
                && self.can_join(draft, drawing, accesses);
            joins.then_some((draft, drawing))
        });
        for access in accesses {
            self.close_conflicting(access, joined.map(|(draft, _)| draft));
        }

        let draft = match joined {
            Some((draft, drawing)) => {
                let Draft {
                    pass, last_item, ..
                } = &mut self.drafts[draft];
                *last_item = position;
                match pass.entries.last_mut() {
                    Some(last) if last.end == drawing.entries.start => {
                        last.end = drawing.entries.end;
                    }
                    _ => pass.entries.push(drawing.entries.clone()),
                }
                pass.traits.include(traits);
                if let Some(attachments) = &mut pass.attachments {
                    attachments.include_access(drawing.depth, drawing.stencil);
                }
                draft
            }
            None => {
                let attachments = self.attachments(item, accesses)?;
                let (entries, kind, unneeded) = match item.work {
                    ItemWork::Drawing { drawing, .. } => (
                        vec![drawing.entries.clone()],
                        PassKind::Graphics,
                        drawing.unneeded,
                    ),
                    ItemWork::Own(pass) => (Vec::new(), pass.work.kind, Aspects::empty()),
                };
                self.drafts.push(Draft {
                    pass: LogicalPass {
                        unit: item.unit,
                        source: item.source,
                        entries,
                        kind,
                        uses: Vec::with_capacity(accesses.len()),
                        attachments,
                        unneeded,
                        traits: *traits,
                    },
                    last_item: position,
                    open: false,
                });
                let draft = self.drafts.len() - 1;
                if let Some((target, _)) = own_target
                    && traits.mergeable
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
        item: &DeclaredItem<'_>,
        accesses: &[Access],
    ) -> Result<Option<PassAttachments>, ScheduleError> {
        let mut attachments = match item.work {
            ItemWork::Drawing { target, drawing } => {
                Some(PassAttachments::for_target(self.index, target, drawing))
            }
            ItemWork::Own(pass) => PassAttachments::for_work(self.index, &pass.work)?,
        };
        if let Some(attachments) = &mut attachments {
            for access in accesses {
                attachments.clear_empty(self.index.resources[access.slot].id, access.empty);
            }
        }
        Ok(attachments)
    }

    /// Whether a run of the draft's own list can be drawn in its pass.
    fn can_join(&self, draft: usize, drawing: &Drawing, accesses: &[Access]) -> bool {
        let pass = &self.drafts[draft].pass;
        let same_attachments = pass
            .attachments
            .as_ref()
            .is_some_and(|open| open.aspects() == drawing.aspects());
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
        let clears =
            drawing.cleared.is_some() || accesses.iter().any(|access| !access.empty.is_empty());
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
