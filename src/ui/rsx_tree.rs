#![allow(missing_docs)]

//! Core RSX node and prop data structures.

use crate::style::FontSize;
use crate::ui::{
    Binding, BlurHandlerProp, ClickHandlerProp, ContextMenuHandlerProp, CopyHandlerProp,
    CutHandlerProp, DragEndHandlerProp, DragLeaveHandlerProp, DragOverHandlerProp,
    DragStartHandlerProp, DropHandlerProp, FocusHandlerProp, ImeCommitHandlerProp,
    ImeDisabledHandlerProp, ImeEnabledHandlerProp, KeyDownHandlerProp, KeyUpHandlerProp,
    PasteHandlerProp, PointerDownHandlerProp, PointerEnterHandlerProp, PointerLeaveHandlerProp,
    PointerMoveHandlerProp, PointerUpHandlerProp, TextAreaFocusHandlerProp,
    TextAreaRenderHandlerProp, TextChangeHandlerProp, WheelHandlerProp,
};
use std::any::{Any, TypeId};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlobalKey {
    id: u64,
}

impl GlobalKey {
    pub fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub fn from<T: Hash>(value: T) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        value.hash(&mut hasher);
        Self {
            id: hasher.finish(),
        }
    }

    pub fn id(self) -> u64 {
        self.id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RsxKey {
    Local(u64),
    Global(GlobalKey),
}

/// What the reconciler matches a node by. Where `rsx!` had the node is for the
/// state of components only, so it has no part in comparisons.
#[derive(Clone, Copy, Debug)]
pub struct RsxNodeIdentity {
    pub invocation_type: &'static str,
    pub key: Option<RsxKey>,
    source_place: u64,
}

impl PartialEq for RsxNodeIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.invocation_type == other.invocation_type && self.key == other.key
    }
}

impl Eq for RsxNodeIdentity {}

impl Hash for RsxNodeIdentity {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.invocation_type.hash(state);
        self.key.hash(state);
    }
}

impl RsxNodeIdentity {
    pub fn new(invocation_type: &'static str, key: Option<RsxKey>) -> Self {
        Self {
            invocation_type,
            key,
            source_place: 0,
        }
    }

    pub(crate) fn source_place(&self) -> u64 {
        self.source_place
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RsxNode {
    Element(Rc<RsxElementNode>),
    Text(Rc<RsxTextNode>),
    Fragment(Rc<RsxFragmentNode>),
    /// React parity P1: deferred user-component description.
    ///
    /// No producer emits this variant in P1 — it is plumbing for P2 where
    /// `rsx-macro` starts emitting `Component` nodes for user components
    /// and an `unwrap_components` walker invokes `vtable.render` top-down
    /// before the reconciler sees the tree. Match sites across the crate
    /// treat this variant as unreachable (panic) since it should never
    /// survive past `unwrap_components` in normal flow.
    Component(Rc<crate::ui::ComponentNodeInner>),
    /// Walker-ancestry context provider node. Emitted by
    /// [`crate::ui::provide_context_node`]. The walker pushes
    /// `(type_id, value)` onto `CONTEXT_STACK` before recursing into
    /// `child`, pops after, and returns the walked child transparently
    /// — Provider never survives past `unwrap_components`. Match sites
    /// outside the walker treat this variant as unreachable.
    Provider(Rc<RsxProviderNode>),
    /// Walker-ancestry error boundary. Emitted by
    /// [`crate::ui::catch_render_node`]. The walker renders `child`, and
    /// when a render under it panics, discards that attempt and renders what
    /// `on_error` returns in its place. Never survives past
    /// `unwrap_components`.
    ErrorBoundary(Rc<RsxErrorBoundaryNode>),
}

impl RsxNode {
    /// Fast pointer-equality check between two nodes.
    ///
    /// Returns `true` only when both variants hold an [`Rc`] to the exact same
    /// allocation. Used by the reconciler as a bailout fast-path: if the caller
    /// can guarantee a subtree has not been rebuilt, the whole subtree diff can
    /// be skipped.
    pub fn ptr_eq(a: &RsxNode, b: &RsxNode) -> bool {
        match (a, b) {
            (RsxNode::Element(x), RsxNode::Element(y)) => Rc::ptr_eq(x, y),
            (RsxNode::Text(x), RsxNode::Text(y)) => Rc::ptr_eq(x, y),
            (RsxNode::Fragment(x), RsxNode::Fragment(y)) => Rc::ptr_eq(x, y),
            (RsxNode::Component(x), RsxNode::Component(y)) => Rc::ptr_eq(x, y),
            (RsxNode::Provider(x), RsxNode::Provider(y)) => Rc::ptr_eq(x, y),
            (RsxNode::ErrorBoundary(x), RsxNode::ErrorBoundary(y)) => Rc::ptr_eq(x, y),
            _ => false,
        }
    }
}

/// Walker-ancestry context provider. Carries a type-erased value that the
/// walker pushes onto `CONTEXT_STACK` for the duration of its `child`
/// subtree walk. See [`RsxNode::Provider`].
pub struct RsxProviderNode {
    pub identity: RsxNodeIdentity,
    pub type_id: TypeId,
    /// Type-erased provider value. `Rc<dyn Any>` so cloning the node is
    /// cheap and the walker can clone-push the same allocation onto
    /// `CONTEXT_STACK`.
    pub value: Rc<dyn Any>,
    /// Set for a [`Scope`](crate::ui::Scope), whose value goes to the elements
    /// of `child` instead of the components. Tells whether two values differ.
    pub(crate) scope_eq: Option<SharedPropValueEq>,
    pub child: RsxNode,
}

impl Clone for RsxProviderNode {
    fn clone(&self) -> Self {
        Self {
            identity: self.identity,
            type_id: self.type_id,
            value: Rc::clone(&self.value),
            scope_eq: self.scope_eq,
            child: self.child.clone(),
        }
    }
}

/// Walker-ancestry error boundary: what `on_error` returns takes the place
/// of `child` when rendering `child` panics. See [`RsxNode::ErrorBoundary`].
#[derive(Clone)]
pub struct RsxErrorBoundaryNode {
    pub identity: RsxNodeIdentity,
    pub child: RsxNode,
    pub on_error: Rc<dyn Fn(&crate::ui::RenderError) -> RsxNode>,
}

impl fmt::Debug for RsxErrorBoundaryNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RsxErrorBoundaryNode")
            .field("child", &self.child)
            .field("on_error_ptr", &Rc::as_ptr(&self.on_error).cast::<()>())
            .finish()
    }
}

