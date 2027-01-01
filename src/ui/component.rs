#![allow(missing_docs)]

//! Component traits and helper APIs used by typed RSX components.

use std::any::TypeId;
use std::ptr::NonNull;

use crate::ui::place::{Place, Siblings};
use crate::ui::{
    GlobalKey, RsxErrorBoundaryNode, RsxKey, RsxNode, RsxNodeIdentity, RsxTagDescriptor,
    build_scope, register_global_key, with_component_key,
};

pub trait RsxChildrenPolicy {
    const ACCEPTS_CHILDREN: bool;
}

pub trait OptionalDefault: Sized {
    fn optional_default() -> Self;
}

pub trait IntoOptionalProp<T> {
    fn into_optional_prop(self) -> Option<T>;
}

pub trait BooleanPropMarker {}

impl BooleanPropMarker for bool {}

impl<T> IntoOptionalProp<T> for Option<T> {
    fn into_optional_prop(self) -> Option<T> {
        self
    }
}

impl<T> IntoOptionalProp<T> for T {
    fn into_optional_prop(self) -> Option<T> {
        Some(self)
    }
}

macro_rules! impl_event_into_optional_prop {
    ($handler_ty:ty, $event_ty:ty) => {
        impl<F> IntoOptionalProp<$handler_ty> for F
        where
            F: FnMut(&mut $event_ty) + 'static,
        {
            fn into_optional_prop(self) -> Option<$handler_ty> {
                Some(<$handler_ty>::new(self))
            }
        }
    };
}

macro_rules! impl_no_arg_event_into_optional_prop {
    ($handler_ty:ty, $into_fn:path) => {
        impl<F> IntoOptionalProp<$handler_ty> for crate::ui::NoArgHandler<F>
        where
            F: FnMut() + 'static,
        {
            fn into_optional_prop(self) -> Option<$handler_ty> {
                Some($into_fn(self))
            }
        }
    };
}

impl_event_into_optional_prop!(
    crate::ui::PointerDownHandlerProp,
    crate::ui::PointerDownEvent
);
impl_event_into_optional_prop!(crate::ui::GestureHandler, crate::ui::GestureEvent);
impl_event_into_optional_prop!(crate::ui::ScrollHandler, crate::ui::ScrollEvent);
impl_event_into_optional_prop!(
    crate::ui::PointerCancelHandler,
    crate::ui::PointerCancelEvent
);
impl_event_into_optional_prop!(crate::ui::ContactHandler, crate::ui::ContactEvent);
impl_event_into_optional_prop!(crate::ui::PointerUpHandlerProp, crate::ui::PointerUpEvent);
impl_event_into_optional_prop!(
    crate::ui::PointerMoveHandlerProp,
    crate::ui::PointerMoveEvent
);
impl_event_into_optional_prop!(
    crate::ui::PointerEnterHandlerProp,
    crate::ui::PointerEnterEvent
);
impl_event_into_optional_prop!(
    crate::ui::PointerLeaveHandlerProp,
    crate::ui::PointerLeaveEvent
);
impl_event_into_optional_prop!(crate::ui::ClickHandlerProp, crate::ui::ClickEvent);
impl_event_into_optional_prop!(
    crate::ui::ContextMenuHandlerProp,
    crate::ui::ContextMenuEvent
);
impl_event_into_optional_prop!(crate::ui::WheelHandlerProp, crate::ui::WheelEvent);
impl_event_into_optional_prop!(crate::ui::ImeCommitHandlerProp, crate::ui::ImeCommitEvent);
impl_event_into_optional_prop!(crate::ui::ImeEnabledHandlerProp, crate::ui::ImeEnabledEvent);
impl_event_into_optional_prop!(
    crate::ui::ImeDisabledHandlerProp,
    crate::ui::ImeDisabledEvent
);
impl_event_into_optional_prop!(crate::ui::DragStartHandlerProp, crate::ui::DragStartEvent);
impl_event_into_optional_prop!(crate::ui::DragOverHandlerProp, crate::ui::DragOverEvent);
impl_event_into_optional_prop!(crate::ui::DragLeaveHandlerProp, crate::ui::DragLeaveEvent);
impl_event_into_optional_prop!(crate::ui::DropHandlerProp, crate::ui::DropEvent);
impl_event_into_optional_prop!(crate::ui::DragEndHandlerProp, crate::ui::DragEndEvent);
impl_event_into_optional_prop!(crate::ui::CopyHandlerProp, crate::ui::CopyEvent);
impl_event_into_optional_prop!(crate::ui::CutHandlerProp, crate::ui::CutEvent);
impl_event_into_optional_prop!(crate::ui::PasteHandlerProp, crate::ui::PasteEvent);
impl_event_into_optional_prop!(crate::ui::KeyDownHandlerProp, crate::ui::KeyDownEvent);
impl_event_into_optional_prop!(crate::ui::KeyUpHandlerProp, crate::ui::KeyUpEvent);
impl_event_into_optional_prop!(crate::ui::FocusHandlerProp, crate::ui::FocusEvent);
impl_event_into_optional_prop!(crate::ui::BlurHandlerProp, crate::ui::BlurEvent);
impl_event_into_optional_prop!(
    crate::ui::TextAreaFocusHandlerProp,
    crate::ui::TextAreaFocusEvent
);
impl_event_into_optional_prop!(crate::ui::TextChangeHandlerProp, crate::ui::TextChangeEvent);
impl_event_into_optional_prop!(
    crate::ui::TextAreaRenderHandlerProp,
    crate::view::base_component::TextAreaRenderString
);
impl_no_arg_event_into_optional_prop!(
    crate::ui::PointerDownHandlerProp,
    crate::ui::into_pointer_down_handler
);
impl_no_arg_event_into_optional_prop!(
    crate::ui::PointerUpHandlerProp,
    crate::ui::into_pointer_up_handler
);
impl_no_arg_event_into_optional_prop!(
    crate::ui::PointerMoveHandlerProp,
    crate::ui::into_pointer_move_handler
);
impl_no_arg_event_into_optional_prop!(
    crate::ui::PointerEnterHandlerProp,
    crate::ui::into_pointer_enter_handler
);
impl_no_arg_event_into_optional_prop!(
    crate::ui::PointerLeaveHandlerProp,
    crate::ui::into_pointer_leave_handler
);
impl_no_arg_event_into_optional_prop!(crate::ui::ClickHandlerProp, crate::ui::into_click_handler);
impl_no_arg_event_into_optional_prop!(
    crate::ui::KeyDownHandlerProp,
    crate::ui::into_key_down_handler
);
impl_no_arg_event_into_optional_prop!(crate::ui::KeyUpHandlerProp, crate::ui::into_key_up_handler);
impl_no_arg_event_into_optional_prop!(crate::ui::FocusHandlerProp, crate::ui::into_focus_handler);
impl_no_arg_event_into_optional_prop!(crate::ui::BlurHandlerProp, crate::ui::into_blur_handler);
impl_no_arg_event_into_optional_prop!(
    crate::ui::TextAreaFocusHandlerProp,
    crate::ui::into_text_area_focus_handler
);
impl_no_arg_event_into_optional_prop!(
    crate::ui::TextChangeHandlerProp,
    crate::ui::into_text_change_handler
);

