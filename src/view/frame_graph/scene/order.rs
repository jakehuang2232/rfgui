//! The paint order: every segment's children as a doubly linked list.
//!
//! Links always name live items. The accessors return options all the same,
//! so a mistake here loses an item instead of the process.

use super::groups::GroupRefs;
use super::{OrderItem, Scene, SegmentId};

#[derive(Clone, Copy, Debug)]
pub(super) struct Links {
    /// `None` only for the root segment.
    parent: Option<SegmentId>,
    previous: Option<OrderItem>,
    next: Option<OrderItem>,
}

impl Links {
    /// In `parent`, but not in its list yet.
    pub(super) fn under(parent: SegmentId) -> Self {
        Self {
            parent: Some(parent),
            previous: None,
            next: None,
        }
    }
}

pub(super) struct SegmentNode {
    links: Links,
    pub(super) groups: GroupRefs,
    first: Option<OrderItem>,
}

impl SegmentNode {
    pub(super) fn new(parent: Option<SegmentId>, groups: GroupRefs) -> Self {
        Self {
            links: Links {
                parent,
                previous: None,
                next: None,
            },
            groups,
            first: None,
        }
    }
}

impl<C> Scene<C> {
    /// Every item but the root, in paint order. A segment comes right before
    /// what it holds.
    pub(crate) fn paint_order(&self) -> PaintOrder<'_, C> {
        PaintOrder {
            scene: self,
            next: self.segments.get(self.root).and_then(|root| root.first),
        }
    }

    pub(crate) fn parent(&self, item: OrderItem) -> Option<SegmentId> {
        self.links(item)?.parent
    }

    /// The item right before this one in the same segment.
    pub(crate) fn previous(&self, item: OrderItem) -> Option<OrderItem> {
        self.links(item)?.previous
    }

    fn links(&self, item: OrderItem) -> Option<&Links> {
        match item {
            OrderItem::Command(id) => self.commands.get(id).map(|node| &node.links),
            OrderItem::Segment(id) => self.segments.get(id).map(|node| &node.links),
        }
    }

    fn links_mut(&mut self, item: OrderItem) -> Option<&mut Links> {
        match item {
            OrderItem::Command(id) => self.commands.get_mut(id).map(|node| &mut node.links),
            OrderItem::Segment(id) => self.segments.get_mut(id).map(|node| &mut node.links),
        }
    }

    /// Whether `segment` is `ancestor` or somewhere in it.
    pub(super) fn is_within(&self, segment: SegmentId, ancestor: SegmentId) -> bool {
        let mut cursor = Some(segment);
        while let Some(segment) = cursor {
            if segment == ancestor {
                return true;
            }
            cursor = self.parent(OrderItem::Segment(segment));
        }
        false
    }

    /// Puts an unlinked item into `parent`'s list.
    pub(super) fn link(&mut self, item: OrderItem, parent: SegmentId, after: Option<OrderItem>) {
        let next = match after {
            Some(after) => self.links(after).and_then(|links| links.next),
            None => self.segments.get(parent).and_then(|node| node.first),
        };
        if let Some(links) = self.links_mut(item) {
            links.parent = Some(parent);
        }
        self.join(parent, after, Some(item));
        self.join(parent, Some(item), next);
    }

    /// Takes an item out of its segment's list.
    pub(super) fn unlink(&mut self, item: OrderItem) {
        let Some(&Links {
            parent: Some(parent),
            previous,
            next,
        }) = self.links(item)
        else {
            return;
        };
        self.join(parent, previous, next);
    }

    /// Makes two items neighbours. `None` stands for that end of the list.
    fn join(&mut self, parent: SegmentId, before: Option<OrderItem>, after: Option<OrderItem>) {
        match before {
            Some(before) => {
                if let Some(links) = self.links_mut(before) {
                    links.next = after;
                }
            }
            None => {
                if let Some(node) = self.segments.get_mut(parent) {
                    node.first = after;
                }
            }
        }
        if let Some(links) = after.and_then(|after| self.links_mut(after)) {
            links.previous = before;
        }
    }

    /// Frees an unlinked segment and everything in it.
    pub(super) fn free_segment(&mut self, segment: SegmentId) {
        let mut pending = vec![segment];
        while let Some(segment) = pending.pop() {
            let mut child = self.segments.remove(segment).and_then(|node| node.first);
            while let Some(item) = child {
                child = self.links(item).and_then(|links| links.next);
                match item {
                    OrderItem::Command(id) => {
                        self.commands.remove(id);
                    }
                    OrderItem::Segment(id) => pending.push(id),
                }
            }
        }
    }
}

/// See [`Scene::paint_order`].
pub(crate) struct PaintOrder<'a, C> {
    scene: &'a Scene<C>,
    next: Option<OrderItem>,
}

impl<C> PaintOrder<'_, C> {
    fn following(&self, mut item: OrderItem) -> Option<OrderItem> {
        if let OrderItem::Segment(id) = item {
            let first = self.scene.segments.get(id)?.first;
            if first.is_some() {
                return first;
            }
        }
        loop {
            let links = self.scene.links(item)?;
            if links.next.is_some() {
                return links.next;
            }
            item = OrderItem::Segment(links.parent?);
        }
    }
}

impl<C> Iterator for PaintOrder<'_, C> {
    type Item = OrderItem;

    fn next(&mut self) -> Option<OrderItem> {
        let item = self.next?;
        self.next = self.following(item);
        Some(item)
    }
}
