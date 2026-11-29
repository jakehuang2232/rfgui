//! A handle that names the node a host element was committed to.

use crate::ui::{FromPropValue, IntoPropValue, PropValue, SharedPropValue};
use crate::view::NodeKey;
use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

/// Points at the node of the host element that carries it as `node_ref`.
///
/// Create one with [`use_node_ref`](crate::ui::use_node_ref) and pass it to
/// `<Element>`, `<Text>`, `<TextArea>`, `<Image>` or `<Svg>`:
///
/// ```ignore
/// let scene = use_node_ref();
/// rsx! { <Element node_ref={scene.clone()}>...</Element> }
/// ```
///
/// Clones share one handle and compare equal; separate handles never do.
/// Binding happens when the element commits and does not trigger a render.
///
/// The node a ref names can change: the same element may be committed to a
/// new node (for example after a full rebuild). Read the ref each time it is
/// used and do not keep the node it named. A ref names a node of the viewport
/// that committed it; it means nothing to another viewport.
///
/// One ref belongs on one element. When several elements carry it, the one
/// committed last wins and debug builds print a warning once.
#[derive(Clone)]
pub struct NodeRef {
    inner: Rc<NodeRefInner>,
}

struct NodeRefInner {
    key: Cell<Option<NodeKey>>,
    conflict_reported: Cell<bool>,
}

impl NodeRef {
    pub(crate) fn new() -> Self {
        Self {
            inner: Rc::new(NodeRefInner {
                key: Cell::new(None),
                conflict_reported: Cell::new(false),
            }),
        }
    }

    /// The node this ref was last bound to. It may no longer be live; resolve
    /// it against the arena before use.
    pub(crate) fn key(&self) -> Option<NodeKey> {
        self.inner.key.get()
    }

    pub(crate) fn set_key(&self, key: Option<NodeKey>) {
        self.inner.key.set(key);
    }

    /// Returns true the first time it is called for this handle.
    pub(crate) fn take_conflict_report(&self) -> bool {
        !self.inner.conflict_reported.replace(true)
    }
}

impl PartialEq for NodeRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for NodeRef {}

impl fmt::Debug for NodeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeRef")
            .field("ptr", &Rc::as_ptr(&self.inner))
            .field("key", &self.key())
            .finish()
    }
}

impl IntoPropValue for NodeRef {
    fn into_prop_value(self) -> PropValue {
        PropValue::Shared(SharedPropValue::new(self.inner))
    }
}

impl FromPropValue for NodeRef {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::Shared(shared) => Rc::downcast::<NodeRefInner>(shared.into_inner())
                .map(|inner| Self { inner })
                .map_err(|_| "expected NodeRef value".to_string()),
            _ => Err("expected NodeRef value".to_string()),
        }
    }
}