impl<'a> IntoOptionalProp<crate::style::Color> for crate::style::HexColor<'a> {
    fn into_optional_prop(self) -> Option<crate::style::Color> {
        Some(crate::style::IntoColor::<crate::style::Color>::into_color(
            self,
        ))
    }
}

impl IntoOptionalProp<crate::style::StyleColor> for &str {
    fn into_optional_prop(self) -> Option<crate::style::StyleColor> {
        Some(crate::style::Color::hex(self).into())
    }
}

impl IntoOptionalProp<crate::style::StyleColor> for String {
    fn into_optional_prop(self) -> Option<crate::style::StyleColor> {
        self.as_str().into_optional_prop()
    }
}

impl IntoOptionalProp<crate::style::StyleColor> for crate::style::Color {
    fn into_optional_prop(self) -> Option<crate::style::StyleColor> {
        Some(self.into())
    }
}

impl<'a> IntoOptionalProp<crate::style::StyleColor> for crate::style::HexColor<'a> {
    fn into_optional_prop(self) -> Option<crate::style::StyleColor> {
        Some(self.into())
    }
}

impl IntoOptionalProp<crate::style::StyleColor> for crate::style::OklchColor {
    fn into_optional_prop(self) -> Option<crate::style::StyleColor> {
        Some(self.into())
    }
}

/// The color it is now: a style holds resolved colors.
impl IntoOptionalProp<crate::style::StyleColor> for Box<dyn crate::style::ColorLike> {
    fn into_optional_prop(self) -> Option<crate::style::StyleColor> {
        Some(self.to_style_color())
    }
}

impl IntoOptionalProp<crate::style::StyleColor> for Option<Box<dyn crate::style::ColorLike>> {
    fn into_optional_prop(self) -> Option<crate::style::StyleColor> {
        self.map(|color| color.to_style_color())
    }
}

// Background accepts colors, gradients, and gradient builders.
// (Background → Option<Background> is handled by the blanket `impl<T> IntoOptionalProp<T> for T`.)
impl IntoOptionalProp<crate::style::Background> for crate::style::Gradient {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(crate::style::Background::Gradient(self))
    }
}

impl IntoOptionalProp<crate::style::Background> for crate::style::LinearBuilder {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(crate::style::Background::Gradient(self.build()))
    }
}

impl IntoOptionalProp<crate::style::Background> for crate::style::RadialBuilder {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(crate::style::Background::Gradient(self.build()))
    }
}

impl IntoOptionalProp<crate::style::Background> for crate::style::ConicBuilder {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(crate::style::Background::Gradient(self.build()))
    }
}

impl IntoOptionalProp<crate::style::Background> for Box<dyn crate::style::ColorLike> {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(crate::style::Background::Color(self.to_style_color()))
    }
}

impl IntoOptionalProp<crate::style::Background> for crate::style::Color {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(self.into())
    }
}

impl IntoOptionalProp<crate::style::Background> for crate::style::OklchColor {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(crate::style::Background::Color(self.into()))
    }
}

impl<'a> IntoOptionalProp<crate::style::Background> for crate::style::HexColor<'a> {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(self.into())
    }
}

impl IntoOptionalProp<crate::style::Background> for &str {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(self.into())
    }
}