impl PartialEq for RsxErrorBoundaryNode {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.on_error, &other.on_error) && self.child == other.child
    }
}

impl fmt::Debug for RsxProviderNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RsxProviderNode")
            .field("type_id", &self.type_id)
            .field("value_ptr", &Rc::as_ptr(&self.value))
            .field("child", &self.child)
            .finish()
    }
}

impl PartialEq for RsxProviderNode {
    fn eq(&self, other: &Self) -> bool {
        self.type_id == other.type_id
            && Rc::ptr_eq(&self.value, &other.value)
            && self.child == other.child
    }
}

/// Phase 6b host-builder pointer. Returns the view-layer's
/// `ElementDescriptor` (children + side-slots) wrapped in `Box<dyn Any>`.
/// The third argument is a `&dyn Any` that the view layer downcasts to
/// its own `BuildCtx` (carries inherited text style + global path).
///
/// Engine-core (this module) cannot name `ElementDescriptor` /
/// `StyleCascadeContext`, so both the return type and the context are
/// type-erased through `Any`.
pub type ErasedHostBuilder = fn(&RsxElementNode, &[u64], &dyn Any) -> Result<Box<dyn Any>, String>;

#[derive(Clone, Copy, Debug)]
pub struct RsxTagDescriptor {
    pub type_id: TypeId,
    pub type_name: &'static str,
    /// Phase 6b host-builder pointer. `Some` when the tag knows how to
    /// build its own [`crate::view::ElementDescriptor`] (children + side
    /// slots) — built-in host tags and downstream custom hosts that
    /// implement `view::HostBuilder`.
    pub host_builder: Option<ErasedHostBuilder>,
}

// Compare/hash by `type_id` only — `type_name` is derived from the type
// and the fn pointer is unpredictable for equality.
impl PartialEq for RsxTagDescriptor {
    fn eq(&self, other: &Self) -> bool {
        self.type_id == other.type_id
    }
}
impl Eq for RsxTagDescriptor {}
impl Hash for RsxTagDescriptor {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.type_id.hash(state);
    }
}

impl RsxTagDescriptor {
    /// Bare descriptor — `host_builder` is always `None`. Use when the
    /// caller only needs a type-id stamp (synthetic descriptors in
    /// tests, component-stamping where the wrapped type isn't a host
    /// tag).
    pub fn of<T: 'static>() -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
            host_builder: None,
        }
    }

    /// Descriptor for an [`crate::ui::RsxTag`]-implementing type. Reads
    /// `T::HOST_BUILDER` so the renderer can dispatch host-element
    /// construction without consulting a runtime registry.
    pub fn for_tag<T: crate::ui::RsxTag>() -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
            host_builder: T::HOST_BUILDER,
        }
    }
}

