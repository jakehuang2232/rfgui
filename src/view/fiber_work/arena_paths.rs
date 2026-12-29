//! RSX child indices include fragments. Arena child indices count the
//! children each fragment contributes to its enclosing list.
use super::{RsxNode, arena_root_count, new_paths::NewPathIndex};
use rustc_hash::FxHashMap;

/// One immutable root for one patch batch. Parent addresses are only keys,
/// never dereferenced. Borrowing the root keeps every child list alive.
pub(crate) struct ArenaPathIndex<'a> {
    pub(super) root: &'a RsxNode,
    lists: FxHashMap<*const RsxNode, ChildOffsets>,
    path: Vec<usize>,
    new_paths: NewPathIndex,
}

#[derive(Default)]
struct ChildOffsets {
    scanned: usize,
    // Empty while all visited children contribute exactly one arena slot.
    // Otherwise ends[i] is the flattened width through child i inclusive.
    ends: Vec<usize>,
}

impl ChildOffsets {
    fn before(&mut self, children: &[RsxNode], index: usize) -> usize {
        // Extend only to the requested index. Sparse edits near the start of
        // a long list need not visit its tail.
        while self.scanned < index {
            let width = arena_root_count(&children[self.scanned]);
            if width != 1 && self.ends.is_empty() {
                self.ends.extend(1..=self.scanned);
            }
            if width != 1 || !self.ends.is_empty() {
                self.ends
                    .push(self.ends.last().copied().unwrap_or(0) + width);
            }
            self.scanned += 1;
        }
        if self.ends.is_empty() || index == 0 {
            index
        } else {
            self.ends[index - 1]
        }
    }
}

impl<'a> ArenaPathIndex<'a> {
    pub(crate) fn new(root: &'a RsxNode) -> Self {
        Self {
            root,
            lists: FxHashMap::default(),
            path: Vec::new(),
            new_paths: NewPathIndex::default(),
        }
    }

    /// Where the node at `path` is in `new_root`, which this root became.
    pub(super) fn in_new(&mut self, new_root: &RsxNode, path: &[usize]) -> Option<Vec<usize>> {
        self.new_paths.translate(self.root, new_root, path)
    }

    pub(crate) fn translate(&mut self, path: &[usize]) -> Option<&[usize]> {
        let mut node = self.root;
        self.path.clear();
        let mut offset = 0;
        for &index in path {
            let children = node.children()?;
            let child = children.get(index)?;
            if index != 0 {
                offset += self
                    .lists
                    .entry(std::ptr::from_ref(node))
                    .or_default()
                    .before(children, index);
            }
            // A fragment stays at the same arena depth. Its offset carries
            // into its children, even across nested fragments.
            if !matches!(child, RsxNode::Fragment(_)) {
                self.path.push(offset);
                offset = 0;
            }
            node = child;
        }
        Some(&self.path)
    }
}
