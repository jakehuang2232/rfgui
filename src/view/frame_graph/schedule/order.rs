//! The execution order, and which passes share a render pass.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use rustc_hash::{FxHashMap, FxHashSet};

use super::attachment_ops::RenderPassOps;
use super::attachments::AttachmentShape;
use super::constraints::Constraints;
use super::cut::LogicalPass;
use super::error::ScheduleError;
use super::input::{ResourceId, Unit};
use crate::view::frame_graph::frame_graph::PassKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExecuteStep {
    Render(RenderPassGroup),
    Compute { pass: usize },
    Transfer { pass: usize },
}

/// Logical passes run in one GPU render pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RenderPassGroup {
    pub passes: Vec<usize>,
    pub ops: RenderPassOps,
}

/// The steps between which a resource has to keep its allocation. Counted in
/// steps because everything one render pass uses is in use at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResourceSpan {
    pub resource: ResourceId,
    pub first_step: usize,
    pub last_step: usize,
    /// It is only ever the depth/stencil of a target's drawing, which starts
    /// from a clear and leaves nothing: it needs no memory of its own.
    ///
    /// Not so for a pass that is work of its own. A device can refuse to draw
    /// very much geometry without that memory, and how much such a pass draws
    /// is not known.
    pub is_scratch: bool,
}

/// Which passes are compatible enough to share a render pass.
pub(super) struct Compatibility {
    /// By pass: equal numbers have the same attachments. `None` never merges.
    shapes: Vec<Option<usize>>,
    /// By pass: loads every attachment, so it can continue a render pass.
    continues: Vec<bool>,
    shape_count: usize,
}

impl Compatibility {
    pub(super) fn of(passes: &[LogicalPass], live: &[bool]) -> Self {
        let mut numbers = FxHashMap::<AttachmentShape, usize>::default();
        let mut compatibility = Self {
            shapes: vec![None; passes.len()],
            continues: vec![false; passes.len()],
            shape_count: 0,
        };
        for (position, pass) in passes.iter().enumerate() {
            let Some(attachments) = &pass.attachments else {
                continue;
            };
            if !live[position] || !pass.traits.mergeable {
                continue;
            }
            let next = numbers.len();
            let shape = *numbers.entry(attachments.shape()).or_insert(next);
            compatibility.shapes[position] = Some(shape);
            compatibility.continues[position] = !attachments.clears();
        }
        compatibility.shape_count = numbers.len();
        compatibility
    }
}

pub(super) struct SortedPasses {
    pub(super) order: Vec<usize>,
    /// Pushes and pops, for checking how the cost grows.
    pub(super) heap_operations: usize,
}

/// Ready passes, smallest declaration index first. A pass that can continue a
/// render pass is in two heaps; whichever yields it second skips it.
struct ReadyPasses {
    all: BinaryHeap<Reverse<usize>>,
    by_shape: Vec<BinaryHeap<Reverse<usize>>>,
    taken: Vec<bool>,
    heap_operations: usize,
}

impl ReadyPasses {
    fn push(&mut self, pass: usize, compatibility: &Compatibility) {
        self.all.push(Reverse(pass));
        self.heap_operations += 1;
        if let Some(shape) = compatibility.shapes[pass]
            && compatibility.continues[pass]
        {
            self.by_shape[shape].push(Reverse(pass));
            self.heap_operations += 1;
        }
    }

    /// Takes a pass that can continue a render pass of `shape`, or else the
    /// one declared first.
    fn pop(&mut self, shape: Option<usize>) -> Option<usize> {
        let heaps = shape
            .map(|shape| &mut self.by_shape[shape])
            .into_iter()
            .chain(std::iter::once(&mut self.all));
        for heap in heaps {
            while let Some(Reverse(pass)) = heap.pop() {
                self.heap_operations += 1;
                if !std::mem::replace(&mut self.taken[pass], true) {
                    return Some(pass);
                }
            }
        }
        None
    }
}

/// Orders the live passes, segment by segment, keeping compatible passes
/// next to each other where the constraints allow it.
pub(super) fn sort(
    constraints: &Constraints,
    compatibility: &Compatibility,
) -> Result<SortedPasses, ScheduleError> {
    let pass_count = compatibility.shapes.len();
    let mut successors = vec![Vec::new(); pass_count];
    let mut waiting_for = vec![0usize; pass_count];
    for edge in &constraints.edges {
        successors[edge.from].push(edge.to);
        waiting_for[edge.to] += 1;
    }
    let mut segment_of = vec![usize::MAX; pass_count];
    for (number, segment) in constraints.segments.iter().enumerate() {
        for &pass in segment {
            segment_of[pass] = number;
        }
    }

    let mut ready = ReadyPasses {
        all: BinaryHeap::new(),
        by_shape: vec![BinaryHeap::new(); compatibility.shape_count],
        taken: vec![false; pass_count],
        heap_operations: 0,
    };
    let mut order = Vec::new();
    let mut previous_shape = None;
    for (number, segment) in constraints.segments.iter().enumerate() {
        for &pass in segment.iter().filter(|&&pass| waiting_for[pass] == 0) {
            ready.push(pass, compatibility);
        }
        for _ in segment {
            let pass = ready
                .pop(previous_shape)
                .ok_or(ScheduleError::CyclicOrder)?;
            order.push(pass);
            previous_shape = compatibility.shapes[pass];
            for &next in &successors[pass] {
                waiting_for[next] -= 1;
                if waiting_for[next] == 0 && segment_of[next] == number {
                    ready.push(next, compatibility);
                }
            }
        }
    }
    Ok(SortedPasses {
        order,
        heap_operations: ready.heap_operations,
    })
}

