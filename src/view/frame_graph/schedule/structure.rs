//! The passes a frame is split into, which of them run, and the order those
//! have to keep.

use std::rc::Rc;

use rustc_hash::FxHashSet;

use super::constraints::Constraints;
use super::cut::{LogicalPass, cut};
use super::declare::{Declaration, DroppedPermits};
use super::error::ScheduleError;
use super::input::{InputIndex, ResourceId};
use super::live::{Liveness, find_live};
use super::rewrite::{ForwardingCandidate, ForwardingRefusal, find_candidate};

/// Everything that depends on the outline alone. Passes are named by their
/// index in `passes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Structure {
    /// Every pass, in declaration order, before the rewrite.
    pub passes: Rc<[LogicalPass]>,
    /// By pass, before the rewrite.
    pub live: Vec<bool>,
    /// Passes that have to run whether or not anything reads them.
    pub roots: Vec<usize>,
    /// Passes nothing needs.
    pub culled: Vec<usize>,
    /// Between the live passes.
    pub constraints: Constraints,
    /// The rewrite that is made if this frame's sizes, formats and clear
    /// values allow it.
    pub forwarding: Result<ForwardingCandidate, ForwardingRefusal>,
    pub dropped_permits: Vec<DroppedPermits>,
    /// Resources whose contents enter the frame with them and leave it again.
    carried_over: FxHashSet<ResourceId>,
}

impl Structure {
    pub(super) fn new(
        index: &InputIndex<'_>,
        declaration: Declaration<'_>,
    ) -> Result<Self, ScheduleError> {
        let passes = cut(index, &declaration)?;
        let resources = index.resources.iter();
        let carried_over = resources
            .filter(|info| info.carries_over)
            .map(|info| info.id)
            .collect();
        let Liveness { live, roots } = find_live(&carried_over, &passes)?;
        let has_surface = index.slot(ResourceId::SurfaceColor).is_ok();
        Ok(Self {
            culled: (0..passes.len()).filter(|&pass| !live[pass]).collect(),
            constraints: Constraints::between_live(&passes, &live),
            forwarding: find_candidate(has_surface, &carried_over, &passes, &live),
            passes: passes.into(),
            live,
            roots,
            dropped_permits: declaration.dropped_permits,
            carried_over,
        })
    }

    pub(super) fn carries_over(&self, id: ResourceId) -> bool {
        self.carried_over.contains(&id)
    }
}
