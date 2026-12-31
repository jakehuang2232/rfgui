//! Stage 2: which groups need a target of their own, and what goes into it.
//!
//! The paint order is cut into sections: the longest stretches that stay
//! inside one transform or effect. Sections nest, and each is decided on its
//! own, so a group that something else paints in the middle of composites
//! once per stretch, each where it belongs.
//!
//! Scrolls are always drawn directly and have no sections. An opacity of
//! exactly 1 does nothing and has none either, so that nothing can come to
//! depend on it.

mod decide;
mod path;
mod policy;
mod sections;

use std::rc::Rc;

use glam::Mat4;
use rustc_hash::FxHashSet;

use super::bounds::Bounds;
use super::delta::SceneDelta;
use super::dependents::Reach;
use super::groups::GroupId;
use super::resolve::error::ResolveError;
use super::resolve::properties::PropertySource;
use super::resolve::transform::TransformClass;
use super::resolve::{Resolver, SegmentPlacement};
use super::view::View;
use super::{Command, CommandId, OrderItem, Scene, SegmentId};
use crate::view::compositor::property_tree::{ClipNodeId, EffectNodeId, TransformNodeId};
use crate::view::node_arena::NodeKey;

#[cfg(test)]
mod tests;

/// The scene cut into sections.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Isolation {
    /// What is in no section, and the outermost sections, in paint order.
    pub items: Vec<SectionItem>,
    /// Outer sections come before the ones inside them.
    pub sections: Vec<Section>,
    pub runs: Vec<Run>,
    /// What the frame does without. Everything else is in it.
    pub excluded: Vec<Excluded>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SectionItem {
    /// Into [`Isolation::runs`].
    Run(usize),
    /// Into [`Isolation::sections`].
    Section(usize),
}

/// Consecutive commands of one segment. A segment that others are nested in
/// has a run between each two of them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    pub segment: SegmentId,
    pub commands: Rc<[CommandId]>,
    pub placement: SegmentPlacement,
    /// What the host's offset adds in the root target.
    pub host_delta: [f32; 2],
    pub clip: Option<ClipNodeId>,
    pub masks: Masks,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    pub key: SectionKey,
    pub parent: Option<usize>,
    /// The clip it composites under, with every clip above that one. Its
    /// content is clipped by what lies strictly below.
    pub boundary: Option<ClipNodeId>,
    pub effect: SectionEffect,
    /// What the host's offset adds when it composites into the root target.
    pub host_delta: [f32; 2],
    /// Around it, up to the section it composites into.
    pub masks: Masks,
    pub items: Vec<SectionItem>,
    pub decision: Decision,
    /// The group's owner shows in here what is behind itself. It sees past
    /// its own groups, and not past any other.
    pub looks_behind: bool,
}

/// Names the same section in every frame, as long as the ones before it of
/// the same group stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SectionKey {
    pub group: LayerGroup,
    /// Set for content that no clip of the group's owner applies to.
    pub escape: Option<Escape>,
    /// Counts the sections that are alike otherwise, in paint order.
    pub ordinal: u32,
}

/// How content composites that the clip of its group's owner does not apply
/// to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Escape {
    /// Under this clip, which is fixed to the viewport.
    Viewport(ClipNodeId),
    /// Under none. What clips it moves with the group.
    Unclipped,
    /// Under none, and not inside of the same masks as the group. This clip
    /// decides which.
    Unmasked(ClipNodeId),
}

/// The owners around something, up to the section it is in, whose child clips
/// apply to it, outermost first.
pub(crate) type Masks = Rc<[NodeKey]>;

/// A group that can need a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LayerGroup {
    Transform(TransformNodeId),
    Effect(EffectNodeId),
}

impl LayerGroup {
    pub(crate) fn owner(self) -> NodeKey {
        GroupId::from(self).owner()
    }
}