impl IntoOptionalProp<crate::style::Background> for String {
    fn into_optional_prop(self) -> Option<crate::style::Background> {
        Some(self.into())
    }
}

// Gradient (for background_image / border_image fields): accept builders too.
impl IntoOptionalProp<crate::style::Gradient> for crate::style::LinearBuilder {
    fn into_optional_prop(self) -> Option<crate::style::Gradient> {
        Some(self.build())
    }
}

impl IntoOptionalProp<crate::style::Gradient> for crate::style::RadialBuilder {
    fn into_optional_prop(self) -> Option<crate::style::Gradient> {
        Some(self.build())
    }
}

impl IntoOptionalProp<crate::style::Gradient> for crate::style::ConicBuilder {
    fn into_optional_prop(self) -> Option<crate::style::Gradient> {
        Some(self.build())
    }
}

impl IntoOptionalProp<String> for &str {
    fn into_optional_prop(self) -> Option<String> {
        Some(self.to_string())
    }
}

macro_rules! impl_numeric_into_optional_length {
    ($($ty:ty),* $(,)?) => {
        $(
            impl<P: crate::style::PercentAmount> IntoOptionalProp<crate::style::Length<P>> for $ty {
                fn into_optional_prop(self) -> Option<crate::style::Length<P>> {
                    Some(crate::style::Length::px(self as f32))
                }
            }
        )*
    };
}

impl_numeric_into_optional_length!(i32, i64, u32, usize, f32, f64);

impl IntoOptionalProp<crate::style::BorderRadius> for crate::style::Length {
    fn into_optional_prop(self) -> Option<crate::style::BorderRadius> {
        Some(crate::style::BorderRadius::uniform(self))
    }
}

macro_rules! impl_numeric_into_optional_border_radius {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IntoOptionalProp<crate::style::BorderRadius> for $ty {
                fn into_optional_prop(self) -> Option<crate::style::BorderRadius> {
                    Some(crate::style::BorderRadius::uniform(crate::style::Length::px(self as f32)))
                }
            }
        )*
    };
}

impl_numeric_into_optional_border_radius!(i32, i64, u32, usize, f32, f64);

macro_rules! impl_numeric_into_optional_font_weight {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IntoOptionalProp<crate::style::FontWeight> for $ty {
                fn into_optional_prop(self) -> Option<crate::style::FontWeight> {
                    Some(crate::style::FontWeight::new((self as i64).max(0) as u16))
                }
            }
        )*
    };
}

impl_numeric_into_optional_font_weight!(i32, i64, u32, usize, u16);

macro_rules! impl_numeric_into_optional_opacity {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IntoOptionalProp<crate::style::Opacity> for $ty {
                fn into_optional_prop(self) -> Option<crate::style::Opacity> {
                    Some(crate::style::Opacity::new(self as f32))
                }
            }
        )*
    };
}

impl_numeric_into_optional_opacity!(i32, i64, u32, usize, f32, f64);

impl IntoOptionalProp<crate::style::Layout> for crate::style::FlexLayout {
    fn into_optional_prop(self) -> Option<crate::style::Layout> {
        Some(self.into())
    }
}

impl IntoOptionalProp<crate::style::Layout> for crate::style::FlowLayout {
    fn into_optional_prop(self) -> Option<crate::style::Layout> {
        Some(self.into())
    }
}

impl IntoOptionalProp<crate::style::Transitions> for crate::style::Transition {
    fn into_optional_prop(self) -> Option<crate::style::Transitions> {
        Some(self.into())
    }
}

impl IntoOptionalProp<crate::style::Transitions> for Vec<crate::style::Transition> {
    fn into_optional_prop(self) -> Option<crate::style::Transitions> {
        Some(self.into())
    }
}

impl<const N: usize> IntoOptionalProp<crate::style::Transitions> for [crate::style::Transition; N] {
    fn into_optional_prop(self) -> Option<crate::style::Transitions> {
        Some(self.into())
    }
}

impl IntoOptionalProp<Vec<crate::style::Backdrop>> for crate::style::Backdrop {
    fn into_optional_prop(self) -> Option<Vec<crate::style::Backdrop>> {
        Some(vec![self])
    }
}

impl<const N: usize> IntoOptionalProp<Vec<crate::style::Backdrop>> for [crate::style::Backdrop; N] {
    fn into_optional_prop(self) -> Option<Vec<crate::style::Backdrop>> {
        Some(self.into())
    }
}

impl IntoOptionalProp<crate::style::Animator> for crate::style::Animation {
    fn into_optional_prop(self) -> Option<crate::style::Animator> {
        Some(crate::style::Animator::new([self]))
    }
}

impl IntoOptionalProp<crate::style::Animator> for Vec<crate::style::Animation> {
    fn into_optional_prop(self) -> Option<crate::style::Animator> {
        Some(crate::style::Animator::from_vec(self))
    }
}

impl<const N: usize> IntoOptionalProp<crate::style::Animator> for [crate::style::Animation; N] {
    fn into_optional_prop(self) -> Option<crate::style::Animator> {
        Some(crate::style::Animator::new(self))
    }
}

impl IntoOptionalProp<f64> for i32 {
    fn into_optional_prop(self) -> Option<f64> {
        Some(self as f64)
    }
}

