//! Where owners meet the pixel grid. This chain follows the component tree,
//! not the paint order. Every owner has a node, with or without snap points,
//! so the chain also says which owner is inside which.

use rustc_hash::FxHashMap;

use super::groups::SnapNodeId;
use crate::view::compositor::property_tree::LayoutPositionNodeId;

/// One owner's snap points. Each, in order, snaps the paint offset reaching
/// it. An owner without points paints at its parent's offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SnapNode {
    pub parent: Option<SnapNodeId>,
    /// The layout frame the points are relative to; `None` is the viewport.
    pub frame: Option<LayoutPositionNodeId>,
    pub points: [Option<[f32; 2]>; 2],
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SnapChain(FxHashMap<SnapNodeId, SnapNode>);

impl SnapChain {
    pub(crate) fn get(&self, id: SnapNodeId) -> Option<&SnapNode> {
        self.0.get(&id)
    }

    /// Returns the node `id` named before.
    pub(crate) fn insert(&mut self, id: SnapNodeId, node: SnapNode) -> Option<SnapNode> {
        self.0.insert(id, node)
    }

    pub(crate) fn remove(&mut self, id: SnapNodeId) -> Option<SnapNode> {
        self.0.remove(&id)
    }
}
