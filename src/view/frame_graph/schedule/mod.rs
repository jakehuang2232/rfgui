//! The frame graph's scheduling core.
//!
//! Turns per-target lists of declared work into an execution order of GPU
//! passes. It is pure data in and out: it holds no device and no pass
//! objects.
//!
//! The work is split into layers. The function behind each one takes only
//! the input named here, so [`cache`] can keep a result for exactly as long
//! as that input stays equal.
//!
//! 1. [`summary`]: a target's entries, shortened to runs.
//! 2. [`structure`], from the [`outline`] of the input:
//!    [`input`] checks the outline and builds lookups,
//!    [`declare`] fixes one declaration order and who reads what in it,
//!    [`cut`] splits it into logical passes and numbers resource versions,
//!    [`live`] drops the passes nothing needs, and
//!    [`constraints`] derives the order the rest have to keep.
//! 3. [`rewrite`]: whether the root target is drawn straight into the
//!    surface, from the structure and a few values of this frame.
//! 4. [`plan`], from the structure and the rewrite: [`order`] sorts the
//!    passes and merges neighbours into render passes, whose load, store and
//!    resolve come from [`attachment_ops`].
//!
//! [`values`] then adds what no layer may depend on.

pub(crate) mod attachment_ops;
pub(crate) mod attachments;
pub(crate) mod cache;
pub(crate) mod command;
pub(crate) mod constraints;
pub(crate) mod cut;
pub(crate) mod declare;
pub(crate) mod error;
pub(crate) mod input;
pub(crate) mod live;
pub(crate) mod order;
pub(crate) mod outline;
pub(crate) mod plan;
pub(crate) mod rewrite;
pub(crate) mod structure;
pub(crate) mod summary;
pub(crate) mod values;

use std::rc::Rc;

use rustc_hash::FxHashMap;

use cache::ScheduleCache;
use error::{AttachmentMismatch, ScheduleError};
use input::ScheduleInput;
use plan::FinalPlan;
use rewrite::{ForwardingRefusal, SurfaceForwarding};
use structure::Structure;
use values::ClearValues;

#[cfg(test)]
mod tests;

/// The result of one compile. The layers are shared with the cache; the rest
/// is filled in every frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Schedule {
    pub structure: Rc<Structure>,
    /// Where the root target's drawing went, or why it stayed.
    pub rewrite: Result<Rc<SurfaceForwarding>, ForwardingRefusal>,
    pub plan: Rc<FinalPlan>,
    /// By step of the plan.
    pub clear_values: Vec<ClearValues>,
    /// Passes whose attachments do not fit together. They cannot be drawn,
    /// but keep their place so that the rest of the frame is.
    pub mismatches: FxHashMap<usize, AttachmentMismatch>,
}

/// Schedules without anything to reuse.
pub(crate) fn schedule(input: &ScheduleInput) -> Result<Schedule, ScheduleError> {
    ScheduleCache::default().schedule(input)
}
