//! Walks the children of a node. Of many, only those that changed.

use std::ops::Range;

use super::walk::{Children, Parent, Walk};
use super::{RecordedNode, SubtreeFlags};
use crate::view::base_component::{Element, ElementTrait};
use crate::view::frame_graph::scene::{OrderItem, SegmentId};
use crate::view::node_arena::NodeKey;
use crate::view::node_map::NodeMap;
use crate::view::paint::PaintRecordingContext;

/// A shorter list is always walked as a whole.
pub(super) const LONG_LIST: usize = 32;

/// How many of `children` can be looked up one by one before it costs as much
/// as a look at every child.
pub(super) fn few_of(children: usize) -> usize {
    children / 8
}

/// What became of the children of a node when they were walked.
#[derive(Default)]
pub(super) struct ChildList {
    /// How many of them paint before the node's own last chunks.
    inner: usize,
    /// About all of them.
    pub(super) subtree: SubtreeFlags,
    /// Of a long list, those that draw something, by index, and where.
    drawn: Vec<(usize, SegmentId)>,
}

/// How to walk the children of one node.
pub(super) struct ListWalk<'a> {
    pub element: &'a dyn ElementTrait,
    pub parent: Parent,
    pub context: &'a PaintRecordingContext,
    pub children: Children,
    /// The context that all of them get, if that is one.
    common: Option<PaintRecordingContext>,
    /// What became of them the last time, if that still holds for all that
    /// did not change themselves.
    last: Option<Box<ChildList>>,
    /// The indices of those that may have changed since, if they were found
    /// without a look at every child.
    changed: Option<Vec<usize>>,
}

impl<'a> ListWalk<'a> {
    pub(super) fn new(
        element: &'a dyn ElementTrait,
        parent: Parent,
        context: &'a PaintRecordingContext,
        children: Children,
    ) -> Self {
        // An `Element` only tells apart which child leads to such a text.
        let is_common = !children.keys.is_empty()
            && element.as_any().is::<Element>()
            && context.text_area_selection.is_none()
            && context.text_area_preedit.is_none();
        Self {
            element,
            parent,
            context,
            children,
            common: is_common.then(|| context.clone().without_owner_scope()),
            last: None,
            changed: None,
        }
    }

    pub(super) fn new_list(&self) -> ChildList {
        ChildList {
            inner: self.children.inner,
            ..ChildList::default()
        }
    }

    fn is_long(&self) -> bool {
        self.children.keys.len() > LONG_LIST
    }
}

impl RecordedNode {
    /// Keeps for the next frame what became of the children.
    pub(super) fn keep_list(&mut self, walk: &ListWalk<'_>, list: ChildList) {
        self.long_list = walk.is_long().then(|| Box::new(list));
    }
}

