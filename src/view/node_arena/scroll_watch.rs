//! Noticing that a node with an `on_scroll` handler has scrolled.
//!
//! Scrolling has many causes, such as input, an animation, a command or
//! content that became shorter. Comparing offsets once a frame finds them all
//! and reports a node once, however often it moved in between.
use super::{NodeArena, NodeKey, ScrollExtent};

#[derive(Debug)]
pub(super) struct ScrollWatch {
    key: NodeKey,
    /// The offset last reported. `None` until the node has been laid out.
    seen: Option<(f32, f32)>,
}

impl NodeArena {
    pub(super) fn watch_scroll(&mut self, key: NodeKey, on: bool) {
        self.scroll_watches.retain(|watch| watch.key != key);
        if on {
            self.scroll_watches.push(ScrollWatch { key, seen: None });
        }
    }

    /// Takes the offsets of nodes that were just laid out for the first time
    /// as where they start. Being mounted scrolled is not a scroll.
    pub(crate) fn observe_new_scroll_watches(&mut self) {
        let mut watches = std::mem::take(&mut self.scroll_watches);
        watches.retain_mut(|watch| {
            let Some(node) = self.get(watch.key) else {
                return false;
            };
            watch
                .seen
                .get_or_insert_with(|| node.element.get_scroll_offset());
            true
        });
        self.scroll_watches = watches;
    }

    pub(crate) fn has_unreported_scroll(&self) -> bool {
        self.scroll_watches.iter().any(|watch| {
            watch.seen.is_some_and(|seen| {
                self.get(watch.key)
                    .is_some_and(|node| node.element.get_scroll_offset() != seen)
            })
        })
    }

    /// The nodes that scrolled since the last call.
    pub(crate) fn take_scrolled(&mut self) -> Vec<(NodeKey, ScrollExtent)> {
        self.observe_new_scroll_watches();
        let mut watches = std::mem::take(&mut self.scroll_watches);
        let mut scrolled = Vec::new();
        for watch in &mut watches {
            let extent = self.scroll_extent(watch.key);
            if watch.seen.replace(extent.offset) != Some(extent.offset) {
                scrolled.push((watch.key, extent));
            }
        }
        self.scroll_watches = watches;
        scrolled
    }
}
