//! The scene's targets, frame after frame.
//!
//! Every stage keeps what it made from and what that came to, and makes
//! again only what the frame reaches. A planner without a last frame makes
//! everything, which has to come to the same.

use rustc_hash::FxHashSet;

use super::Scene;
use super::delta::SceneDelta;
use super::dependents::{Dependents, Reach};
use super::isolate::{Changes, Isolation, Isolator, LoneCommand};
use super::resolve::Resolver;
use super::resolve::properties::PropertySource;
use super::targets::{TargetPlanner, Targets};
use super::view::View;
use crate::view::node_arena::NodeKey;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct ScenePlanner {
    dependents: Dependents,
    isolator: Isolator,
    targets: TargetPlanner,
    view: Option<View>,
}

/// The property nodes of a frame.
pub(crate) struct Properties<'a, P> {
    pub nodes: &'a P,
    /// The owners whose nodes may differ from the last frame's, if known.
    pub written: Option<&'a FxHashSet<NodeKey>>,
}

impl ScenePlanner {
    /// `deltas` are all changes of the scene since the last call. For
    /// `fades_exactly` see [`Isolator::update`].
    pub(crate) fn plan<C, P: PropertySource>(
        &mut self,
        scene: &Scene<C>,
        deltas: &[SceneDelta],
        properties: Properties<'_, P>,
        view: &View,
        fades_exactly: impl Fn(LoneCommand<'_, C>) -> bool,
    ) {
        let Properties { nodes, written } = properties;
        let mut reach = self.dependents.update(scene, deltas, nodes, written);
        let last_view = self.view.replace(*view);
        if last_view != Some(*view) {
            reach = Reach::Everything;
        }
        let mut resolver = Resolver::new(nodes, scene.snap_chain(), view.scale);
        let changes = Changes {
            deltas,
            reach: &reach,
            is_first: last_view.is_none(),
        };
        let changed = self
            .isolator
            .update(scene, &mut resolver, view, &changes, fades_exactly);
        let isolation = &self.isolator.isolation;
        self.targets
            .update(scene, &mut resolver, view, isolation, &changed);
    }

    pub(crate) fn isolation(&self) -> &Isolation {
        &self.isolator.isolation
    }

    /// Of the last frame planned.
    pub(crate) fn targets(&self) -> &Targets {
        &self.targets.targets
    }
}
