use super::groups::GroupRefs;
use super::groups::SnapNodeId;
use super::{CommandId, OrderItem, SegmentId};
use crate::view::node_arena::NodeKey;

/// One change the scene made. `after` is the item a new or moved one was put
/// after; `None` means first in its segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SceneDelta {
    InsertCommand {
        command: CommandId,
        segment: SegmentId,
        after: Option<OrderItem>,
    },
    InsertSegment {
        segment: SegmentId,
        parent: SegmentId,
        after: Option<OrderItem>,
    },
    RemoveCommand {
        command: CommandId,
    },
    /// The segment went with everything in it.
    RemoveSegment {
        segment: SegmentId,
    },
    Move {
        item: OrderItem,
        parent: SegmentId,
        after: Option<OrderItem>,
    },
    UpdateContent {
        command: CommandId,
        /// Its traits are other ones as well.
        has_new_traits: bool,
    },
    Regroup {
        segment: SegmentId,
        old: GroupRefs,
        new: GroupRefs,
    },
    /// A node of the snap chain came, went or changed.
    Snap {
        node: SnapNodeId,
    },
    /// What the owner clips its contents to came, went or changed.
    ChildClip {
        owner: NodeKey,
    },
}

/// Why the scene refused a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SceneError {
    /// The command was removed. Its slot may hold another one by now.
    StaleCommand(CommandId),
    /// The segment was removed. Its slot may hold another one by now.
    StaleSegment(SegmentId),
    /// The item to go after is not directly in the segment.
    NotInSegment { item: OrderItem, segment: SegmentId },
    /// The item would go after itself.
    AfterItself(OrderItem),
    /// The segment would go into itself or into something it holds.
    IntoItself(SegmentId),
    /// The root segment stays where it is.
    RootSegment,
}
