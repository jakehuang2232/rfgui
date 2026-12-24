//! A handle that names the node a host element was committed to.

use crate::ui::{FromPropValue, IntoPropValue, PropValue, SharedPropValue};
use crate::view::NodeKey;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

/// Points at the node of the host element that carries it as `node_ref`.
///
/// Components use [`use_node_ref`](crate::ui::use_node_ref). An App can
/// store [`NodeRef::new()`] in a field before its first build. Pass it to
/// `<Element>`, `<Text>`, `<TextArea>`, `<Image>` or `<Svg>`:
///
/// ```ignore
/// let scene = use_node_ref();
/// rsx! { <Element node_ref={scene.clone()}>...</Element> }
/// ```
///
/// A handler, timer or mount callback can also act on the node, for example
/// `scene.focus()` or `scene.scroll_to(0., 0.)`. A focus or selection change
/// is carried out when the event ends, and scrolling after the next layout. A
/// ref that is not bound yet gets until the end of the next frame, so a
/// handler can show an element and focus it. After that the call is ignored.
///
/// A ref does not hold the state of its node. A handler reads that through
/// [`EventMeta::node`](crate::ui::EventMeta::node).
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
    // Retain only the arena identity token, never the arena or viewport.
    binding: RefCell<Option<(Arc<()>, NodeKey)>>,
    conflict_reported: Cell<bool>,
}

impl Default for NodeRef {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeRef {
    /// Create an unbound handle for an owner outside the component hook stack.
    /// Keep the same handle across builds. Only a committed host can bind it.
    pub fn new() -> Self {
        Self {
            inner: Rc::new(NodeRefInner {
                binding: RefCell::new(None),
                conflict_reported: Cell::new(false),
            }),
        }
    }

    crate::ui::node_command::node_operations!();

    fn send(&self, action: crate::ui::NodeAction) {
        crate::ui::push_node_command(crate::ui::NodeCommand {
            target: crate::ui::CommandTarget::Ref(self.clone()),
            action,
        });
    }

    pub(crate) fn key_in(&self, owner: &Arc<()>) -> Option<NodeKey> {
        let binding = self.inner.binding.borrow();
        let (arena, key) = binding.as_ref()?;
        Arc::ptr_eq(arena, owner).then_some(*key)
    }

    pub(crate) fn set_key_in(&self, owner: &Arc<()>, key: Option<NodeKey>) {
        *self.inner.binding.borrow_mut() = key.map(|key| (owner.clone(), key));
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
            .field(
                "key",
                &self.inner.binding.borrow().as_ref().map(|(_, key)| key),
            )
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