/// The props of an element node, in the order they were set. Most elements
/// have one, which the node holds itself.
pub type RsxElementProps = smallvec::SmallVec<[(&'static str, PropValue); 1]>;

#[derive(Clone, Debug, PartialEq)]
pub struct RsxElementNode {
    pub identity: RsxNodeIdentity,
    pub tag: &'static str,
    pub tag_descriptor: Option<RsxTagDescriptor>,
    pub props: RsxElementProps,
    pub children: Vec<RsxNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RsxTextNode {
    pub identity: RsxNodeIdentity,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RsxFragmentNode {
    pub identity: RsxNodeIdentity,
    pub children: Vec<RsxNode>,
}

/// Value comparison for a [`SharedPropValue`] payload.
pub type SharedPropValueEq = fn(&dyn Any, &dyn Any) -> bool;

#[derive(Clone)]
pub struct SharedPropValue {
    value: Rc<dyn Any>,
    value_eq: Option<SharedPropValueEq>,
}

impl SharedPropValue {
    /// Compared by allocation identity: a fresh `Rc` is a changed prop.
    pub fn new(value: Rc<dyn Any>) -> Self {
        Self {
            value,
            value_eq: None,
        }
    }

    /// Compared by `value_eq` when allocations differ. Payloads that are
    /// rebuilt on every render (style objects) then reconcile as unchanged
    /// when their value is unchanged. `value_eq` must return false when
    /// either side is not its payload type.
    pub fn with_value_eq(value: Rc<dyn Any>, value_eq: SharedPropValueEq) -> Self {
        Self {
            value,
            value_eq: Some(value_eq),
        }
    }

    pub fn value(&self) -> Rc<dyn Any> {
        self.value.clone()
    }

    /// Move out the inner `Rc` without bumping the refcount.
    pub fn into_inner(self) -> Rc<dyn Any> {
        self.value
    }
}

impl fmt::Debug for SharedPropValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedPropValue")
            .field("ptr", &Rc::as_ptr(&self.value))
            .finish()
    }
}

impl PartialEq for SharedPropValue {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.value, &other.value)
            || match (self.value_eq, other.value_eq) {
                (Some(value_eq), Some(_)) => value_eq(&*self.value, &*other.value),
                _ => false,
            }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RsxProps {
    entries: Vec<(&'static str, PropValue)>,
}

impl RsxProps {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, key: &'static str, value: PropValue) {
        self.entries.push((key, value));
    }

    pub fn into_entries(self) -> Vec<(&'static str, PropValue)> {
        self.entries
    }

    pub fn remove_raw(&mut self, key: &str) -> Option<PropValue> {
        let index = self.entries.iter().position(|(k, _)| *k == key)?;
        let (_, value) = self.entries.swap_remove(index);
        Some(value)
    }

    pub fn remove_t<T: FromPropValue>(&mut self, key: &str) -> Result<Option<T>, String> {
        match self.remove_raw(key) {
            Some(value) => Ok(Some(T::from_prop_value(value)?)),
            None => Ok(None),
        }
    }

    pub fn remove_string(&mut self, key: &str) -> Result<Option<String>, String> {
        if let Some(index) = self.entries.iter().position(|(k, _)| *k == key) {
            let (_, value) = self.entries.swap_remove(index);
            return match value {
                PropValue::String(v) => Ok(Some(v)),
                _ => Err(format!("prop `{key}` expects string value")),
            };
        }
        Ok(None)
    }

    pub fn remove_f64(&mut self, key: &str) -> Result<Option<f64>, String> {
        if let Some(index) = self.entries.iter().position(|(k, _)| *k == key) {
            let (_, value) = self.entries.swap_remove(index);
            return match value {
                PropValue::I64(v) => Ok(Some(v as f64)),
                PropValue::F64(v) => Ok(Some(v)),
                _ => Err(format!("prop `{key}` expects numeric value")),
            };
        }
        Ok(None)
    }

    pub fn remove_bool(&mut self, key: &str) -> Result<Option<bool>, String> {
        if let Some(index) = self.entries.iter().position(|(k, _)| *k == key) {
            let (_, value) = self.entries.swap_remove(index);
            return match value {
                PropValue::Bool(v) => Ok(Some(v)),
                _ => Err(format!("prop `{key}` expects bool value")),
            };
        }
        Ok(None)
    }

    pub fn reject_remaining(&self, owner: &str) -> Result<(), String> {
        if let Some((key, _)) = self.entries.first() {
            return Err(format!("unknown prop `{key}` on <{owner}>"));
        }
        Ok(())
    }
}

impl RsxNode {
    pub fn element(tag: &'static str) -> Self {
        Self::Element(Rc::new(RsxElementNode {
            identity: RsxNodeIdentity::new(tag, None),
            tag,
            tag_descriptor: None,
            props: RsxElementProps::new(),
            children: Vec::new(),
        }))
    }

    pub fn tagged(tag: &'static str, descriptor: RsxTagDescriptor) -> Self {
        Self::Element(Rc::new(RsxElementNode {
            identity: RsxNodeIdentity::new(descriptor.type_name, None),
            tag,
            tag_descriptor: Some(descriptor),
            props: RsxElementProps::new(),
            children: Vec::new(),
        }))
    }

    pub fn text(content: impl Into<String>) -> Self {
        Self::Text(Rc::new(RsxTextNode {
            identity: RsxNodeIdentity::new("Text", None),
            content: content.into(),
        }))
    }

    pub fn fragment(children: Vec<RsxNode>) -> Self {
        Self::Fragment(Rc::new(RsxFragmentNode {
            identity: RsxNodeIdentity::new("Fragment", None),
            children,
        }))
    }

    pub fn identity(&self) -> &RsxNodeIdentity {
        match self {
            Self::Element(node) => &node.identity,
            Self::Text(node) => &node.identity,
            Self::Fragment(node) => &node.identity,
            Self::Component(node) => &node.identity,
            Self::Provider(node) => &node.identity,
            Self::ErrorBoundary(node) => &node.identity,
        }
    }

    pub fn set_identity(&mut self, identity: RsxNodeIdentity) {
        match self {
            Self::Element(node) => Rc::make_mut(node).identity = identity,
            Self::Text(node) => Rc::make_mut(node).identity = identity,
            Self::Fragment(node) => Rc::make_mut(node).identity = identity,
            Self::Component(node) => Rc::make_mut(node).identity = identity,
            Self::Provider(node) => Rc::make_mut(node).identity = identity,
            Self::ErrorBoundary(node) => Rc::make_mut(node).identity = identity,
        }
    }

    pub fn with_identity(mut self, identity: RsxNodeIdentity) -> Self {
        self.set_identity(identity);
        self
    }

    /// Notes that `rsx!` has this node as the child number `index`.
    #[doc(hidden)]
    pub fn __at(mut self, index: usize) -> Self {
        // No component is in a text.
        if !matches!(self, Self::Text(_)) {
            let mut identity = *self.identity();
            identity.source_place = super::place::source_place(index, identity.source_place);
            self.set_identity(identity);
        }
        self
    }

    pub fn with_invocation_type(mut self, invocation_type: &'static str) -> Self {
        let mut identity = *self.identity();
        identity.invocation_type = invocation_type;
        self.set_identity(identity);
        self
    }

    pub fn with_key(mut self, key: impl Into<RsxKey>) -> Self {
        let mut identity = *self.identity();
        identity.key = Some(key.into());
        self.set_identity(identity);
        self
    }

    pub fn with_prop(mut self, key: &'static str, value: impl Into<PropValue>) -> Self {
        if let Self::Element(node) = &mut self {
            Rc::make_mut(node).props.push((key, value.into()));
        }
        self
    }

    /// Gives a new element node its children.
    pub(crate) fn with_children(mut self, children: Vec<RsxNode>) -> Self {
        if let Self::Element(node) = &mut self {
            Rc::make_mut(node).children = children;
        }
        self
    }

    pub fn with_child(mut self, child: impl IntoRsxNode) -> Self {
        if let Self::Element(node) = &mut self {
            Rc::make_mut(node).children.push(child.into_rsx_node());
        }
        self
    }

    /// Whether anything in here still has to render before it is host tags.
    pub(crate) fn is_deferred(&self) -> bool {
        match self {
            Self::Text(_) => false,
            Self::Element(node) => {
                node.children.iter().any(Self::is_deferred)
                    || node.props.iter().any(
                        |(_, value)| matches!(value, PropValue::Node(node) if node.is_deferred()),
                    )
            }
            Self::Fragment(node) => node.children.iter().any(Self::is_deferred),
            Self::Component(_) | Self::Provider(_) | Self::ErrorBoundary(_) => true,
        }
    }

    pub fn children(&self) -> Option<&[RsxNode]> {
        match self {
            Self::Element(node) => Some(&node.children),
            Self::Fragment(node) => Some(&node.children),
            Self::Component(node) => Some(&node.children),
            Self::Text(_) | Self::Provider(_) | Self::ErrorBoundary(_) => None,
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<RsxNode>> {
        match self {
            Self::Element(node) => Some(&mut Rc::make_mut(node).children),
            Self::Fragment(node) => Some(&mut Rc::make_mut(node).children),
            Self::Component(node) => Some(&mut Rc::make_mut(node).children),
            Self::Text(_) | Self::Provider(_) | Self::ErrorBoundary(_) => None,
        }
    }

    pub fn tag_descriptor(&self) -> Option<RsxTagDescriptor> {
        match self {
            Self::Element(node) => node.tag_descriptor,
            Self::Text(_)
            | Self::Fragment(_)
            | Self::Component(_)
            | Self::Provider(_)
            | Self::ErrorBoundary(_) => None,
        }
    }
}

pub trait IntoRsxNode {
    fn into_rsx_node(self) -> RsxNode;
}

impl IntoRsxNode for RsxNode {
    fn into_rsx_node(self) -> RsxNode {
        self
    }
}

impl IntoRsxNode for &str {
    fn into_rsx_node(self) -> RsxNode {
        RsxNode::text(self)
    }
}

impl IntoRsxNode for String {
    fn into_rsx_node(self) -> RsxNode {
        RsxNode::text(self)
    }
}

impl IntoRsxNode for Vec<RsxNode> {
    fn into_rsx_node(self) -> RsxNode {
        RsxNode::fragment(self)
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PropValue {
    Bool(bool),
    I64(i64),
    F64(f64),
    FontSize(FontSize),
    String(String),
    OnPointerDown(PointerDownHandlerProp),
    OnPointerUp(PointerUpHandlerProp),
    OnPointerMove(PointerMoveHandlerProp),
    OnPointerEnter(PointerEnterHandlerProp),
    OnPointerLeave(PointerLeaveHandlerProp),
    OnClick(ClickHandlerProp),
    OnContextMenu(ContextMenuHandlerProp),
    OnWheel(WheelHandlerProp),
    OnKeyDown(KeyDownHandlerProp),
    OnKeyUp(KeyUpHandlerProp),
    OnFocus(FocusHandlerProp),
    OnBlur(BlurHandlerProp),
    OnImeCommit(ImeCommitHandlerProp),
    OnImeEnabled(ImeEnabledHandlerProp),
    OnImeDisabled(ImeDisabledHandlerProp),
    OnDragStart(DragStartHandlerProp),
    OnDragOver(DragOverHandlerProp),
    OnDragLeave(DragLeaveHandlerProp),
    OnDrop(DropHandlerProp),
    OnDragEnd(DragEndHandlerProp),
    OnCopy(CopyHandlerProp),
    OnCut(CutHandlerProp),
    OnPaste(PasteHandlerProp),
    OnTextAreaFocus(TextAreaFocusHandlerProp),
    OnChange(TextChangeHandlerProp),
    OnTextAreaRender(TextAreaRenderHandlerProp),
    Shared(SharedPropValue),
    /// The `style` of a built-in host tag.
    Style(HostStyleProp),
    /// A subtree the element shows in a place of its own, such as the
    /// `loading` of an `<Image>`. The components in it render like those among
    /// the children.
    Node(RsxNode),
}

/// A host tag's `style` prop: the style its host applies, lowered when the
/// prop is built. The schema is not kept: the RSX tree holds every host
/// prop, and a schema has a slot for every style field. Equal styles of one
/// schema are an unchanged prop.
#[derive(Clone, Debug)]
pub struct HostStyleProp {
    pub(crate) schema: TypeId,
    /// Shared with the host, which keeps it as long.
    pub(crate) lowered: Rc<crate::style::Style>,
}

impl PartialEq for HostStyleProp {
    fn eq(&self, other: &Self) -> bool {
        self.schema == other.schema
            && (Rc::ptr_eq(&self.lowered, &other.lowered) || self.lowered == other.lowered)
    }
}

pub trait IntoPropValue {
    fn into_prop_value(self) -> PropValue;
}

pub trait FromPropValue: Sized {
    fn from_prop_value(value: PropValue) -> Result<Self, String>;
}

impl From<bool> for PropValue {
    fn from(value: bool) -> Self {
        PropValue::Bool(value)
    }
}

impl From<i32> for PropValue {
    fn from(value: i32) -> Self {
        PropValue::I64(value as i64)
    }
}

impl From<i64> for PropValue {
    fn from(value: i64) -> Self {
        PropValue::I64(value)
    }
}

impl From<u32> for PropValue {
    fn from(value: u32) -> Self {
        PropValue::I64(value as i64)
    }
}

impl From<f32> for PropValue {
    fn from(value: f32) -> Self {
        PropValue::F64(value as f64)
    }
}

impl From<f64> for PropValue {
    fn from(value: f64) -> Self {
        PropValue::F64(value)
    }
}

impl From<FontSize> for PropValue {
    fn from(value: FontSize) -> Self {
        PropValue::FontSize(value)
    }
}

impl From<&str> for PropValue {
    fn from(value: &str) -> Self {
        PropValue::String(value.to_string())
    }
}

impl From<String> for PropValue {
    fn from(value: String) -> Self {
        PropValue::String(value)
    }
}

impl From<PointerDownHandlerProp> for PropValue {
    fn from(value: PointerDownHandlerProp) -> Self {
        PropValue::OnPointerDown(value)
    }
}

impl From<PointerUpHandlerProp> for PropValue {
    fn from(value: PointerUpHandlerProp) -> Self {
        PropValue::OnPointerUp(value)
    }
}

impl From<PointerMoveHandlerProp> for PropValue {
    fn from(value: PointerMoveHandlerProp) -> Self {
        PropValue::OnPointerMove(value)
    }
}

impl From<PointerEnterHandlerProp> for PropValue {
    fn from(value: PointerEnterHandlerProp) -> Self {
        PropValue::OnPointerEnter(value)
    }
}

impl From<PointerLeaveHandlerProp> for PropValue {
    fn from(value: PointerLeaveHandlerProp) -> Self {
        PropValue::OnPointerLeave(value)
    }
}

impl From<ClickHandlerProp> for PropValue {
    fn from(value: ClickHandlerProp) -> Self {
        PropValue::OnClick(value)
    }
}

impl From<ContextMenuHandlerProp> for PropValue {
    fn from(value: ContextMenuHandlerProp) -> Self {
        PropValue::OnContextMenu(value)
    }
}

impl From<WheelHandlerProp> for PropValue {
    fn from(value: WheelHandlerProp) -> Self {
        PropValue::OnWheel(value)
    }
}

impl From<KeyDownHandlerProp> for PropValue {
    fn from(value: KeyDownHandlerProp) -> Self {
        PropValue::OnKeyDown(value)
    }
}

impl From<KeyUpHandlerProp> for PropValue {
    fn from(value: KeyUpHandlerProp) -> Self {
        PropValue::OnKeyUp(value)
    }
}

impl From<FocusHandlerProp> for PropValue {
    fn from(value: FocusHandlerProp) -> Self {
        PropValue::OnFocus(value)
    }
}

impl From<BlurHandlerProp> for PropValue {
    fn from(value: BlurHandlerProp) -> Self {
        PropValue::OnBlur(value)
    }
}

impl From<ImeCommitHandlerProp> for PropValue {
    fn from(value: ImeCommitHandlerProp) -> Self {
        PropValue::OnImeCommit(value)
    }
}
impl From<ImeEnabledHandlerProp> for PropValue {
    fn from(value: ImeEnabledHandlerProp) -> Self {
        PropValue::OnImeEnabled(value)
    }
}
impl From<ImeDisabledHandlerProp> for PropValue {
    fn from(value: ImeDisabledHandlerProp) -> Self {
        PropValue::OnImeDisabled(value)
    }
}
impl From<DragStartHandlerProp> for PropValue {
    fn from(value: DragStartHandlerProp) -> Self {
        PropValue::OnDragStart(value)
    }
}
impl From<DragOverHandlerProp> for PropValue {
    fn from(value: DragOverHandlerProp) -> Self {
        PropValue::OnDragOver(value)
    }
}
impl From<DragLeaveHandlerProp> for PropValue {
    fn from(value: DragLeaveHandlerProp) -> Self {
        PropValue::OnDragLeave(value)
    }
}
impl From<DropHandlerProp> for PropValue {
    fn from(value: DropHandlerProp) -> Self {
        PropValue::OnDrop(value)
    }
}
impl From<DragEndHandlerProp> for PropValue {
    fn from(value: DragEndHandlerProp) -> Self {
        PropValue::OnDragEnd(value)
    }
}
impl From<CopyHandlerProp> for PropValue {
    fn from(value: CopyHandlerProp) -> Self {
        PropValue::OnCopy(value)
    }
}
impl From<CutHandlerProp> for PropValue {
    fn from(value: CutHandlerProp) -> Self {
        PropValue::OnCut(value)
    }
}
impl From<PasteHandlerProp> for PropValue {
    fn from(value: PasteHandlerProp) -> Self {
        PropValue::OnPaste(value)
    }
}

impl From<TextAreaFocusHandlerProp> for PropValue {
    fn from(value: TextAreaFocusHandlerProp) -> Self {
        PropValue::OnTextAreaFocus(value)
    }
}

impl From<TextChangeHandlerProp> for PropValue {
    fn from(value: TextChangeHandlerProp) -> Self {
        PropValue::OnChange(value)
    }
}

impl From<TextAreaRenderHandlerProp> for PropValue {
    fn from(value: TextAreaRenderHandlerProp) -> Self {
        PropValue::OnTextAreaRender(value)
    }
}

impl IntoPropValue for PropValue {
    fn into_prop_value(self) -> PropValue {
        self
    }
}

impl IntoPropValue for bool {
    fn into_prop_value(self) -> PropValue {
        PropValue::Bool(self)
    }
}

impl IntoPropValue for i32 {
    fn into_prop_value(self) -> PropValue {
        PropValue::I64(self as i64)
    }
}

impl IntoPropValue for i64 {
    fn into_prop_value(self) -> PropValue {
        PropValue::I64(self)
    }
}

impl IntoPropValue for u32 {
    fn into_prop_value(self) -> PropValue {
        PropValue::I64(self as i64)
    }
}

impl IntoPropValue for f32 {
    fn into_prop_value(self) -> PropValue {
        PropValue::F64(self as f64)
    }
}

impl IntoPropValue for f64 {
    fn into_prop_value(self) -> PropValue {
        PropValue::F64(self)
    }
}

impl IntoPropValue for FontSize {
    fn into_prop_value(self) -> PropValue {
        PropValue::FontSize(self)
    }
}

impl IntoPropValue for &str {
    fn into_prop_value(self) -> PropValue {
        PropValue::String(self.to_string())
    }
}

impl IntoPropValue for String {
    fn into_prop_value(self) -> PropValue {
        PropValue::String(self)
    }
}

impl IntoPropValue for PointerDownHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnPointerDown(self)
    }
}

impl IntoPropValue for PointerUpHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnPointerUp(self)
    }
}

impl IntoPropValue for PointerMoveHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnPointerMove(self)
    }
}