impl IntoOptionalProp<f64> for i64 {
    fn into_optional_prop(self) -> Option<f64> {
        Some(self as f64)
    }
}

impl IntoOptionalProp<f64> for u32 {
    fn into_optional_prop(self) -> Option<f64> {
        Some(self as f64)
    }
}

impl IntoOptionalProp<f64> for usize {
    fn into_optional_prop(self) -> Option<f64> {
        Some(self as f64)
    }
}

impl IntoOptionalProp<f64> for f32 {
    fn into_optional_prop(self) -> Option<f64> {
        Some(self as f64)
    }
}

impl IntoOptionalProp<i64> for i32 {
    fn into_optional_prop(self) -> Option<i64> {
        Some(self as i64)
    }
}

impl IntoOptionalProp<i64> for u32 {
    fn into_optional_prop(self) -> Option<i64> {
        Some(self as i64)
    }
}

impl IntoOptionalProp<crate::style::FontSize> for f32 {
    fn into_optional_prop(self) -> Option<crate::style::FontSize> {
        Some(crate::style::FontSize::px(self))
    }
}

impl IntoOptionalProp<crate::style::FontSize> for f64 {
    fn into_optional_prop(self) -> Option<crate::style::FontSize> {
        Some(crate::style::FontSize::px(self as f32))
    }
}

impl IntoOptionalProp<crate::style::FontSize> for i32 {
    fn into_optional_prop(self) -> Option<crate::style::FontSize> {
        Some(crate::style::FontSize::px(self as f32))
    }
}

impl IntoOptionalProp<crate::style::FontSize> for i64 {
    fn into_optional_prop(self) -> Option<crate::style::FontSize> {
        Some(crate::style::FontSize::px(self as f32))
    }
}

impl IntoOptionalProp<crate::style::FontSize> for u32 {
    fn into_optional_prop(self) -> Option<crate::style::FontSize> {
        Some(crate::style::FontSize::px(self as f32))
    }
}

impl IntoOptionalProp<crate::style::FontSize> for usize {
    fn into_optional_prop(self) -> Option<crate::style::FontSize> {
        Some(crate::style::FontSize::px(self as f32))
    }
}

/// A user component's render. Props are borrowed: the component node keeps
/// them, so a memoized node can render again without copying its props, and
/// the next render compares against them. Clone a field to move it into the
/// output.
pub trait RsxComponent<Props>: Sized {
    fn render(props: &Props, children: Vec<RsxNode>) -> RsxNode;
}

/// `#[component]` copies a by-value parameter out of the borrowed props, so
/// its type must be `Copy`; take any other parameter by reference (`&T`).
#[doc(hidden)]
#[inline(always)]
pub fn copy_component_param<T: Copy>(value: &T) -> T {
    *value
}

pub trait IntoRsxChildren {
    fn into_rsx_children(self) -> Vec<RsxNode>;
}

impl IntoRsxChildren for () {
    fn into_rsx_children(self) -> Vec<RsxNode> {
        Vec::new()
    }
}

impl IntoRsxChildren for RsxNode {
    fn into_rsx_children(self) -> Vec<RsxNode> {
        vec![self]
    }
}

impl IntoRsxChildren for &str {
    fn into_rsx_children(self) -> Vec<RsxNode> {
        vec![RsxNode::text(self)]
    }
}

impl IntoRsxChildren for String {
    fn into_rsx_children(self) -> Vec<RsxNode> {
        vec![RsxNode::text(self)]
    }
}

impl IntoRsxChildren for Vec<RsxNode> {
    fn into_rsx_children(self) -> Vec<RsxNode> {
        self
    }
}

impl IntoRsxChildren for Option<RsxNode> {
    fn into_rsx_children(self) -> Vec<RsxNode> {
        self.into_iter().collect()
    }
}

/// Appends what an expression in `rsx!` has for the child number `index`.
#[doc(hidden)]
pub fn append_rsx_child_node<T>(children: &mut Vec<RsxNode>, index: usize, value: T)
where
    T: IntoRsxChildren,
{
    let nodes = value.into_rsx_children().into_iter();
    children.extend(nodes.map(|node| node.__at(index)));
}

// ---------- Type-erased component dispatch ----------
//
// A deferred component node stores its props without naming their type, so
// a tree can hold nodes of any component. The public part of the dispatch
// table, [`ComponentVTable<P>`], is typed by the props it serves and has only
// safe entries: nothing outside this module ever handles an erased pointer.
//
// Erasure happens in `create_element`, the only place a node is built. It
// puts the props together with their typed table in an `Rc<PropsCell<P>>` and
// pairs it with `ErasedOps::of::<P>()`, the casts monomorphized for the
// same `P`. The node's fields that carry this pairing are private, so the
// casts below can rely on it.

/// Per-component dispatch table, typed by the component's strict props.
/// One `const` lives per `T` that implements [`ComponentTag`], emitted by the
/// `#[component]` macro.
pub struct ComponentVTable<P: 'static> {
    /// Render the component. Borrows props; the node keeps them.
    pub render: fn(&P, Vec<RsxNode>) -> RsxNode,
    /// Structural equality of two props values. `None` opts out of
    /// memoization (each render re-invokes `render`). Generated comparators
    /// compare supported fields and conservatively miss for unknown types.
    pub props_eq: Option<fn(&P, &P) -> bool>,
    pub type_name: &'static str,
}