impl Walk<'_> {
    /// Takes `last`, which is about the same children in the same order,
    /// unless something may have changed for one that did not change itself.
    pub(super) fn reuse_list(&mut self, walk: &mut ListWalk<'_>, last: Option<Box<ChildList>>) {
        let parent = &walk.parent;
        let Some(last) = last.filter(|_| walk.is_long()) else {
            return;
        };
        let (Some(common), Some(key)) = (&walk.common, parent.key) else {
            return;
        };
        let is_closed = self.recorder.subtrees.observe(self.arena, key).is_closed;
        let nodes = &self.recorder.nodes;
        let first = walk.children.keys.first();
        let first = first.and_then(|first| nodes.get(first));
        let scene = &self.recorder.scene;
        let is_in_place =
            |segment| scene.parent(OrderItem::Segment(segment)) == Some(parent.segment);
        let still_holds = is_closed
            && !parent.above.is_changed
            && parent.above.is_tracked
            && last.inner == walk.children.inner
            // What is left out is tried again, and what is in the viewport
            // changes with moves as well.
            && last.subtree == SubtreeFlags::default()
            // They all got the same one the last time, too.
            && first.is_some_and(|first| first.inputs.has_context(common))
            && last.drawn.iter().all(|(_, segment)| is_in_place(*segment));
        if still_holds {
            walk.last = Some(last);
            walk.changed = self.changed_indices(key, &walk.children.keys);
        }
    }

    /// Where those of `keys`, the children of `parent`, are that
    /// [`Self::has_changed`] holds for, if they are few.
    fn changed_indices(&mut self, parent: NodeKey, keys: &[NodeKey]) -> Option<Vec<usize>> {
        if self.touched.len() > few_of(keys.len()) {
            return None;
        }
        let subtrees = &mut self.recorder.subtrees;
        let mut changed = subtrees.changed_children(self.arena, parent, keys.len())?;
        let is_child = |key: &&NodeKey| self.arena.parent_of(**key) == Some(parent);
        changed.extend(self.touched.iter().filter(is_child));
        let nodes = &self.recorder.nodes;
        let index_of = |key: &NodeKey| {
            let index = nodes.get(key)?.index as usize;
            (keys.get(index) == Some(key)).then_some(index)
        };
        let mut indices: Vec<_> = changed.iter().map(index_of).collect::<Option<_>>()?;
        indices.sort_unstable();
        indices.dedup();
        Some(indices)
    }

    /// Walks a part of the children, after those that `list` is about.
    pub(super) fn visit_children(
        &mut self,
        walk: &ListWalk<'_>,
        part: Range<usize>,
        inside: &mut Option<OrderItem>,
        list: &mut ChildList,
    ) {
        let Some(last) = &walk.last else {
            for index in part {
                self.visit_child(walk, index, inside, list);
            }
            return;
        };
        let keys = &walk.children.keys;
        let changed = match &walk.changed {
            Some(changed) => {
                let changed = changed.iter().copied();
                changed.filter(|index| part.contains(index)).collect()
            }
            None => {
                let changed = part.clone();
                let changed = changed.filter(|index| self.has_changed(keys[*index]));
                changed.collect::<Vec<_>>()
            }
        };
        self.recorder.stats.kept_subtrees += part.len() - changed.len();
        let drawn = last.drawn.iter().copied();
        let mut drawn = drawn.filter(|(index, _)| part.contains(index)).peekable();
        let stays = |(index, segment), list: &mut ChildList, inside: &mut Option<_>| {
            list.drawn.push((index, segment));
            *inside = Some(OrderItem::Segment(segment));
        };
        for index in changed {
            while let Some(before) = drawn.next_if(|(other, _)| *other < index) {
                stays(before, list, inside);
            }
            drawn.next_if(|(other, _)| *other == index);
            self.visit_child(walk, index, inside, list);
        }
        drawn.for_each(|rest| stays(rest, list, inside));
    }

    fn visit_child(
        &mut self,
        walk: &ListWalk<'_>,
        index: usize,
        inside: &mut Option<OrderItem>,
        list: &mut ChildList,
    ) {
        let child = walk.children.keys[index];
        let own;
        let context = if let Some(common) = &walk.common {
            common
        } else {
            let element = walk.element;
            own = element
                .shadow_paint_recording_context_for_child(child, self.arena, walk.context)
                .without_owner_scope();
            &own
        };
        let before = *inside;
        // A child that is there twice draws in the first place.
        let frame = self.recorder.frame;
        let is_first = |nodes: &NodeMap<NodeKey, RecordedNode>| {
            nodes.get(&child).is_none_or(|node| node.seen != frame)
        };
        let is_placed = walk.is_long() && is_first(&self.recorder.nodes);
        let subtree = self.visit(child, &walk.parent, context, inside);
        list.subtree.add(subtree);
        if is_placed && let Some(node) = self.recorder.nodes.get_mut(&child) {
            node.index = index as u32;
        }
        if walk.is_long()
            && *inside != before
            && let Some(OrderItem::Segment(segment)) = *inside
        {
            list.drawn.push((index, segment));
        }
    }

    /// Whether something in the subtree is not as in the last frame.
    fn has_changed(&self, key: NodeKey) -> bool {
        let mutation = self.arena.subtree_mutation_revision(key);
        self.last_mutation
            .zip(mutation)
            .is_none_or(|(last, mutation)| mutation > last)
            || self.touched.contains(&key)
    }
}
