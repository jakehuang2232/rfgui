//! The frame graph's scheduling core.
//!
//! Turns per-target lists of declared work into an execution order of GPU
//! passes. It is pure data in and out: it holds no device, no pass objects
//! and no state between calls.
//!
//! 1. [`input`] checks the input and builds lookups.
//! 2. [`declare`] fixes one declaration order and who reads what in it.
//! 3. [`cut`] splits it into logical passes and numbers resource versions.
//! 4. [`live`] drops the passes nothing needs.
//! 5. [`constraints`] derives the order the rest have to keep.
//! 6. [`rewrite`] draws the root target straight into the surface if it can.
//! 7. [`order`] sorts the passes and merges neighbours into render passes,
//!    whose load, store and resolve come from [`attachment_ops`].

pub(crate) mod attachment_ops;
pub(crate) mod attachments;
pub(crate) mod command;
pub(crate) mod constraints;
pub(crate) mod cut;
pub(crate) mod declare;
pub(crate) mod error;
pub(crate) mod input;
pub(crate) mod live;
pub(crate) mod order;
pub(crate) mod rewrite;

use constraints::Constraints;
use cut::LogicalPass;
use declare::DroppedPermits;
use error::ScheduleError;
use input::{InputIndex, ScheduleInput};
use order::{Compatibility, ExecuteStep, ResourceSpan};
use rewrite::{ForwardingRefusal, SurfaceForwarding};

#[cfg(test)]
mod tests;

/// The result of one compile. Passes are named by their index in `passes`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Schedule {
    /// Every pass, in declaration order, with the rewrite applied.
    pub passes: Vec<LogicalPass>,
    /// Passes that have to run whether or not anything reads them, before the
    /// rewrite.
    pub roots: Vec<usize>,
    /// Passes nothing needs.
    pub culled: Vec<usize>,
    /// Between the live passes, before the rewrite.
    pub constraints: Constraints,
    /// Where the root target's drawing went, or why it stayed.
    pub rewrite: Result<SurfaceForwarding, ForwardingRefusal>,
    /// The passes that run, in execution order.
    pub order: Vec<usize>,
    pub steps: Vec<ExecuteStep>,
    pub resource_spans: Vec<ResourceSpan>,
    pub dropped_permits: Vec<DroppedPermits>,
    /// Work the sort did.
    pub heap_operations: usize,
}

pub(crate) fn schedule(input: &ScheduleInput) -> Result<Schedule, ScheduleError> {
    let index = InputIndex::new(input)?;
    let declaration = declare::declare(&index)?;
    let mut passes = cut::cut(&index, &declaration)?;
    let live::Liveness { mut live, roots } = live::find_live(&index, &passes)?;
    let culled = (0..passes.len()).filter(|&pass| !live[pass]).collect();
    let constraints = Constraints::between_live(&passes, &live);

    let rewrite = rewrite::plan(&index, &passes, &live);
    let rewritten = rewrite.as_ref().ok().map(|forwarding| {
        forwarding.apply(&mut passes, &mut live);
        Constraints::between_live(&passes, &live)
    });
    let in_effect = rewritten.as_ref().unwrap_or(&constraints);

    let compatibility = Compatibility::of(&passes, &live);
    let sorted = order::sort(in_effect, &compatibility)?;
    let pass_ops = attachment_ops::attachment_ops(&index, &passes, &sorted.order);
    let steps = order::merge(&passes, &sorted.order, in_effect, &compatibility, &pass_ops);
    let resource_spans = order::resource_spans(&passes, &steps);
    Ok(Schedule {
        passes,
        roots,
        culled,
        constraints,
        rewrite,
        order: sorted.order,
        steps,
        resource_spans,
        dropped_permits: declaration.dropped_permits,
        heap_operations: sorted.heap_operations,
    })
}