impl IntoPropValue for PointerEnterHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnPointerEnter(self)
    }
}

impl IntoPropValue for PointerLeaveHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnPointerLeave(self)
    }
}

impl IntoPropValue for ClickHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnClick(self)
    }
}

impl IntoPropValue for ContextMenuHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnContextMenu(self)
    }
}

impl IntoPropValue for WheelHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnWheel(self)
    }
}

impl IntoPropValue for KeyDownHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnKeyDown(self)
    }
}

impl IntoPropValue for KeyUpHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnKeyUp(self)
    }
}

impl IntoPropValue for FocusHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnFocus(self)
    }
}

impl IntoPropValue for BlurHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnBlur(self)
    }
}

impl IntoPropValue for ImeCommitHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnImeCommit(self)
    }
}
impl IntoPropValue for ImeEnabledHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnImeEnabled(self)
    }
}
impl IntoPropValue for ImeDisabledHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnImeDisabled(self)
    }
}
impl IntoPropValue for DragStartHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnDragStart(self)
    }
}
impl IntoPropValue for DragOverHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnDragOver(self)
    }
}
impl IntoPropValue for DragLeaveHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnDragLeave(self)
    }
}
impl IntoPropValue for DropHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnDrop(self)
    }
}
impl IntoPropValue for DragEndHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnDragEnd(self)
    }
}
impl IntoPropValue for CopyHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnCopy(self)
    }
}
impl IntoPropValue for CutHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnCut(self)
    }
}
impl IntoPropValue for PasteHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnPaste(self)
    }
}

