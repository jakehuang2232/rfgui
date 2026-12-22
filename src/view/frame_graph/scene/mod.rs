//! The scene: every render command of a viewport, in paint order, kept
//! between frames.
//!
//! Commands are the leaves of a tree of segments. Walking it depth first
//! gives the paint order; nothing else does. The commands a segment owns
//! directly share its [`GroupRefs`]. Nesting only orders: a child segment has
//! its own references and inherits none.
//!
//! The scene changes one [`SceneDelta`] at a time. A change that names a
//! removed item, or that would break the tree, is refused and leaves the
//! scene as it was.

pub(crate) mod bounds;
pub(crate) mod child_clips;
pub(crate) mod delta;
mod dependents;
pub(crate) mod groups;
pub(crate) mod isolate;
pub(crate) mod order;
pub(crate) mod planner;
pub(crate) mod resolve;
pub(crate) mod snap_chain;
pub(crate) mod targets;
pub(crate) mod view;

use slotmap::SlotMap;

use super::schedule::command::{ContentVersion, EffectSet, Permits};
use crate::ui::Rect;
use crate::view::node_arena::NodeKey;
use child_clips::{ChildClip, ChildClips};
use delta::{SceneDelta, SceneError};
use groups::{GroupRefs, SnapNodeId};
use order::{Links, SegmentNode};
use snap_chain::{SnapChain, SnapNode};

#[cfg(test)]
mod tests;

slotmap::new_key_type! {
    /// Stays the same however the command moves. Once the command is removed
    /// the id names nothing, even after its slot is used again.
    pub(crate) struct CommandId;
    /// See [`CommandId`].
    pub(crate) struct SegmentId;
}

/// Something with a place in the paint order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum OrderItem {
    Command(CommandId),
    Segment(SegmentId),
}

/// One render command. `C` is what its kind draws from.
#[derive(Clone, Debug)]
pub(crate) struct Command<C> {
    pub traits: CommandTraits,
    pub content: ContentVersion,
    pub params: C,
}

/// The part of a command's description that holds in every frame. The
/// resources it uses are declared when a target's list is built, because
/// their handles last one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CommandTraits {
    /// In the coordinates of the command's segment.
    pub bounds: Option<Rect>,
    pub permits: Permits,
    pub absorbs: EffectSet,
    pub retargetable: bool,
}

struct CommandNode<C> {
    links: Links,
    command: Command<C>,
}

pub(crate) struct Scene<C> {
    commands: SlotMap<CommandId, CommandNode<C>>,
    segments: SlotMap<SegmentId, SegmentNode>,
    root: SegmentId,
    snap_chain: SnapChain,
    child_clips: ChildClips,
    deltas: Vec<SceneDelta>,
}

impl<C> Default for Scene<C> {
    fn default() -> Self {
        let mut segments = SlotMap::with_key();
        let root = segments.insert(SegmentNode::new(None, GroupRefs::default()));
        Self {
            commands: SlotMap::with_key(),
            segments,
            root,
            snap_chain: SnapChain::default(),
            child_clips: ChildClips::default(),
            deltas: Vec::new(),
        }
    }
}

impl<C> Scene<C> {
    /// The segment holding everything else. It cannot be moved or removed.
    pub(crate) fn root(&self) -> SegmentId {
        self.root
    }

    pub(crate) fn command(&self, id: CommandId) -> Option<&Command<C>> {
        self.commands.get(id).map(|node| &node.command)
    }

    pub(crate) fn groups(&self, id: SegmentId) -> Option<GroupRefs> {
        self.segments.get(id).map(|node| node.groups)
    }

    pub(crate) fn snap_chain(&self) -> &SnapChain {
        &self.snap_chain
    }

    /// Sets or removes one node of the snap chain.
    pub(crate) fn set_snap_node(&mut self, id: SnapNodeId, node: Option<SnapNode>) {
        let old = match node {
            Some(node) => self.snap_chain.insert(id, node),
            None => self.snap_chain.remove(id),
        };
        if old != node {
            self.deltas.push(SceneDelta::Snap { node: id });
        }
    }

    pub(crate) fn child_clips(&self) -> &ChildClips {
        &self.child_clips
    }

    /// Sets or removes what `owner` clips its contents to.
    pub(crate) fn set_child_clip(&mut self, owner: NodeKey, clip: Option<ChildClip>) {
        if self.child_clips.set(owner, clip) != clip {
            self.deltas.push(SceneDelta::ChildClip { owner });
        }
    }

    /// The root included.
    pub(crate) fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// The changes made since the last call, in order.
    pub(crate) fn take_deltas(&mut self) -> Vec<SceneDelta> {
        std::mem::take(&mut self.deltas)
    }

