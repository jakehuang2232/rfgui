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

use glam::Mat4;

use super::bounds::Bounds;
use super::groups::GroupId;
use super::resolve::error::ResolveError;
use super::resolve::properties::PropertySource;
use super::resolve::transform::TransformClass;
use super::resolve::{Resolver, SegmentPlacement};
use super::view::View;
use super::{Command, CommandId, Scene, SegmentId};
use crate::view::compositor::property_tree::{ClipNodeId, EffectNodeId, TransformNodeId};
use crate::view::node_arena::NodeKey;

#[cfg(test)]
mod tests;

/// The scene cut into sections.
#[derive(Clone, Debug, Default)]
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
    pub commands: Vec<CommandId>,
    pub placement: SegmentPlacement,
    /// What the host's offset adds in the root target.
    pub host_delta: [f32; 2],
    pub clip: Option<ClipNodeId>,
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
    pub items: Vec<SectionItem>,
    pub decision: Decision,
}

/// Names the same section in every frame, as long as the ones before it of
/// the same group stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SectionKey {
    pub group: LayerGroup,
    /// Set for content that no clip of the group's owner applies to: the
    /// clip it hangs from instead.
    pub escape: Option<ClipNodeId>,
    /// Counts the sections that are alike otherwise, in paint order.
    pub ordinal: u32,
}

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

/// `fades_exactly` says whether drawing a lone command with an opacity gives
/// the same pixels as drawing it into a target of its own and compositing
/// that. It is asked only when nothing around the command stands in the way.
pub(crate) fn isolate<C, P: PropertySource>(
    scene: &Scene<C>,
    resolver: &mut Resolver<'_, P>,
    view: &View,
    fades_exactly: impl Fn(LoneCommand<'_, C>) -> bool,
) -> Isolation {
    let mut isolation = sections::cut(scene, resolver, view);
    decide::decide(scene, resolver, view, &mut isolation, fades_exactly);
    isolation
}