impl IntoPropValue for TextAreaFocusHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnTextAreaFocus(self)
    }
}

impl IntoPropValue for TextChangeHandlerProp {
    fn into_prop_value(self) -> PropValue {
        PropValue::OnChange(self)
    }
}

impl FromPropValue for PropValue {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        Ok(value)
    }
}

impl FromPropValue for String {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::String(v) => Ok(v),
            _ => Err("expected string value".to_string()),
        }
    }
}

impl FromPropValue for bool {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::Bool(v) => Ok(v),
            _ => Err("expected bool value".to_string()),
        }
    }
}

impl FromPropValue for f64 {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::I64(v) => Ok(v as f64),
            PropValue::F64(v) => Ok(v),
            _ => Err("expected numeric value".to_string()),
        }
    }
}

impl FromPropValue for FontSize {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::FontSize(v) => Ok(v),
            _ => Err("expected FontSize value".to_string()),
        }
    }
}

impl FromPropValue for PointerDownHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnPointerDown(v) => Ok(v),
            _ => Err("expected pointer down handler value".to_string()),
        }
    }
}

impl FromPropValue for PointerUpHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnPointerUp(v) => Ok(v),
            _ => Err("expected pointer up handler value".to_string()),
        }
    }
}

impl FromPropValue for PointerMoveHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnPointerMove(v) => Ok(v),
            _ => Err("expected pointer move handler value".to_string()),
        }
    }
}

