//! Keeps what the last frame computed for as long as its input stays equal.
//!
//! Every layer is kept together with the one input its function takes, and
//! replaced only as a whole. So a compile that fails part way leaves nothing
//! behind that a later one could mistake for its own.

use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::Schedule;
use super::declare::declare;
use super::error::ScheduleError;
use super::input::{InputIndex, ListEntry, ResourceId, ScheduleInput, TargetId, TargetList};
use super::outline::Outline;
use super::plan::FinalPlan;
use super::rewrite::SurfaceForwarding;
use super::structure::Structure;
use super::summary::ListSummary;
use super::values::{FrameValues, check_stable_keys};

/// The layers of the last schedule.
#[derive(Default)]
pub(crate) struct ScheduleCache {
    /// Of the targets in the last input.
    summaries: FxHashMap<TargetId, CachedSummary>,
    structure: Option<CachedStructure>,
    plan: Option<CachedPlan>,
    /// About the last call, up to where it failed if it did.
    pub reuse: ScheduleReuse,
}

/// What one compile could take from the one before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScheduleReuse {
    /// Lists that are new or have changed entries.
    pub lists_summarized: usize,
    /// Runs and passes declared to make the structure. Zero if it was reused.
    pub runs_walked: usize,
    pub structure: bool,
    pub plan: bool,
    /// Filled in by the caller, which is the one to allocate.
    pub allocation: bool,
}

struct CachedSummary {
    entries: Rc<[ListEntry]>,
    summary: Rc<ListSummary>,
}

struct CachedStructure {
    outline: Outline,
    /// Positions in the outline's resources.
    resource_slots: FxHashMap<ResourceId, usize>,
    structure: Rc<Structure>,
}

struct CachedPlan {
    structure: Rc<Structure>,
    forwarding: Option<Rc<SurfaceForwarding>>,
    plan: Rc<FinalPlan>,
}

impl ScheduleCache {
    pub(crate) fn schedule(&mut self, input: &ScheduleInput) -> Result<Schedule, ScheduleError> {
        self.reuse = ScheduleReuse::default();
        let outline = self.outline(input);
        self.schedule_outline(input, outline)
    }

    /// The input's outline, with a new summary only for lists that changed.
    fn outline(&mut self, input: &ScheduleInput) -> Outline {
        let mut previous = std::mem::take(&mut self.summaries);
        self.summaries.reserve(input.targets.len());
        Outline::new(input, |list| {
            let summary = self.summarize(list, previous.remove(&list.id));
            let cached = CachedSummary {
                entries: Rc::clone(&list.entries),
                summary: Rc::clone(&summary),
            };
            self.summaries.insert(list.id, cached);
            summary
        })
    }

    fn summarize(&mut self, list: &TargetList, cached: Option<CachedSummary>) -> Rc<ListSummary> {
        let previous = match cached {
            Some(CachedSummary { entries, summary }) => {
                if Rc::ptr_eq(&entries, &list.entries) || entries == list.entries {
                    return summary;
                }
                Some(summary)
            }
            None => None,
        };
        self.reuse.lists_summarized += 1;
        let summary = ListSummary::of(&list.entries);
        // Comparing outlines stops at summaries that are the same allocation.
        previous
            .filter(|previous| **previous == summary)
            .unwrap_or_else(|| Rc::new(summary))
    }

    /// `outline` is the input's.
    pub(super) fn schedule_outline(
        &mut self,
        input: &ScheduleInput,
        outline: Outline,
    ) -> Result<Schedule, ScheduleError> {
        check_stable_keys(input)?;
        // What is not taken here stays for the next call if this one fails.
        let cached = match self.structure.take_if(|cached| cached.outline == outline) {
            Some(cached) => {
                self.reuse.structure = true;
                cached
            }
            None => {
                let index = InputIndex::new(&outline)?;
                let declaration = declare(&index)?;
                self.reuse.runs_walked = declaration.items.len();
                let structure = Rc::new(Structure::new(&index, declaration)?);
                CachedStructure {
                    resource_slots: index.into_resource_slots(),
                    structure,
                    outline,
                }
            }
        };
        let CachedStructure {
            resource_slots,
            structure,
            ..
        } = self.structure.insert(cached);

        let values = FrameValues {
            input,
            resource_slots,
        };
        values.check_targets()?;
        let rewrite = match &structure.forwarding {
            Ok(candidate) => candidate.settle(&structure.passes, &values),
            Err(refusal) => Err(*refusal),
        };
        let forwarding = rewrite.as_ref().ok();

        let cached = match self.plan.take_if(|cached| {
            Rc::ptr_eq(&cached.structure, structure) && cached.forwarding.as_ref() == forwarding
        }) {
            Some(cached) => {
                self.reuse.plan = true;
                cached
            }
            None => CachedPlan {
                plan: Rc::new(FinalPlan::new(structure, forwarding.map(Rc::as_ref))?),
                structure: Rc::clone(structure),
                forwarding: forwarding.cloned(),
            },
        };
        let plan = Rc::clone(&self.plan.insert(cached).plan);

        Ok(Schedule {
            clear_values: values.step_clear_values(&plan.passes, &plan.steps),
            mismatches: values.mismatches(&plan.passes),
            structure: Rc::clone(structure),
            rewrite,
            plan,
        })
    }
}
