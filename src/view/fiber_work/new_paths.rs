//! Patches name a node by its path in the old tree. Siblings that came, went
//! or moved put it somewhere else in the new one.
use super::RsxNode;
use rustc_hash::FxHashMap;

/// Which new child each child of an old list became.
type Matches = Option<Vec<Option<usize>>>;

/// The child lists matched so far in one patch batch. Addresses are only
/// keys, never dereferenced; both trees outlive the batch. A shared subtree
/// can stand in several places, so the new list is part of the key.
#[derive(Default)]
pub(super) struct NewPathIndex {
    lists: FxHashMap<(*const RsxNode, *const RsxNode), Matches>,
}

impl NewPathIndex {
    /// The path in `new_root` of the node at `path` in `old_root`, or `None`
    /// when that node is gone.
    pub(super) fn translate(
        &mut self,
        old_root: &RsxNode,
        new_root: &RsxNode,
        path: &[usize],
    ) -> Option<Vec<usize>> {
        if old_root.identity() != new_root.identity() {
            return None;
        }
        let (mut old, mut new) = (old_root, new_root);
        let mut new_path = Vec::with_capacity(path.len());
        for &index in path {
            let (old_children, new_children) = (old.children()?, new.children()?);
            let matches = self
                .lists
                .entry((std::ptr::from_ref(old), std::ptr::from_ref(new)))
                .or_insert_with(|| crate::ui::matched_children(old_children, new_children));
            let new_index = match matches {
                None => index,
                Some(matches) => (*matches.get(index)?)?,
            };
            old = old_children.get(index)?;
            new = new_children.get(new_index)?;
            new_path.push(new_index);
        }
        Some(new_path)
    }
}