impl FromPropValue for PointerEnterHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnPointerEnter(v) => Ok(v),
            _ => Err("expected pointer enter handler value".to_string()),
        }
    }
}

impl FromPropValue for PointerLeaveHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnPointerLeave(v) => Ok(v),
            _ => Err("expected pointer leave handler value".to_string()),
        }
    }
}

impl FromPropValue for ClickHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnClick(v) => Ok(v),
            _ => Err("expected click handler value".to_string()),
        }
    }
}

impl FromPropValue for ContextMenuHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnContextMenu(v) => Ok(v),
            _ => Err("expected context menu handler value".to_string()),
        }
    }
}

impl FromPropValue for WheelHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnWheel(v) => Ok(v),
            _ => Err("expected wheel handler value".to_string()),
        }
    }
}

impl FromPropValue for KeyDownHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnKeyDown(v) => Ok(v),
            _ => Err("expected key down handler value".to_string()),
        }
    }
}

impl FromPropValue for KeyUpHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnKeyUp(v) => Ok(v),
            _ => Err("expected key up handler value".to_string()),
        }
    }
}

impl FromPropValue for FocusHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnFocus(v) => Ok(v),
            _ => Err("expected focus handler value".to_string()),
        }
    }
}

impl FromPropValue for BlurHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnBlur(v) => Ok(v),
            _ => Err("expected blur handler value".to_string()),
        }
    }
}

macro_rules! impl_from_prop_value_event {
    ($ty:ident, $variant:ident, $label:expr) => {
        impl FromPropValue for $ty {
            fn from_prop_value(value: PropValue) -> Result<Self, String> {
                match value {
                    PropValue::$variant(v) => Ok(v),
                    _ => Err(concat!("expected ", $label, " handler value").to_string()),
                }
            }
        }
    };
}

impl_from_prop_value_event!(ImeCommitHandlerProp, OnImeCommit, "ime commit");
impl_from_prop_value_event!(ImeEnabledHandlerProp, OnImeEnabled, "ime enabled");
impl_from_prop_value_event!(ImeDisabledHandlerProp, OnImeDisabled, "ime disabled");
impl_from_prop_value_event!(DragStartHandlerProp, OnDragStart, "drag start");
impl_from_prop_value_event!(DragOverHandlerProp, OnDragOver, "drag over");
impl_from_prop_value_event!(DragLeaveHandlerProp, OnDragLeave, "drag leave");
impl_from_prop_value_event!(DropHandlerProp, OnDrop, "drop");
impl_from_prop_value_event!(DragEndHandlerProp, OnDragEnd, "drag end");
impl_from_prop_value_event!(CopyHandlerProp, OnCopy, "copy");
impl_from_prop_value_event!(CutHandlerProp, OnCut, "cut");
impl_from_prop_value_event!(PasteHandlerProp, OnPaste, "paste");

impl FromPropValue for TextAreaFocusHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnTextAreaFocus(v) => Ok(v),
            _ => Err("expected text area focus handler value".to_string()),
        }
    }
}

impl FromPropValue for TextChangeHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnChange(v) => Ok(v),
            _ => Err("expected change handler value".to_string()),
        }
    }
}

impl FromPropValue for TextAreaRenderHandlerProp {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::OnTextAreaRender(v) => Ok(v),
            _ => Err("expected textarea render handler value".to_string()),
        }
    }
}

impl<T> IntoPropValue for Rc<T>
where
    T: Any + 'static,
{
    fn into_prop_value(self) -> PropValue {
        PropValue::Shared(SharedPropValue::new(self))
    }
}

impl<T> FromPropValue for Rc<T>
where
    T: Any + 'static,
{
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::Shared(shared) => shared
                .value()
                .downcast::<T>()
                .map_err(|_| "expected shared prop value of requested type".to_string()),
            _ => Err("expected  shared prop value".to_string()),
        }
    }
}

// ---------------------------------------------------------------------------
// 軌 1 #14 Phase 7: identity helpers + stable_node_id machinery + PropValue
// `as_*` helpers — moved here from `view::renderer_adapter` so the engine
// core owns the RSX-tree concepts that are independent of the rendering
// layer. View modules `pub use` these for backward compatibility.
// ---------------------------------------------------------------------------

