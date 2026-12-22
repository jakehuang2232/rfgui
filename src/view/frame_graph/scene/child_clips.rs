//! What owners clip their contents to, besides the clips in the property
//! trees. Such a clip can be round. It applies to everything inside of the
//! owner, wherever that is painted, but for what one further in lets out.

use rustc_hash::FxHashMap;

use super::groups::GroupRefs;
use crate::ui::Rect;
use crate::view::node_arena::NodeKey;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChildClip {
    /// Where the owner itself is painted, which places the rectangle.
    pub groups: GroupRefs,
    pub rect: Rect,
    /// Top left, top right, bottom right, bottom left.
    pub radii: [f32; 4],
}

impl ChildClip {
    /// Whether it is a plain rectangle.
    pub(crate) fn is_square(&self) -> bool {
        self.radii.iter().all(|&radius| radius <= 0.0)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ChildClips(FxHashMap<NodeKey, ChildClip>);

impl ChildClips {
    pub(crate) fn get(&self, owner: NodeKey) -> Option<&ChildClip> {
        self.0.get(&owner)
    }

    /// Returns what the owner had before.
    pub(crate) fn set(&mut self, owner: NodeKey, clip: Option<ChildClip>) -> Option<ChildClip> {
        match clip {
            Some(clip) => self.0.insert(owner, clip),
            None => self.0.remove(&owner),
        }
    }
}
