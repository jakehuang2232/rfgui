//! What a recording was made from, and which of that changed since.

use rustc_hash::FxHashSet;

use super::walk::LatePlace;
use super::{SceneRecorder, SubtreeFlags};
use crate::view::compositor::paint_generation::LocalPaintGenerations;
use crate::view::compositor::property_tree::{NodePropertyState, ScrollNodeId, ScrollNodeSnapshot};
use crate::view::compositor::{PaintGenerationTracker, PropertyTrees};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::paint::PaintRecordingContext;

#[derive(Default)]
pub(super) struct Inputs {
    pub stable_id: u64,
    /// Of the subtree.
    pub mutation: Option<u64>,
    /// Of the subtree.
    pub translation: Option<u64>,
    /// What the parent handed down. `None` is the default.
    context: Option<Box<PaintRecordingContext>>,
    pub properties: PropertyInputs,
    pub generations: Option<LocalPaintGenerations>,
    pub late: Option<LatePlace>,
    /// Whether the node replaces its clip with the viewport's, in the late
    /// phase.
    pub clips_to_viewport: bool,
    /// Of the node, if it is culled.
    pub culled_at: Option<u64>,
}

/// What recording a node reads from the property trees. The other values in
/// them, and those of its ancestors, are for drawing alone: a move, a fade or
/// a clip of another size changes nothing that was recorded.
#[derive(Default, PartialEq)]
pub(super) struct PropertyInputs {
    /// Names the property nodes it paints in.
    state: Option<NodePropertyState>,
    /// Whether it replaces the clip above it with one of its own.
    replaces_clip: bool,
    /// Its own, which its scrollbars show. Few nodes have one, so it is boxed.
    scroll: Option<Box<ScrollNodeSnapshot>>,
}

impl PropertyInputs {
    pub(super) fn observe(trees: &PropertyTrees, key: NodeKey) -> Self {
        let state = trees.node_state_for(key);
        let scroll = ScrollNodeId(key);
        let scrolls = state.is_some_and(|state| state.descendants.scroll == Some(scroll));
        let clip =
            state.and_then(|state| trees.authoritative_self_clip_for_owner(key, state.paint));
        Self {
            state,
            replaces_clip: clip.is_some(),
            scroll: scrolls
                .then(|| trees.scroll_snapshot_for(scroll).map(Box::new))
                .flatten(),
        }
    }
}

impl Inputs {
    pub(super) fn set_context(&mut self, context: &PaintRecordingContext) {
        if !self.has_context(context) {
            let is_default = *context == PaintRecordingContext::default();
            self.context = (!is_default).then(|| Box::new(context.clone()));
        }
    }

    pub(super) fn has_context(&self, context: &PaintRecordingContext) -> bool {
        match &self.context {
            Some(own) => **own == *context,
            None => *context == PaintRecordingContext::default(),
        }
    }

    /// Whether everything the arena tracks below `key` is as it was.
    pub(super) fn is_as_in(&self, arena: &NodeArena, key: NodeKey, subtree: SubtreeFlags) -> bool {
        let is_in_place = || {
            let translation = arena.subtree_translation_revision(key);
            translation.is_some() && translation == self.translation
        };
        let mutation = arena.subtree_mutation_revision(key);
        mutation.is_some()
            && mutation == self.mutation
            && (!subtree.is_in_viewport || is_in_place())
    }
}

impl SceneRecorder {
    /// The nodes whose recording was made from other properties than they
    /// have now, or that are to be left out, with everything above them.
    pub(super) fn touched(
        &self,
        arena: &NodeArena,
        properties: &PropertyTrees,
        generations: &PaintGenerationTracker,
        left_out: &FxHashSet<NodeKey>,
    ) -> FxHashSet<NodeKey> {
        let mut touched = FxHashSet::default();
        let mut touch = |key: NodeKey| {
            let mut cursor = Some(key);
            while let Some(key) = cursor.filter(|key| touched.insert(*key)) {
                cursor = arena.parent_of(key);
            }
        };
        let last = self.last.as_ref();
        // Nobody comes by the nodes that are gone.
        let known = |key: &NodeKey| {
            let node = self.nodes.get(key).filter(|_| arena.contains_key(*key))?;
            Some((*key, &node.inputs))
        };

        let has_changed = |(key, inputs): &(NodeKey, &Inputs)| {
            PropertyInputs::observe(properties, *key) != inputs.properties
        };
        let written = last.and_then(|last| properties.property_writes_since(&last.properties));
        match written {
            Some(written) => {
                let known = written.iter().filter_map(known);
                known.filter(has_changed).for_each(|(key, _)| touch(key));
            }
            None => {
                let known = self.nodes.keys().filter_map(known);
                known.filter(has_changed).for_each(|(key, _)| touch(key));
            }
        }

        let has_changed = |(key, inputs): &(NodeKey, &Inputs)| {
            generations.local_generations_for(*key) != inputs.generations
        };
        let written = last.and_then(|last| generations.generation_writes_since(&last.generations));
        match written {
            Some(written) => {
                let known = written.iter().filter_map(known);
                known.filter(has_changed).for_each(|(key, _)| touch(key));
            }
            None => {
                let known = self.nodes.keys().filter_map(known);
                known.filter(has_changed).for_each(|(key, _)| touch(key));
            }
        }

        let left_out = left_out.iter().filter_map(known);
        left_out.for_each(|(key, _)| touch(key));
        touched
    }
}