/// Path through `GlobalKey` ancestors. Used by stable-id hashing so a
/// keyed subtree's descendants get ids that are stable across structural
/// changes higher up the tree (the hash mixes the global key + the
/// local-path fragment beneath it instead of the full root-relative path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalNodePath {
    key: GlobalKey,
    local_path: Vec<u64>,
}

impl GlobalNodePath {
    pub(crate) fn child(&self, token: u64) -> Self {
        let mut local_path = self.local_path.clone();
        local_path.push(token);
        Self {
            key: self.key,
            local_path,
        }
    }

    pub fn key(&self) -> GlobalKey {
        self.key
    }

    pub fn local_path(&self) -> &[u64] {
        &self.local_path
    }
}

enum NodeIdSeed<'a> {
    Local {
        kind: &'a str,
        path: &'a [u64],
    },
    Global {
        global_key: GlobalKey,
        kind: &'a str,
        local_path: &'a [u64],
    },
}

pub fn rendered_node_id_by_index_path(
    root: &RsxNode,
    index_path: &[usize],
) -> Result<Option<u64>, String> {
    let (node, token_path, global_path) =
        node_with_identity_context_by_index_path(root, TreeOrigin::default(), index_path)?;
    Ok(rendered_node_id(node, &token_path, global_path.as_ref()))
}

/// Where the root of a tree sits. The default is a tree of its own; a subtree
/// kept in a prop continues the paths of the element that holds it.
#[derive(Clone, Copy, Default)]
pub struct TreeOrigin<'a> {
    pub path: &'a [u64],
    pub global_path: Option<&'a GlobalNodePath>,
}

pub(crate) fn node_with_identity_context_by_index_path<'a>(
    root: &'a RsxNode,
    origin: TreeOrigin<'_>,
    index_path: &[usize],
) -> Result<(&'a RsxNode, Vec<u64>, Option<GlobalNodePath>), String> {
    let mut node = root;
    let mut token_path = origin.path.to_vec();
    let mut global_path = current_global_node_path(root, origin.global_path);
    for &index in index_path {
        (node, token_path, global_path) =
            ChildIdentities::new(node, token_path, global_path).child(index)?;
    }
    Ok((node, token_path, global_path))
}

/// The children of one node with the identity context each has in the tree.
/// Asking for them in order counts every sibling once.
pub(crate) struct ChildIdentities<'a> {
    parent: &'a RsxNode,
    token_path: Vec<u64>,
    global_path: Option<GlobalNodePath>,
    ordinals: rustc_hash::FxHashMap<&'static str, usize>,
    /// How many children `ordinals` counts.
    counted: usize,
}

impl<'a> ChildIdentities<'a> {
    fn new(parent: &'a RsxNode, token_path: Vec<u64>, global_path: Option<GlobalNodePath>) -> Self {
        Self {
            parent,
            token_path,
            global_path,
            ordinals: Default::default(),
            counted: 0,
        }
    }

    pub(crate) fn by_index_path(
        root: &'a RsxNode,
        origin: TreeOrigin<'_>,
        index_path: &[usize],
    ) -> Result<Self, String> {
        let (parent, token_path, global_path) =
            node_with_identity_context_by_index_path(root, origin, index_path)?;
        Ok(Self::new(parent, token_path, global_path))
    }

    pub(crate) fn child(
        &mut self,
        index: usize,
    ) -> Result<(&'a RsxNode, Vec<u64>, Option<GlobalNodePath>), String> {
        let Some(children) = self.parent.children() else {
            return Err("path traverses through a leaf node".to_string());
        };
        let child = children
            .get(index)
            .ok_or_else(|| format!("invalid node path index: {index}"))?;
        if index < self.counted {
            self.ordinals.clear();
            self.counted = 0;
        }
        for sibling in &children[self.counted..index] {
            next_identity_ordinal(&mut self.ordinals, sibling.identity());
        }
        let ordinal = next_identity_ordinal(&mut self.ordinals, child.identity());
        self.counted = index + 1;

        let token = child_identity_token(child, ordinal);
        let mut token_path = Vec::with_capacity(self.token_path.len() + 1);
        token_path.extend_from_slice(&self.token_path);
        token_path.push(token);
        let global_path = child_global_node_path(self.global_path.as_ref(), child, token);
        Ok((child, token_path, global_path))
    }
}

pub fn rendered_node_id(
    node: &RsxNode,
    path: &[u64],
    global_path: Option<&GlobalNodePath>,
) -> Option<u64> {
    match node {
        RsxNode::Element(element) => Some(stable_node_id_from_parts(
            element_runtime_name(element),
            path,
            global_path,
        )),
        RsxNode::Text(_) => Some(stable_node_id_from_parts("TextNode", path, global_path)),
        RsxNode::Fragment(_) => None,
        RsxNode::Component(_) => {
            unreachable!(
                "Component node should be resolved by `render_root` before identity hashing"
            )
        }
        RsxNode::Provider(_) => {
            unreachable!("Provider node should be unwrapped before identity hashing")
        }
        RsxNode::ErrorBoundary(_) => {
            unreachable!("ErrorBoundary node should be unwrapped before identity hashing")
        }
    }
}

pub fn element_runtime_name(node: &RsxElementNode) -> &str {
    node.tag_descriptor
        .map(|descriptor| descriptor.type_name)
        .unwrap_or(node.tag)
}

pub fn stable_node_id_from_parts(
    kind: &str,
    path: &[u64],
    global_path: Option<&GlobalNodePath>,
) -> u64 {
    stable_node_id(node_id_seed(kind, path, global_path))
}

