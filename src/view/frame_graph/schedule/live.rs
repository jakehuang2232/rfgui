//! Which passes have to run.
//!
//! Decided from data dependencies alone. Order never keeps a pass alive.

use rustc_hash::{FxHashMap, FxHashSet};

use super::cut::LogicalPass;
use super::error::ScheduleError;
use super::input::ResourceId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Liveness {
    /// By pass index.
    pub live: Vec<bool>,
    /// The pass leaving the surface's final contents, and passes with
    /// requested side effects, in pass order.
    pub roots: Vec<usize>,
}

/// `carried_over` are the resources that hold contents from before the frame.
pub(super) fn find_live(
    carried_over: &FxHashSet<ResourceId>,
    passes: &[LogicalPass],
) -> Result<Liveness, ScheduleError> {
    let mut producers = FxHashMap::<(ResourceId, u32), usize>::default();
    let mut presented = None;
    for (position, pass) in passes.iter().enumerate() {
        for resource_use in &pass.uses {
            if let Some(version) = resource_use.write_version {
                producers.insert((resource_use.resource, version), position);
                if resource_use.resource == ResourceId::SurfaceColor {
                    presented = Some(position);
                }
            }
        }
    }

    let roots: Vec<_> = (0..passes.len())
        .filter(|&pass| passes[pass].traits.requested || presented == Some(pass))
        .collect();
    let mut live = vec![false; passes.len()];
    let mut stack = roots.clone();
    while let Some(position) = stack.pop() {
        if std::mem::replace(&mut live[position], true) {
            continue;
        }
        for resource_use in &passes[position].uses {
            let Some(version) = resource_use.read_version else {
                continue;
            };
            if let Some(&producer) = producers.get(&(resource_use.resource, version)) {
                stack.push(producer);
            }
        }
    }

    for (pass, _) in passes.iter().zip(&live).filter(|(_, live)| **live) {
        for resource_use in &pass.uses {
            if resource_use.read_version == Some(0)
                && !carried_over.contains(&resource_use.resource)
            {
                return Err(ScheduleError::MissingWriter {
                    reader: pass.unit,
                    resource: resource_use.resource,
                });
            }
        }
    }
    Ok(Liveness { live, roots })
}
