//! A target's list, shortened to what the rest of the frame can affect.
//!
//! Work from outside a list is only ever declared right before an entry that
//! needs it: one that composites a child, or that names resources a generator
//! may write. Entries that need nothing therefore always end up in the pass
//! of the entry before them, if that pass takes them at all. A [`Run`] is a
//! longest stretch of entries for which that holds whatever else the frame
//! contains, so a summary depends on nothing but the list's own entries.

use std::ops::Range;

use super::command::{CommandTarget, Permits};
use super::declare::DroppedPermits;
use super::input::{Aspects, ListEntry, TargetClear, Work};
use super::outline::{OwnPass, PassTraits, WorkOutline};
use crate::view::frame_graph::frame_graph::{PassKind, TextureAspectState};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListSummary {
    pub(super) runs: Vec<Run>,
}

/// Entries that are in one pass, whichever that is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Run {
    Drawing(Drawing),
    /// A command that does not draw into the list's target.
    Own {
        entry: usize,
        pass: OwnPass,
    },
}

/// Consecutive entries drawing into their list's target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Drawing {
    pub(super) entries: Range<usize>,
    /// What the first entry clears, if it is a clear.
    pub(super) cleared: Option<Aspects>,
    /// The access all commands need together.
    pub(super) depth: Option<TextureAspectState>,
    pub(super) stencil: Option<TextureAspectState>,
    pub(super) traits: PassTraits,
    pub(super) dropped_permits: Vec<DroppedPermits>,
    /// The first entry, if it is a command that is not plain. All others are.
    pub(super) first: Option<WorkOutline>,
}

impl ListSummary {
    pub(super) fn of(entries: &[ListEntry]) -> Self {
        let mut runs: Vec<Run> = Vec::new();
        for (position, entry) in entries.iter().enumerate() {
            if let Some(Run::Drawing(drawing)) = runs.last_mut()
                && drawing.extend_with(entry)
            {
                continue;
            }
            runs.push(Run::starting_with(position, entry));
        }
        Self { runs }
    }
}

impl Run {
    pub(super) fn starting_with(position: usize, entry: &ListEntry) -> Self {
        let (work, child) = match entry {
            ListEntry::Clear(clear) => return Self::Drawing(Drawing::clear(position, clear)),
            &ListEntry::Plain { depth, stencil } => {
                return Self::Drawing(Drawing {
                    depth,
                    stencil,
                    ..Drawing::plain(position)
                });
            }
            ListEntry::Command(work) => (work, None),
            ListEntry::Composite { child, work } => (work, Some(*child)),
        };
        match work.desc.resources.target {
            CommandTarget::Inherited { depth, stencil } => Self::Drawing(Drawing {
                entries: position..position + 1,
                cleared: None,
                depth,
                stencil,
                traits: PassTraits::of(work),
                dropped_permits: dropped_permits(work).into_iter().collect(),
                first: (child.is_some() || !is_plain(work)).then(|| WorkOutline::new(work, child)),
            }),
            CommandTarget::Own | CommandTarget::Surface => Self::Own {
                entry: position,
                pass: OwnPass::new(work, child),
            },
        }
    }
}

impl Drawing {
    fn plain(position: usize) -> Self {
        Self {
            entries: position..position + 1,
            cleared: None,
            depth: None,
            stencil: None,
            traits: PassTraits::PLAIN,
            dropped_permits: Vec::new(),
            first: None,
        }
    }

    fn clear(position: usize, clear: &TargetClear) -> Self {
        let mut cleared = Aspects::empty();
        cleared.set(Aspects::COLOR, clear.color.is_some());
        cleared.set(Aspects::DEPTH, clear.depth.is_some());
        cleared.set(Aspects::STENCIL, clear.stencil.is_some());
        Self {
            cleared: Some(cleared),
            ..Self::plain(position)
        }
    }

    pub(super) fn clears(&self, aspect: Aspects) -> bool {
        self.cleared.is_some_and(|cleared| cleared.contains(aspect))
    }

    /// Whether depth and stencil are attached.
    pub(super) fn aspects(&self) -> (bool, bool) {
        (
            self.depth.is_some() || self.clears(Aspects::DEPTH),
            self.stencil.is_some() || self.clears(Aspects::STENCIL),
        )
    }

    /// Adds the entry after the run, or returns false if it may end up in
    /// another pass.
    fn extend_with(&mut self, entry: &ListEntry) -> bool {
        let work = match entry {
            &ListEntry::Plain { depth, stencil } => {
                return self.extend(depth, stencil, &PassTraits::PLAIN);
            }
            ListEntry::Command(work) => work,
            ListEntry::Composite { .. } | ListEntry::Clear(_) => return false,
        };
        let CommandTarget::Inherited { depth, stencil } = work.desc.resources.target else {
            return false;
        };
        if !is_plain(work) || !self.extend(depth, stencil, &PassTraits::of(work)) {
            return false;
        }
        self.dropped_permits.extend(dropped_permits(work));
        true
    }

    fn extend(
        &mut self,
        depth: Option<TextureAspectState>,
        stencil: Option<TextureAspectState>,
        traits: &PassTraits,
    ) -> bool {
        if !traits.mergeable
            || !self.traits.mergeable
            || self.aspects() != (depth.is_some(), stencil.is_some())
        {
            return false;
        }
        self.entries.end += 1;
        for (access, added) in [(&mut self.depth, depth), (&mut self.stencil, stencil)] {
            if *access != Some(TextureAspectState::Write) {
                *access = added;
            }
        }
        self.traits.include(traits);
        true
    }
}

/// Whether declaring the command involves nothing but its list's target.
fn is_plain(work: &Work) -> bool {
    let resources = &work.desc.resources;
    work.kind == PassKind::Graphics && resources.reads.is_empty() && resources.writes.is_empty()
}

fn dropped_permits(work: &Work) -> Option<DroppedPermits> {
    let permits = work.desc.dropped_permits();
    (permits != Permits::empty()).then_some(DroppedPermits {
        work: work.id,
        permits,
    })
}