/// Heap cell behind a node's erased props pointer. Keeps the props and the
/// table that serves them in one allocation, so they cannot be separated.
struct PropsCell<P: 'static> {
    vtable: &'static ComponentVTable<P>,
    props: P,
}

/// Casts from a node's erased pointer back to its `PropsCell<P>`.
///
/// Each entry requires that every pointer passed to it came from
/// `Rc::into_raw(Rc<PropsCell<P>>)` for the `P` the table was built for,
/// and that the cell is still alive. Only `create_element` builds a node, and
/// it pairs the cell with `ErasedOps::of::<P>()` for the same `P`. A clone of
/// a node shares its cell and has a count of its own.
struct ErasedOps {
    render: unsafe fn(NonNull<()>, Vec<RsxNode>) -> RsxNode,
    props_eq: unsafe fn(NonNull<()>, NonNull<()>) -> bool,
    retain: unsafe fn(NonNull<()>),
    drop: unsafe fn(NonNull<()>),
}

struct ErasedOpsFor<P>(std::marker::PhantomData<P>);

impl<P: 'static> ErasedOpsFor<P> {
    const OPS: &'static ErasedOps = &ErasedOps {
        render: erased_render::<P>,
        props_eq: erased_props_eq::<P>,
        retain: erased_retain::<P>,
        drop: erased_drop::<P>,
    };
}

impl ErasedOps {
    fn of<P: 'static>() -> &'static Self {
        ErasedOpsFor::<P>::OPS
    }
}

/// # Safety
/// See [`ErasedOps`].
unsafe fn erased_render<P: 'static>(cell: NonNull<()>, children: Vec<RsxNode>) -> RsxNode {
    let cell = unsafe { cell.cast::<PropsCell<P>>().as_ref() };
    (cell.vtable.render)(&cell.props, children)
}

/// # Safety
/// See [`ErasedOps`]; applies to both pointers.
unsafe fn erased_props_eq<P: 'static>(a: NonNull<()>, b: NonNull<()>) -> bool {
    let a = unsafe { a.cast::<PropsCell<P>>().as_ref() };
    let b = unsafe { b.cast::<PropsCell<P>>().as_ref() };
    std::ptr::eq(a.vtable, b.vtable) && a.vtable.props_eq.is_some_and(|eq| eq(&a.props, &b.props))
}

/// # Safety
/// See [`ErasedOps`]; an `erased_drop` has to follow for it.
unsafe fn erased_retain<P: 'static>(cell: NonNull<()>) {
    unsafe { std::rc::Rc::increment_strong_count(cell.cast::<PropsCell<P>>().as_ptr()) };
}

/// # Safety
/// See [`ErasedOps`]; the caller's count of the cell ends here.
unsafe fn erased_drop<P: 'static>(cell: NonNull<()>) {
    drop(unsafe { std::rc::Rc::from_raw(cell.cast::<PropsCell<P>>().as_ptr()) });
}

/// Deferred component description. Carries type-erased props; the
/// concrete props type is recovered only inside this module. `children` is
/// always `Vec<RsxNode>` — typed children is not supported (see design memo).
///
/// Wrapped in `Rc<ComponentNodeInner>` as the `RsxNode::Component` variant.
/// Built only by [`create_element`]; clones share the props, which drop with
/// the last of them.
pub struct ComponentNodeInner {
    pub identity: RsxNodeIdentity,
    pub children: Vec<RsxNode>,
    pub key: Option<RsxKey>,
    /// `TypeId::of::<T>()` for the tag `T` whose `T::StrictProps` sit in
    /// `props`. Private: equal ids are what lets `props_eq` treat two nodes'
    /// props as the same type.
    type_id: TypeId,
    type_name: &'static str,
    memoized: bool,
    /// `Rc<PropsCell<T::StrictProps>>` from `create_element`.
    props: NonNull<()>,
    /// `ErasedOps::of::<T::StrictProps>()` for the same `T`.
    ops: &'static ErasedOps,
}

impl ComponentNodeInner {
    /// `TypeId` of the component tag that built this node. Not named
    /// `type_id`, which would lose to `Any::type_id` on an `Rc` receiver.
    pub fn tag_type_id(&self) -> TypeId {
        self.type_id
    }

    /// The component's name from its [`ComponentVTable`].
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// Whether the component's table has a props comparator.
    pub(crate) fn is_memoized(&self) -> bool {
        self.memoized
    }

    /// Whether two nodes of the same component carry equal props.
    pub(crate) fn props_eq(&self, other: &Self) -> bool {
        if self.type_id != other.type_id {
            return false;
        }
        // Safety: both nodes were built by `create_element` for the same tag,
        // so both pointers are live `PropsCell<T::StrictProps>` cells for the
        // `T` whose ops `self.ops` holds.
        unsafe { (self.ops.props_eq)(self.props, other.props) }
    }

    /// Whether one of these nodes is a copy of the other, as for the props.
    pub(crate) fn shares_props(&self, other: &Self) -> bool {
        self.type_id == other.type_id && self.props == other.props
    }

    /// Run the component's render. Borrows the props; `self` keeps them alive,
    /// including on unwind.
    pub(crate) fn render(&self, children: Vec<RsxNode>) -> RsxNode {
        // Safety: `props` and `ops` were paired by `create_element`.
        unsafe { (self.ops.render)(self.props, children) }
    }
}

