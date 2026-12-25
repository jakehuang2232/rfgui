//! Operations on one committed node, asked for by a [`NodeRef`] or an
//! [`EventTarget`](crate::ui::EventTarget) and carried out by the viewport.
use super::{NodeId, NodeRef, ScrollIntoViewOptions};

#[derive(Clone, Debug)]
pub(crate) enum CommandTarget {
    Ref(NodeRef),
    Id(NodeId),
}

/// Names a node for [`EventMeta::node`](crate::ui::EventMeta::node). Made from
/// a `&NodeRef` or a [`NodeId`].
#[derive(Clone, Debug)]
pub struct NodeHandle(pub(crate) CommandTarget);

impl From<&NodeRef> for NodeHandle {
    fn from(node_ref: &NodeRef) -> Self {
        Self(CommandTarget::Ref(node_ref.clone()))
    }
}

impl From<NodeId> for NodeHandle {
    fn from(id: NodeId) -> Self {
        Self(CommandTarget::Id(id))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NodeAction {
    Focus,
    Blur,
    CaptureKeyboard,
    ReleaseKeyboard,
    ScrollTo { x: f32, y: f32 },
    ScrollBy { dx: f32, dy: f32 },
    ScrollIntoView(ScrollIntoViewOptions),
    SelectAll,
    SelectRange {
        start: usize,
        end: usize,
    },
    /// Carried out with the requests of undo managers.
    Undo(crate::ui::UndoDirection),
}

impl NodeAction {
    /// Scrolling waits for the layout of the next frame, so it sees what the
    /// same handler changed.
    pub(crate) fn needs_layout(self) -> bool {
        matches!(
            self,
            Self::ScrollTo { .. } | Self::ScrollBy { .. } | Self::ScrollIntoView(_)
        )
    }

    pub(crate) fn moves_focus(self) -> bool {
        matches!(self, Self::Focus | Self::Blur)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct NodeCommand {
    pub(crate) target: CommandTarget,
    pub(crate) action: NodeAction,
}

/// The operations a `NodeRef` and an `EventTarget` share. Both provide
/// `fn send(&self, action: NodeAction)`.
macro_rules! node_operations {
    () => {
        /// Moves the keyboard focus here. Ignored when the node cannot take
        /// focus. Of several focus changes in one event, the last one counts.
        pub fn focus(&self) {
            self.send($crate::ui::node_command::NodeAction::Focus);
        }

        /// Gives up the keyboard focus. Does nothing when another node has it.
        pub fn blur(&self) {
            self.send($crate::ui::node_command::NodeAction::Blur);
        }

        /// Sends every key here, while the focus stays where it is. An open
        /// menu does this. It ends with [`Self::release_keyboard`], and when
        /// the node goes away or the window loses the focus.
        pub fn capture_keyboard(&self) {
            self.send($crate::ui::node_command::NodeAction::CaptureKeyboard);
        }

        /// Ends [`Self::capture_keyboard`]. Does nothing when another node
        /// gets the keys.
        pub fn release_keyboard(&self) {
            self.send($crate::ui::node_command::NodeAction::ReleaseKeyboard);
        }

        /// Scrolls the content of this node to an offset from its top left,
        /// in logical pixels. The offset is kept inside the content, so
        /// `f32::INFINITY` scrolls to the end.
        ///
        /// Scrolling happens after the next layout. Content added by the same
        /// handler is already there.
        pub fn scroll_to(&self, x: f32, y: f32) {
            self.send($crate::ui::node_command::NodeAction::ScrollTo { x, y });
        }

        /// Scrolls the content of this node by a distance, like
        /// [`Self::scroll_to`].
        pub fn scroll_by(&self, dx: f32, dy: f32) {
            self.send($crate::ui::node_command::NodeAction::ScrollBy { dx, dy });
        }

        /// Scrolls the containers around this node until it is in view, after
        /// the next layout.
        pub fn scroll_into_view(&self, options: $crate::ui::ScrollIntoViewOptions) {
            self.send($crate::ui::node_command::NodeAction::ScrollIntoView(
                options,
            ));
        }

        /// Selects all the text of a `TextArea`. Other nodes ignore it.
        pub fn select_all(&self) {
            self.send($crate::ui::node_command::NodeAction::SelectAll);
        }

        /// Selects the text of a `TextArea` between two character positions
        /// and puts the caret at `end`. Other nodes ignore it.
        pub fn select_range(&self, start: usize, end: usize) {
            self.send($crate::ui::node_command::NodeAction::SelectRange { start, end });
        }

        /// Undoes the last step, when the event ends, as the undo keys would
        /// with the focus here: in the nearest
        /// [`UndoManager`]($crate::ui::UndoManager), or without one in the
        /// changes of this node alone.
        pub fn undo(&self) {
            self.send($crate::ui::node_command::NodeAction::Undo(
                $crate::ui::UndoDirection::Undo,
            ));
        }

        /// Makes the step undone last again, like [`Self::undo`].
        pub fn redo(&self) {
            self.send($crate::ui::node_command::NodeAction::Undo(
                $crate::ui::UndoDirection::Redo,
            ));
        }
    };
}
pub(crate) use node_operations;
