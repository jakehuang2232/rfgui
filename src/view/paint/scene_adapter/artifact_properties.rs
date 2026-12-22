//! Property nodes read from an artifact's snapshots, for artifacts made by
//! hand.

use rustc_hash::FxHashMap;

use crate::view::compositor::property_tree::{
    ClipNodeId, ClipNodeSnapshot, EffectNodeId, EffectNodeSnapshot, LayoutPositionNodeId,
    LayoutPositionNodeSnapshot, ScrollNodeId, ScrollNodeSnapshot, TransformNodeId,
    TransformNodeSnapshot, VisualOffsetNodeId, VisualOffsetNodeSnapshot,
};
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::paint::PaintArtifact;

pub(crate) struct ArtifactProperties {
    transforms: FxHashMap<TransformNodeId, TransformNodeSnapshot>,
    clips: FxHashMap<ClipNodeId, ClipNodeSnapshot>,
    effects: FxHashMap<EffectNodeId, EffectNodeSnapshot>,
    scrolls: FxHashMap<ScrollNodeId, ScrollNodeSnapshot>,
    layout_positions: FxHashMap<LayoutPositionNodeId, LayoutPositionNodeSnapshot>,
    visual_offsets: FxHashMap<VisualOffsetNodeId, VisualOffsetNodeSnapshot>,
}

impl ArtifactProperties {
    pub(crate) fn new(artifact: &PaintArtifact) -> Self {
        Self {
            transforms: by_id(&artifact.transform_nodes, |node| node.id),
            clips: by_id(&artifact.clip_nodes, |node| node.id),
            effects: by_id(&artifact.effect_nodes, |node| node.id),
            scrolls: by_id(&artifact.scroll_nodes, |node| node.id),
            layout_positions: by_id(&artifact.layout_position_nodes, |node| node.id),
            visual_offsets: by_id(&artifact.visual_offset_nodes, |node| node.id),
        }
    }
}

fn by_id<K: Eq + std::hash::Hash, N: Copy>(nodes: &[N], id: impl Fn(&N) -> K) -> FxHashMap<K, N> {
    nodes.iter().map(|node| (id(node), *node)).collect()
}

impl PropertySource for ArtifactProperties {
    fn transform(&self, id: TransformNodeId) -> Option<TransformNodeSnapshot> {
        self.transforms.get(&id).copied()
    }

    fn clip(&self, id: ClipNodeId) -> Option<ClipNodeSnapshot> {
        self.clips.get(&id).copied()
    }

    fn effect(&self, id: EffectNodeId) -> Option<EffectNodeSnapshot> {
        self.effects.get(&id).copied()
    }

    fn scroll(&self, id: ScrollNodeId) -> Option<ScrollNodeSnapshot> {
        self.scrolls.get(&id).copied()
    }

    fn layout_position(&self, id: LayoutPositionNodeId) -> Option<LayoutPositionNodeSnapshot> {
        self.layout_positions.get(&id).copied()
    }

    fn visual_offset(&self, id: VisualOffsetNodeId) -> Option<VisualOffsetNodeSnapshot> {
        self.visual_offsets.get(&id).copied()
    }
}
