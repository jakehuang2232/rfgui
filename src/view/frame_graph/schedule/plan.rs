//! The final schedule: the structure with the rewrite applied, in execution
//! order.

use std::rc::Rc;

use super::attachment_ops::attachment_ops;
use super::constraints::Constraints;
use super::cut::LogicalPass;
use super::error::ScheduleError;
use super::order::{
    Compatibility, ExecuteStep, ResourceSpan, forget_unneeded, merge, resource_spans, sort,
};
use super::rewrite::SurfaceForwarding;
use super::structure::Structure;

/// Passes are named by their index in `passes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FinalPlan {
    /// Every pass, in declaration order, with the rewrite applied.
    pub passes: Rc<[LogicalPass]>,
    /// The passes that run, in execution order.
    pub order: Vec<usize>,
    pub steps: Vec<ExecuteStep>,
    pub resource_spans: Vec<ResourceSpan>,
    /// Work the sort did.
    pub heap_operations: usize,
}

impl FinalPlan {
    pub(super) fn new(
        structure: &Structure,
        forwarding: Option<&SurfaceForwarding>,
    ) -> Result<Self, ScheduleError> {
        let Some(forwarding) = forwarding else {
            return Self::arrange(
                structure,
                Rc::clone(&structure.passes),
                &structure.live,
                &structure.constraints,
            );
        };
        let mut passes = structure.passes.to_vec();
        let mut live = structure.live.clone();
        forwarding.apply(&mut passes, &mut live);
        let constraints = Constraints::between_live(&passes, &live);
        Self::arrange(structure, passes.into(), &live, &constraints)
    }

    fn arrange(
        structure: &Structure,
        passes: Rc<[LogicalPass]>,
        live: &[bool],
        constraints: &Constraints,
    ) -> Result<Self, ScheduleError> {
        let compatibility = Compatibility::of(&passes, live);
        let sorted = sort(constraints, &compatibility)?;
        let pass_ops = attachment_ops(structure, &passes, &sorted.order);
        let mut steps = merge(
            &passes,
            &sorted.order,
            constraints,
            &compatibility,
            &pass_ops,
        );
        forget_unneeded(&passes, &mut steps);
        Ok(Self {
            resource_spans: resource_spans(&passes, &steps),
            passes,
            order: sorted.order,
            steps,
            heap_operations: sorted.heap_operations,
        })
    }
}
