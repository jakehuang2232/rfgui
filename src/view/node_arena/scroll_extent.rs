//! Reading how far a node is scrolled while an event is delivered.
use super::{NodeArena, NodeKey, Placeholder};
use crate::view::base_component::ElementTrait;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScrollExtent {
    pub(crate) offset: (f32, f32),
    pub(crate) max: (f32, f32),
    /// The size of the area the content is seen through.
    pub(crate) view: (f32, f32),
}

impl ScrollExtent {
    fn of(element: &dyn ElementTrait) -> Self {
        Self {
            offset: element.get_scroll_offset(),
            max: element
                .scroll_destination((0., 0.), (f32::INFINITY, f32::INFINITY))
                .unwrap_or_default(),
            view: element.scroll_view_size(),
        }
    }
}

impl NodeArena {
    /// Also right for the node whose handler is running. Its element is out
    /// of the arena then, so its extent was noted when it was taken.
    pub(crate) fn scroll_extent(&self, key: NodeKey) -> ScrollExtent {
        let Some(node) = self.get(key) else {
            return ScrollExtent::default();
        };
        if !node.element.as_any().is::<Placeholder>() {
            return ScrollExtent::of(node.element.as_ref());
        }
        match self.taken_scroll_extent.get() {
            Some((taken, extent)) if taken == key => extent,
            _ => ScrollExtent::default(),
        }
    }

    pub(super) fn note_taken_scroll_extent(&self, key: NodeKey, element: &dyn ElementTrait) {
        self.taken_scroll_extent
            .set(Some((key, ScrollExtent::of(element))));
    }
}