impl Clone for ComponentNodeInner {
    fn clone(&self) -> Self {
        // Safety: `props` and `ops` were paired by `create_element`, and the
        // clone's `Drop` ends the count taken here.
        unsafe { (self.ops.retain)(self.props) };
        Self {
            identity: self.identity,
            children: self.children.clone(),
            key: self.key,
            type_id: self.type_id,
            type_name: self.type_name,
            memoized: self.memoized,
            props: self.props,
            ops: self.ops,
        }
    }
}

impl Drop for ComponentNodeInner {
    fn drop(&mut self) {
        // Safety: `props` and `ops` were paired by `create_element`, and
        // this node does not use `props` again.
        unsafe { (self.ops.drop)(self.props) };
    }
}

#[cfg(test)]
mod p2a_walker_tests;

/// Runs one root render (React `root.render`): builds the root description,
/// renders its deferred user components top-down, and on exit retires the
/// state of every component that did not render. Call it only at the root,
/// outside any other root render.
///
/// `rsx!` only describes trees, so this is the sole place component render
/// bodies run from the root. The viewport wraps `App::build` in it; code
/// that drives a viewport directly calls it inside `Viewport::with_ui_runtime`
/// before `render_rsx`. A
/// description built anywhere else, such as in an event handler, stays
/// deferred until a later root render places it in the tree.
///
/// A render or mount that panics outside any error boundary (see
/// [`catch_render_node`](crate::ui::catch_render_node)) unmounts the whole
/// tree, as in React: the result renders nothing, and every component's
/// state retires.
pub fn render_root(build: impl FnOnce() -> RsxNode) -> RsxNode {
    let failed = std::rc::Rc::new(std::cell::Cell::new(false));
    let unmount: crate::ui::state::ErrorHandler = {
        let failed = failed.clone();
        std::rc::Rc::new(move |_| {
            failed.set(true);
            RsxNode::fragment(Vec::new())
        })
    };
    let root = build_scope(|| {
        crate::ui::state::catch_root_render(unmount.clone(), || unwrap_components(build()))
            .unwrap_or_else(|error| unmount(&error))
    });
    if failed.get() {
        eprintln!("[error] a component panicked outside any error boundary; unmounted the tree");
        return RsxNode::fragment(Vec::new());
    }
    root
}

/// Top-down walker: invokes `vtable.render` for every `RsxNode::Component`
/// and dissolves every `RsxNode::Provider` and `RsxNode::ErrorBoundary`, so
/// the output holds only Element/Text/Fragment nodes. That includes the nodes
/// elements hold in their props.
///
/// Each component render runs inside a `render_component` frame, so the
/// walk must happen inside a [`build_scope`] (normally [`render_root`])
/// that owns `live_keys` and pruning.
pub fn unwrap_components(node: RsxNode) -> RsxNode {
    let place = crate::ui::state::next_call_place().only_child(&node);
    unwrap_at(node, place)
}

/// [`unwrap_components`] for the node at `place`.
fn unwrap_at(node: RsxNode, place: Place) -> RsxNode {
    let _profile = crate::ui::work_profile::scope(crate::ui::work_profile::Phase::Unwrap);
    crate::ui::work_profile::count(|p| p.unwrap_nodes += 1);
    match node {
        RsxNode::Text(_) => node,
        RsxNode::Element(mut element_rc) => {
            // `Rc::make_mut` clones the inner only if the Rc is shared,
            // which is rare in the unwrap path (subtrees here were just
            // built by rsx-macro). We take children by value so the
            // recursive call owns its Component Rcs uniquely and can move
            // their children out instead of cloning them.
            let inner = std::rc::Rc::make_mut(&mut element_rc);
            prop_nodes::unwrap(inner, place);
            let old_children = std::mem::take(&mut inner.children);
            inner.children = unwrap_children(old_children, place);
            RsxNode::Element(element_rc)
        }
        RsxNode::Fragment(mut fragment_rc) => {
            let inner = std::rc::Rc::make_mut(&mut fragment_rc);
            let old_children = std::mem::take(&mut inner.children);
            inner.children = unwrap_children(old_children, place);
            RsxNode::Fragment(fragment_rc)
        }
        RsxNode::Provider(provider_rc) => {
            // Walker-ancestry: push (type_id, value) onto CONTEXT_STACK
            // for the duration of the child walk, then pop. Provider never
            // survives past the walker — returns the walked child directly.
            let provider = match std::rc::Rc::try_unwrap(provider_rc) {
                Ok(inner) => inner,
                Err(rc) => (*rc).clone(),
            };
            let child_place = place.only_child(&provider.child);
            // A scope is for the elements, not for the components.
            if let Some(eq) = provider.scope_eq {
                let mut walked_child = unwrap_at(provider.child, child_place);
                let (type_id, value) = (provider.type_id, provider.value);
                crate::ui::scope::mark(&mut walked_child, type_id, &value, eq);
                return walked_child;
            }
            let walked_child =
                crate::ui::with_pushed_context_raw(provider.type_id, provider.value, || {
                    unwrap_at(provider.child, child_place)
                });
            walked_child
        }
        RsxNode::Component(inner) => memo::render_deferred(inner, place),
        RsxNode::ErrorBoundary(boundary_rc) => {
            let boundary = match std::rc::Rc::try_unwrap(boundary_rc) {
                Ok(inner) => inner,
                Err(rc) => (*rc).clone(),
            };
            let RsxErrorBoundaryNode {
                child, on_error, ..
            } = boundary;
            let child_place = place.only_child(&child);
            crate::ui::state::catch_render(on_error.clone(), || unwrap_at(child, child_place))
                .unwrap_or_else(|error| {
                    let shown = on_error(&error);
                    let shown_place = place.fallback().only_child(&shown);
                    unwrap_at(shown, shown_place)
                })
        }
    }
}