fn stable_node_id(seed: NodeIdSeed<'_>) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET_BASIS;
    match seed {
        NodeIdSeed::Local { kind, path } => {
            hash ^= 0x01;
            hash = hash.wrapping_mul(FNV_PRIME);
            for &byte in kind.as_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(FNV_PRIME);
            }
            hash ^= 0xff;
            hash = hash.wrapping_mul(FNV_PRIME);
            for &index in path {
                for byte in index.to_le_bytes() {
                    hash ^= u64::from(byte);
                    hash = hash.wrapping_mul(FNV_PRIME);
                }
                hash ^= 0xfe;
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        }
        NodeIdSeed::Global {
            global_key,
            kind,
            local_path,
        } => {
            hash ^= 0x02;
            hash = hash.wrapping_mul(FNV_PRIME);
            for byte in global_key.id().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(FNV_PRIME);
            }
            hash ^= 0xfd;
            hash = hash.wrapping_mul(FNV_PRIME);
            for &byte in kind.as_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(FNV_PRIME);
            }
            hash ^= 0xff;
            hash = hash.wrapping_mul(FNV_PRIME);
            for &index in local_path {
                for byte in index.to_le_bytes() {
                    hash ^= u64::from(byte);
                    hash = hash.wrapping_mul(FNV_PRIME);
                }
                hash ^= 0xfe;
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        }
    }

    if hash == 0 { 1 } else { hash }
}

fn node_id_seed<'a>(
    kind: &'a str,
    path: &'a [u64],
    global_path: Option<&'a GlobalNodePath>,
) -> NodeIdSeed<'a> {
    if let Some(global_path) = global_path {
        NodeIdSeed::Global {
            global_key: global_path.key,
            kind,
            local_path: &global_path.local_path,
        }
    } else {
        NodeIdSeed::Local { kind, path }
    }
}

pub fn current_global_node_path(
    node: &RsxNode,
    inherited: Option<&GlobalNodePath>,
) -> Option<GlobalNodePath> {
    global_node_path_of(node.identity(), inherited)
}

pub(crate) fn global_node_path_of(
    identity: &RsxNodeIdentity,
    inherited: Option<&GlobalNodePath>,
) -> Option<GlobalNodePath> {
    if let Some(RsxKey::Global(global_key)) = identity.key {
        return Some(GlobalNodePath {
            key: global_key,
            local_path: Vec::new(),
        });
    }
    inherited.cloned()
}

pub fn child_global_node_path(
    current: Option<&GlobalNodePath>,
    child: &RsxNode,
    token: u64,
) -> Option<GlobalNodePath> {
    if let Some(RsxKey::Global(global_key)) = child.identity().key {
        return Some(GlobalNodePath {
            key: global_key,
            local_path: Vec::new(),
        });
    }
    current.map(|current| current.child(token))
}

pub fn next_identity_ordinal(
    ordinals: &mut rustc_hash::FxHashMap<&'static str, usize>,
    identity: &RsxNodeIdentity,
) -> usize {
    let entry = ordinals.entry(identity.invocation_type).or_insert(0);
    let ordinal = *entry;
    *entry += 1;
    ordinal
}

pub fn child_identity_token(node: &RsxNode, fallback_ordinal: usize) -> u64 {
    identity_token_from_node_identity(node.identity(), fallback_ordinal)
}

pub fn identity_token_from_node_identity(
    identity: &RsxNodeIdentity,
    fallback_ordinal: usize,
) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in identity.invocation_type.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    match &identity.key {
        Some(RsxKey::Local(key)) => {
            hash ^= 0x4c;
            hash = hash.wrapping_mul(FNV_PRIME);
            for byte in key.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        }
        Some(RsxKey::Global(global_key)) => {
            hash ^= 0x47;
            hash = hash.wrapping_mul(FNV_PRIME);
            for byte in global_key.id().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        }
        None => {
            hash ^= 0x55;
            hash = hash.wrapping_mul(FNV_PRIME);
            for byte in (fallback_ordinal as u64).to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        }
    }
    hash
}

// ---------------------------------------------------------------------------
// 軌 1 #14 Phase 7: PropValue → typed value decode helpers. View hosts
// (`Element`/`Text`/`TextArea`/...) call these inside `ingest_props` /
// `apply_prop` / cold-path setup. Not impls on `PropValue` itself only
// because they want a `key` string for diagnostic error messages.
// ---------------------------------------------------------------------------

pub fn as_f32(value: &PropValue, key: &str) -> Result<f32, String> {
    match value {
        PropValue::I64(v) => Ok(*v as f32),
        PropValue::F64(v) => Ok(*v as f32),
        _ => Err(format!("prop `{key}` expects numeric value")),
    }
}

pub fn as_font_size_px(
    value: &PropValue,
    key: &str,
    parent_font_size: f32,
    root_font_size: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> Result<f32, String> {
    match value {
        PropValue::I64(v) => Ok((*v as f32).max(0.0)),
        PropValue::F64(v) => Ok((*v as f32).max(0.0)),
        PropValue::FontSize(v) => Ok(v.resolve_px(
            parent_font_size,
            root_font_size,
            viewport_width,
            viewport_height,
        )),
        _ => Err(format!("prop `{key}` expects numeric or FontSize value")),
    }
}

pub fn as_string<'a>(value: &'a PropValue, key: &str) -> Result<&'a str, String> {
    match value {
        PropValue::String(v) => Ok(v.as_str()),
        _ => Err(format!("prop `{key}` expects string value")),
    }
}

pub fn as_owned_string(value: &PropValue, key: &str) -> Result<String, String> {
    Ok(as_string(value, key)?.to_string())
}

pub fn as_binding_string(value: &PropValue, key: &str) -> Result<Binding<String>, String> {
    Binding::<String>::from_prop_value(value.clone())
        .map_err(|_| format!("prop `{key}` expects Binding<String> value"))
}

pub fn as_bool(value: &PropValue, key: &str) -> Result<bool, String> {
    match value {
        PropValue::Bool(v) => Ok(*v),
        _ => Err(format!("prop `{key}` expects bool value")),
    }
}

pub fn as_usize(value: &PropValue, key: &str) -> Result<Option<usize>, String> {
    match value {
        PropValue::I64(v) => {
            if *v < 0 {
                Err(format!("prop `{key}` expects non-negative integer value"))
            } else {
                Ok(Some(*v as usize))
            }
        }
        PropValue::F64(v) => {
            if *v < 0.0 {
                Err(format!("prop `{key}` expects non-negative numeric value"))
            } else {
                Ok(Some(*v as usize))
            }
        }
        _ => Err(format!("prop `{key}` expects numeric value")),
    }
}