impl From<LayerGroup> for GroupId {
    fn from(group: LayerGroup) -> Self {
        match group {
            LayerGroup::Transform(id) => id.into(),
            LayerGroup::Effect(id) => id.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SectionEffect {
    Transform { matrix: Mat4, class: TransformClass },
    Opacity(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// What the section holds takes the effect on itself.
    Direct,
    Isolate(IsolateReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IsolateReason {
    /// Something in the section cannot apply the effect by itself.
    NotAbsorbed,
    /// Something in the section must not see past it.
    HidesBehind,
    /// Not proven that nothing in the section overlaps.
    MayOverlap,
    /// See [`policy`].
    Policy,
}

/// A segment the frame leaves out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Excluded {
    pub segment: SegmentId,
    pub reason: ExcludeReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExcludeReason {
    /// Something the segment refers to has no value.
    Unresolved(ResolveError),
    /// The group's owner is not around the segment's owner, or not in the
    /// order in which the groups are nested.
    Misplaced(GroupId),
    /// Where the command lands is not finite.
    Bounds(CommandId),
}

impl From<ResolveError> for ExcludeReason {
    fn from(error: ResolveError) -> Self {
        Self::Unresolved(error)
    }
}

/// The only command of a group, before the group's opacity is applied to it.
pub(crate) struct LoneCommand<'a, C> {
    pub command: &'a Command<C>,
    pub placement: SegmentPlacement,
    /// Where its bounds land in the root target.
    pub bounds: Bounds,
    pub view: View,
}

/// The scene cut into sections, kept from frame to frame.
#[derive(Default)]
pub(super) struct Isolator {
    segments: sections::Segments,
    pub isolation: Isolation,
}

/// What a frame changed in the scene.
pub(super) struct Changes<'a> {
    /// Since the last frame.
    pub deltas: &'a [SceneDelta],
    /// The segments whose groups have other values or are other ones.
    pub reach: &'a Reach,
    /// There was no last frame.
    pub is_first: bool,
}

/// Which of [`Isolation::runs`] are not what they were in the last frame, by
/// the same index.
#[derive(Debug)]
pub(super) enum ChangedRuns {
    All,
    Some(Vec<bool>),
}

impl ChangedRuns {
    pub(super) fn has(&self, run: usize) -> bool {
        match self {
            Self::All => true,
            Self::Some(changed) => changed.get(run).copied().unwrap_or(true),
        }
    }
}

impl Isolator {
    /// `fades_exactly` says whether drawing a lone command with an opacity
    /// gives the same pixels as drawing it into a target of its own and
    /// compositing that. It is asked only when nothing around the command
    /// stands in the way.
    pub(super) fn update<C, P: PropertySource>(
        &mut self,
        scene: &Scene<C>,
        resolver: &mut Resolver<'_, P>,
        view: &View,
        changes: &Changes<'_>,
        fades_exactly: impl Fn(LoneCommand<'_, C>) -> bool,
    ) -> ChangedRuns {
        let mut has_new_order = changes.is_first;
        let mut has_new_traits = false;
        let mut updated = FxHashSet::default();
        for delta in changes.deltas {
            match *delta {
                SceneDelta::InsertCommand { .. }
                | SceneDelta::InsertSegment { .. }
                | SceneDelta::RemoveCommand { .. }
                | SceneDelta::RemoveSegment { .. }
                | SceneDelta::Move { .. } => has_new_order = true,
                SceneDelta::UpdateContent {
                    command,
                    has_new_traits: new,
                } => {
                    has_new_traits |= new;
                    updated.extend(scene.parent(OrderItem::Command(command)));
                }
                // These reach segments.
                SceneDelta::Regroup { .. } | SceneDelta::ChildClip { .. } => {}
            }
        }
        let segments = &mut self.segments;
        segments.forget(changes.reach, !has_new_order);
        if has_new_order {
            segments.reorder(scene);
        }
        // Whether a command is drawn directly can depend on what it draws.
        let is_same = !has_new_order
            && !has_new_traits
            && changes.reach.is_nothing()
            && !updated.iter().any(|&segment| segments.is_grouped(segment));
        if is_same {
            return ChangedRuns::Some(segments.runs_of(&updated));
        }
        let runs = &mut self.isolation.runs;
        let kept = segments.check(scene, resolver, view, &updated, has_new_order, runs);
        if let Some(changed) = kept {
            return ChangedRuns::Some(changed);
        }
        let old = std::mem::replace(
            &mut self.isolation,
            segments.cut(scene, resolver.properties(), view),
        );
        decide::decide(scene, resolver, view, &mut self.isolation, fades_exactly);
        // A segment that is left out now, or no longer, moves the others.
        let segment = |run: &Run| run.segment;
        let are_aligned = !has_new_order
            && old
                .runs
                .iter()
                .map(segment)
                .eq(self.isolation.runs.iter().map(segment));
        if are_aligned {
            ChangedRuns::Some(segments.changed())
        } else {
            ChangedRuns::All
        }
    }
}