fn unwrap_children(children: Vec<RsxNode>, parent: Place) -> Vec<RsxNode> {
    let mut siblings = Siblings::new(parent);
    children
        .into_iter()
        .map(|child| {
            let place = siblings.place(&child);
            unwrap_at(child, place)
        })
        .collect()
}

impl std::fmt::Debug for ComponentNodeInner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComponentNodeInner")
            .field("type_name", &self.type_name)
            .field("key", &self.key)
            .field("children_len", &self.children.len())
            .finish()
    }
}

// Component nodes compare by type identity, raw prop-pointer identity, key,
// and children equality. Rendered components are unwrapped before host
// conversion, so equality remains tied to the authored component allocation
// rather than deep prop-value comparison.
impl PartialEq for ComponentNodeInner {
    fn eq(&self, other: &Self) -> bool {
        self.type_id == other.type_id
            && self.props == other.props
            && self.key == other.key
            && self.children == other.children
    }
}

pub(crate) mod sealed {
    pub trait Sealed {}
}

/// Marker trait for built-in host tags (Element/Text/TextArea/Image/Svg).
/// Sealed — only rfgui itself may implement. `#[component]`-generated
/// types implement [`ComponentTag`] instead.
pub trait HostTag: RsxTag + sealed::Sealed {}

/// Crate-internal style contract for built-in host tags.
///
/// `rsx-macro` must stay generic and does not inspect this type. The
/// view layer uses it to know which typed style prop schema and accepted
/// property set belong to each host.
#[allow(dead_code)]
pub(crate) trait HostStyleTag: HostTag {
    type StyleProp: crate::style::style_props::StylePropTrait;
}

/// Marker trait for user-authored components. Carries the static
/// [`ComponentVTable`] emitted by the `#[component]` macro (either the
/// fn-style authoring form or the `impl RsxTag` block form).
///
/// Not sealed — `#[component]` generates impls in downstream crates. The
/// table is typed by `Self::StrictProps`, so an impl cannot pair these props
/// with another props type's table.
pub trait ComponentTag: RsxTag {
    const VTABLE: &'static ComponentVTable<Self::StrictProps>;
}

// ---------- React-style shared createElement ----------

pub trait RsxTag: 'static {
    type Props: Default;
    type StrictProps: 'static;
    const ACCEPTS_CHILDREN: bool;
    /// 軌 1 #13: host tag（Element/Text/TextArea/Image/Svg）skip
    /// `render_component` 的 frame push / live_keys 登記 / prune 旗標。
    /// User `#[component]` 保持 false（default）。
    const IS_HOST_TAG: bool = false;

    /// Phase 6b host-builder pointer. Built-in host tags and custom
    /// `view::HostBuilder` implementors set this to
    /// `Some(view::erased_host_builder::<Self>)`; ordinary `#[component]`
    /// user components leave it `None`.
    const HOST_BUILDER: Option<crate::ui::ErasedHostBuilder> = None;

    fn into_strict(props: Self::Props) -> Self::StrictProps;

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        key: Option<RsxKey>,
    ) -> RsxNode;

    /// [`create_node`](Self::create_node) for props left where they were
    /// built. A host tag's props are large and each move of them is a copy,
    /// so the built-in host tags read theirs in place.
    #[doc(hidden)]
    fn create_node_in_place(
        props: &mut Self::Props,
        children: Vec<RsxNode>,
        key: Option<RsxKey>,
    ) -> RsxNode {
        Self::create_node(Self::into_strict(std::mem::take(props)), children, key)
    }

    /// React parity P2: user-component implementations return
    /// `Some(&VTABLE)`; host implementations return `None`.
    /// `#[component]` macro auto-emits the override.
    fn component_vtable() -> Option<&'static ComponentVTable<Self::StrictProps>> {
        None
    }
}

/// Build a tag's props inside an isolated stack frame, then hand off to
/// `create_element`. Keeps large `Props` structs (e.g. `ElementPropSchema`)
/// out of the caller's frame — important on wasm where an unoptimized dev
/// build does not reuse stack slots across sibling RSX blocks and can blow
/// the 1 MB shadow stack on scenes with hundreds of elements.
#[inline(never)]
pub fn __rsx_create_element<T: RsxTag, F: FnOnce(&mut T::Props)>(
    setup: F,
    children: Vec<RsxNode>,
    key: Option<RsxKey>,
) -> RsxNode {
    let mut init = T::Props::default();
    setup(&mut init);
    if T::IS_HOST_TAG {
        create_host_element::<T>(&mut init, children, key)
    } else {
        create_element::<T>(init, children, key)
    }
}

