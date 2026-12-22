use crate::view::compositor::property_tree::LayoutPositionNodeId;
use crate::view::frame_graph::scene::groups::{GroupId, SnapNodeId};
use crate::view::node_arena::NodeKey;

pub(crate) type Resolved<T> = Result<T, ResolveError>;

/// Why something has no resolved value. The node named is the broken one,
/// which may be far above the one asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResolveError {
    Missing(GroupId),
    /// The node's parents lead back to it.
    Cyclic(GroupId),
    /// The node's own data is malformed, or its value is not finite.
    Invalid(GroupId),
    /// The reference and the scroll it names do not go together.
    InvalidLayoutReference(LayoutPositionNodeId),
    /// The segment is in layout coordinates but names no layout position.
    /// Holds its place in the snap chain.
    MissingFrame(Option<SnapNodeId>),
    /// The host offset is not finite, or overflows at this place in the snap
    /// chain.
    InvalidHostOffset(Option<SnapNodeId>),
}

impl ResolveError {
    /// The owner at fault, unless a segment without one is.
    pub(crate) fn owner(self) -> Option<NodeKey> {
        match self {
            Self::Missing(id) | Self::Cyclic(id) | Self::Invalid(id) => Some(id.owner()),
            Self::InvalidLayoutReference(id) => Some(id.0),
            Self::MissingFrame(snap) | Self::InvalidHostOffset(snap) => snap.map(|snap| snap.0),
        }
    }
}