/// Turns the order into GPU steps, joining neighbours that can share a render
/// pass.
pub(super) fn merge(
    passes: &[LogicalPass],
    order: &[usize],
    constraints: &Constraints,
    compatibility: &Compatibility,
    pass_ops: &[Option<RenderPassOps>],
) -> Vec<ExecuteStep> {
    let mut incoming = vec![Vec::new(); passes.len()];
    for edge in &constraints.edges {
        incoming[edge.to].push((edge.from, edge.resource));
    }
    let mut step_of = vec![usize::MAX; passes.len()];
    let mut steps: Vec<ExecuteStep> = Vec::new();
    for &position in order {
        let pass = &passes[position];
        // Graphics passes, and only those, have attachments.
        let Some(ops) = &pass_ops[position] else {
            step_of[position] = steps.len();
            steps.push(match pass.kind {
                PassKind::Transfer => ExecuteStep::Transfer { pass: position },
                PassKind::Compute | PassKind::Graphics => ExecuteStep::Compute { pass: position },
            });
            continue;
        };
        let current = steps.len().wrapping_sub(1);
        if let Some(ExecuteStep::Render(group)) = steps.last_mut()
            && let Some(&previous) = group.passes.last()
            && compatibility.continues[position]
            && compatibility.shapes[position].is_some()
            && compatibility.shapes[position] == compatibility.shapes[previous]
            // Passes split because one binds what the other writes stay apart:
            // a render pass cannot do both.
            && incoming[position].iter().all(|&(from, resource)| {
                step_of[from] != current
                    || pass
                        .attachments
                        .as_ref()
                        .is_some_and(|attachments| attachments.attaches(resource))
            })
        {
            step_of[position] = current;
            group.passes.push(position);
            group.ops.end_with(ops);
        } else {
            step_of[position] = steps.len();
            steps.push(ExecuteStep::Render(RenderPassGroup {
                passes: vec![position],
                ops: ops.clone(),
            }));
        }
    }
    steps
}

/// Clears what a render pass would load without needing it, and does not
/// store it before. Only now is it known which passes begin a render pass.
///
/// This is only about the depth and stencil that nothing but a list uses:
/// other work may want all that was drawn.
pub(super) fn forget_unneeded(passes: &[LogicalPass], steps: &mut [ExecuteStep]) {
    let mut shared = FxHashSet::default();
    for pass in passes {
        if matches!(pass.unit, Unit::Work(_)) {
            shared.extend(pass.uses.iter().map(|resource_use| resource_use.resource));
        }
    }
    for position in 1..steps.len() {
        let (before, rest) = steps.split_at_mut(position);
        let ExecuteStep::Render(group) = &mut rest[0] else {
            continue;
        };
        let unneeded = passes[group.passes[0]].unneeded;
        let Some(ops) = &mut group.ops.depth_stencil else {
            continue;
        };
        if unneeded.is_empty() || shared.contains(&ops.resource) {
            continue;
        }
        let forgotten = ops.clear_loaded(unneeded);
        let last = before.iter_mut().rev().find_map(|step| match step {
            ExecuteStep::Render(group) => group
                .ops
                .depth_stencil
                .as_mut()
                .filter(|last| last.resource == ops.resource),
            ExecuteStep::Compute { .. } | ExecuteStep::Transfer { .. } => None,
        });
        if let Some(last) = last {
            last.discard(forgotten);
        }
    }
}

/// The first and last step using each resource, by first use.
pub(super) fn resource_spans(passes: &[LogicalPass], steps: &[ExecuteStep]) -> Vec<ResourceSpan> {
    let mut positions = FxHashMap::<ResourceId, usize>::default();
    let mut spans: Vec<ResourceSpan> = Vec::new();
    for (step_number, step) in steps.iter().enumerate() {
        let (members, ops) = match step {
            ExecuteStep::Render(group) => (group.passes.as_slice(), Some(&group.ops)),
            ExecuteStep::Compute { pass } | ExecuteStep::Transfer { pass } => {
                (std::slice::from_ref(pass), None)
            }
        };
        let draws_target = members
            .iter()
            .all(|&pass| matches!(passes[pass].unit, Unit::Target(_)));
        for resource_use in members.iter().flat_map(|&pass| &passes[pass].uses) {
            let is_scratch = draws_target
                && resource_use.attachment
                && ops.is_some_and(|ops| ops.uses_as_scratch(resource_use.resource));
            let position = *positions
                .entry(resource_use.resource)
                .or_insert(spans.len());
            if position == spans.len() {
                spans.push(ResourceSpan {
                    resource: resource_use.resource,
                    first_step: step_number,
                    last_step: step_number,
                    is_scratch,
                });
            } else {
                spans[position].last_step = step_number;
                spans[position].is_scratch &= is_scratch;
            }
        }
    }
    spans
}