    /// Adds a command right after `after`, or first in its segment.
    pub(crate) fn insert_command(
        &mut self,
        segment: SegmentId,
        after: Option<OrderItem>,
        command: Command<C>,
    ) -> Result<CommandId, SceneError> {
        self.check_place(segment, after)?;
        let links = Links::under(segment);
        let id = self.commands.insert(CommandNode { links, command });
        self.link(OrderItem::Command(id), segment, after);
        self.deltas.push(SceneDelta::InsertCommand {
            command: id,
            segment,
            after,
        });
        Ok(id)
    }

    /// Adds an empty segment right after `after`, or first in its parent.
    pub(crate) fn insert_segment(
        &mut self,
        parent: SegmentId,
        after: Option<OrderItem>,
        groups: GroupRefs,
    ) -> Result<SegmentId, SceneError> {
        self.check_place(parent, after)?;
        let id = self.segments.insert(SegmentNode::new(Some(parent), groups));
        self.link(OrderItem::Segment(id), parent, after);
        self.deltas.push(SceneDelta::InsertSegment {
            segment: id,
            parent,
            after,
        });
        Ok(id)
    }

    pub(crate) fn remove_command(&mut self, id: CommandId) -> Result<(), SceneError> {
        self.check_live(OrderItem::Command(id))?;
        self.unlink(OrderItem::Command(id));
        self.commands.remove(id);
        self.deltas.push(SceneDelta::RemoveCommand { command: id });
        Ok(())
    }

    /// Removes the segment and everything in it.
    pub(crate) fn remove_segment(&mut self, id: SegmentId) -> Result<(), SceneError> {
        self.check_live(OrderItem::Segment(id))?;
        if id == self.root {
            return Err(SceneError::RootSegment);
        }
        self.unlink(OrderItem::Segment(id));
        self.free_segment(id);
        self.deltas.push(SceneDelta::RemoveSegment { segment: id });
        Ok(())
    }

    /// Puts an item, with everything in it, right after `after`, or first in
    /// `parent`. Moving a segment looks at every ancestor of `parent`.
    pub(crate) fn move_item(
        &mut self,
        item: OrderItem,
        parent: SegmentId,
        after: Option<OrderItem>,
    ) -> Result<(), SceneError> {
        self.check_live(item)?;
        self.check_place(parent, after)?;
        if after == Some(item) {
            return Err(SceneError::AfterItself(item));
        }
        if let OrderItem::Segment(segment) = item {
            if segment == self.root {
                return Err(SceneError::RootSegment);
            }
            if self.is_within(parent, segment) {
                return Err(SceneError::IntoItself(segment));
            }
        }
        self.unlink(item);
        self.link(item, parent, after);
        self.deltas.push(SceneDelta::Move {
            item,
            parent,
            after,
        });
        Ok(())
    }

    pub(crate) fn update_content(
        &mut self,
        id: CommandId,
        command: Command<C>,
    ) -> Result<(), SceneError> {
        let node = self.commands.get_mut(id);
        let node = node.ok_or(SceneError::StaleCommand(id))?;
        self.deltas.push(SceneDelta::UpdateContent {
            command: id,
            has_new_traits: node.command.traits != command.traits,
        });
        node.command = command;
        Ok(())
    }

    pub(crate) fn regroup(&mut self, id: SegmentId, new: GroupRefs) -> Result<(), SceneError> {
        let node = self.segments.get_mut(id);
        let node = node.ok_or(SceneError::StaleSegment(id))?;
        let old = std::mem::replace(&mut node.groups, new);
        self.deltas.push(SceneDelta::Regroup {
            segment: id,
            old,
            new,
        });
        Ok(())
    }

    fn check_live(&self, item: OrderItem) -> Result<(), SceneError> {
        match item {
            OrderItem::Command(id) if !self.commands.contains_key(id) => {
                Err(SceneError::StaleCommand(id))
            }
            OrderItem::Segment(id) if !self.segments.contains_key(id) => {
                Err(SceneError::StaleSegment(id))
            }
            _ => Ok(()),
        }
    }

    /// Whether something can go right after `after` in `parent`.
    fn check_place(&self, parent: SegmentId, after: Option<OrderItem>) -> Result<(), SceneError> {
        self.check_live(OrderItem::Segment(parent))?;
        let Some(after) = after else {
            return Ok(());
        };
        self.check_live(after)?;
        if self.parent(after) != Some(parent) {
            return Err(SceneError::NotInSegment {
                item: after,
                segment: parent,
            });
        }
        Ok(())
    }
}