/// Two-path dispatch (React parity P2/P3/P5):
///
/// 1. **Host tag** (`T::IS_HOST_TAG == true`): build the concrete
///    `RsxNode::Element`/`Text`/... description inline. No hook frame,
///    no live-keys, no prune flag — host tags have no render body.
///
/// 2. **User component**: box `T::StrictProps` and wrap in
///    `RsxNode::Component`. Defer — the `unwrap_components` walker
///    (driven by [`render_root`]) pushes `render_component` and calls
///    `vtable.render` top-down, giving React-style parent-before-child
///    evaluation. Creating the description never renders the component.
///
/// User components must declare their vtable via `#[component]` (either
/// the fn-style authoring form or the `impl RsxTag` block form). A
/// non-host `RsxTag` impl without `component_vtable()` panics with a
/// migration message — the pre-P5 fallback eager path was removed once
/// all in-repo components moved to the lazy path.
#[inline(never)]
pub fn create_element<T: RsxTag>(
    mut init: T::Props,
    children: Vec<RsxNode>,
    key: Option<RsxKey>,
) -> RsxNode {
    if T::IS_HOST_TAG {
        return create_host_element::<T>(&mut init, children, key);
    }
    debug_assert!(T::ACCEPTS_CHILDREN || children.is_empty());
    if let Some(RsxKey::Global(global_key)) = key.clone() {
        register_global_key(global_key);
    }
    let vtable = T::component_vtable().unwrap_or_else(|| {
        panic!(
            "non-host RsxTag `{name}` has no ComponentTag vtable. \
             Apply `#[rfgui::ui::component]` to the `impl RsxTag for {name}` \
             block (or rewrite as `#[component] fn {name}(...)`) so the \
             macro can emit the required vtable + ComponentTag impl.",
            name = std::any::type_name::<T>()
        )
    });
    let cell = std::rc::Rc::new(PropsCell {
        vtable,
        props: T::into_strict(init),
    });
    let cell = std::rc::Rc::into_raw(cell).cast_mut();
    let identity = RsxNodeIdentity::new(std::any::type_name::<T>(), key);
    RsxNode::Component(std::rc::Rc::new(ComponentNodeInner {
        identity,
        children,
        key,
        type_id: std::any::TypeId::of::<T>(),
        type_name: vtable.type_name,
        memoized: vtable.props_eq.is_some(),
        props: NonNull::new(cell).expect("from an Rc").cast(),
        ops: ErasedOps::of::<T::StrictProps>(),
    }))
}

/// The host-tag path of [`create_element`]. The props stay in the caller's
/// frame: nothing between here and the tag's node builder moves them.
#[inline(never)]
fn create_host_element<T: RsxTag>(
    props: &mut T::Props,
    children: Vec<RsxNode>,
    key: Option<RsxKey>,
) -> RsxNode {
    debug_assert!(T::ACCEPTS_CHILDREN || children.is_empty());
    if let Some(RsxKey::Global(global_key)) = key.clone() {
        register_global_key(global_key);
    }
    // Host tags have no state lifecycle: no frame, no live keys, no
    // `components_rendered_in_build`. An `rsx!` outside the main render (a
    // TextArea `on_render` handler) must not prune slots. Nothing here reads
    // the component key either: components render later, in the walker.
    build_tag_node::<T>(props, children, key)
}

#[inline]
fn build_tag_node<T: RsxTag>(
    props: &mut T::Props,
    children: Vec<RsxNode>,
    key: Option<RsxKey>,
) -> RsxNode {
    // Only called from the host-tag path of `create_element`. Host
    // `create_node` returns the concrete `RsxNode::Element` / `Text`
    // description directly — never a `Component` — so the P2 fallback
    // unwrap that used to live here (to eagerly resolve hand-written
    // wrappers) is no longer needed.
    let mut node = T::create_node_in_place(props, children, key.clone());
    node.set_identity(RsxNodeIdentity::new(std::any::type_name::<T>(), key));
    if let RsxNode::Element(element) = &mut node {
        std::rc::Rc::make_mut(element).tag_descriptor = Some(RsxTagDescriptor::for_tag::<T>());
    }
    node
}

/// The value for a prop. It takes the prop as well, so that the compiler knows
/// the type before it looks at the value and reports a wrong value where it is.
#[doc(hidden)]
#[inline(always)]
pub fn __rsx_prop_value<T, V: IntoOptionalProp<T>>(_: &Option<T>, value: V) -> Option<T> {
    value.into_optional_prop()
}

#[doc(hidden)]
#[inline(always)]
pub fn __rsx_default_inner_option<T: Default>(_: &Option<T>) -> T {
    T::default()
}

#[doc(hidden)]
#[inline(always)]
pub fn __rsx_infer_inner_option<T>(_: &Option<T>) -> std::marker::PhantomData<T> {
    std::marker::PhantomData
}

#[doc(hidden)]
#[inline(always)]
pub fn __rsx_default_from_phantom<T: Default>(_: std::marker::PhantomData<T>) -> T {
    T::default()
}

impl From<GlobalKey> for RsxKey {
    fn from(value: GlobalKey) -> Self {
        Self::Global(value)
    }
}

mod memo;
mod prop_nodes;
#[doc(hidden)]
pub use memo::{MemoCompare, MemoCompareValue};
