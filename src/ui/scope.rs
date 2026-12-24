//! Values that belong to a part of the tree, for the engine and elements.
//!
//! A [`Provider`](crate::ui::Provider) is for the components rendered inside
//! it and leaves no trace in the committed tree. A [`Scope`] is the opposite:
//! its value stays on the outermost elements inside it, where the engine or a
//! custom element finds it long after the render, along the path events take.
//! `use_context` does not see it. Neither adds a node.
//!
//! A feature with a side for each, like [`UndoManager`](crate::ui::UndoManager),
//! puts two types in place: what components may do goes in a `Provider`, what
//! carries it out in a `Scope`. The engine knows nothing about the types.

use super::{
    PropValue, RsxComponent, RsxNode, RsxNodeIdentity, RsxProviderNode, SharedPropValue,
    SharedPropValueEq, provider::group,
};
use ::rfgui_rsx::props;
use std::any::{Any, TypeId};
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

pub(crate) const SCOPE_PROP: &str = "scope_values";

/// Carries `value` for the elements inside it, without adding a node:
///
/// ```ignore
/// rsx! { <Scope::<SnapGrid> value={grid}><Canvas/></Scope> }
/// ```
///
/// A custom element reads the nearest one around it with
/// [`ViewportControl::scope`](crate::view::ViewportControl::scope), and sees a
/// new value once the tree is committed. Components cannot read it. What they
/// need goes in a [`Provider`](crate::ui::Provider).
///
/// Text without an element around it cannot carry a value, and neither can
/// what a `TextArea` renders in place of its text.
pub struct Scope<T>(PhantomData<T>);

#[derive(Clone)]
#[props]
pub struct ScopeProps<T> {
    pub value: T,
}

impl<T: Clone + PartialEq + 'static> RsxComponent<ScopeProps<T>> for Scope<T> {
    fn render(props: &ScopeProps<T>, children: Vec<RsxNode>) -> RsxNode {
        scope_node(props.value.clone(), children)
    }
}

#[::rfgui_rsx::component]
impl<T> crate::ui::RsxTag for Scope<T>
where
    T: Clone + PartialEq + 'static,
{
    type Props = __ScopePropsInit<T>;
    type StrictProps = ScopeProps<T>;
    const ACCEPTS_CHILDREN: bool = true;

    fn into_strict(p: Self::Props) -> Self::StrictProps {
        p.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<crate::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<ScopeProps<T>>>::render(&props, children)
    }
}

/// What a component returns to be a scope of `T` under a name of its own.
pub fn scope_node<T: Clone + PartialEq + 'static>(value: T, children: Vec<RsxNode>) -> RsxNode {
    RsxNode::Provider(Rc::new(RsxProviderNode {
        identity: RsxNodeIdentity::new("Scope", None),
        type_id: TypeId::of::<T>(),
        value: Rc::new(value),
        scope_eq: Some(same::<T>),
        child: group(children),
    }))
}

fn same<T: PartialEq + 'static>(a: &dyn Any, b: &dyn Any) -> bool {
    match (a.downcast_ref::<T>(), b.downcast_ref::<T>()) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

#[derive(Clone)]
struct ScopeValue {
    type_id: TypeId,
    value: Rc<dyn Any>,
    eq: SharedPropValueEq,
}

impl PartialEq for ScopeValue {
    fn eq(&self, other: &Self) -> bool {
        self.type_id == other.type_id
            && (Rc::ptr_eq(&self.value, &other.value) || (self.eq)(&*self.value, &*other.value))
    }
}

/// The values of the [`Scope`]s right around an element, one for each type.
#[derive(Clone, Default, PartialEq)]
pub struct ScopeValues(Vec<ScopeValue>);

impl Eq for ScopeValues {}

impl fmt::Debug for ScopeValues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ScopeValues({})", self.0.len())
    }
}

impl ScopeValues {
    pub fn get<T: 'static>(&self) -> Option<&T> {
        let id = TypeId::of::<T>();
        let scope = self.0.iter().find(|scope| scope.type_id == id)?;
        scope.value.downcast_ref()
    }

    pub(crate) fn from_prop(value: &PropValue) -> Result<Rc<Self>, String> {
        match value {
            PropValue::Shared(shared) => shared.value().downcast().ok(),
            _ => None,
        }
        .ok_or_else(|| "expected scope values".to_string())
    }
}

/// Leaves a value on the outermost elements of a rendered subtree. An element
/// that already has one of this type got it from a scope further in.
pub(crate) fn mark(
    node: &mut RsxNode,
    type_id: TypeId,
    value: &Rc<dyn Any>,
    eq: SharedPropValueEq,
) {
    match node {
        RsxNode::Element(element) => {
            let known = element
                .props
                .iter()
                .position(|(name, _)| *name == SCOPE_PROP);
            let mut values = known
                .and_then(|index| ScopeValues::from_prop(&element.props[index].1).ok())
                .map(Rc::unwrap_or_clone)
                .unwrap_or_default();
            if values.0.iter().any(|scope| scope.type_id == type_id) {
                return;
            }
            values.0.push(ScopeValue {
                type_id,
                value: value.clone(),
                eq,
            });
            let values = SharedPropValue::with_value_eq(Rc::new(values), same::<ScopeValues>);
            let prop = (SCOPE_PROP, PropValue::Shared(values));
            let props = &mut Rc::make_mut(element).props;
            match known {
                Some(index) => props[index] = prop,
                None => props.push(prop),
            }
        }
        RsxNode::Fragment(fragment) => {
            for child in &mut Rc::make_mut(fragment).children {
                mark(child, type_id, value, eq);
            }
        }
        RsxNode::Text(_)
        | RsxNode::Component(_)
        | RsxNode::Provider(_)
        | RsxNode::ErrorBoundary(_) => {}
    }
}
