use super::*;
use std::rc::Rc;

/// Autoref dispatch is resolved at the macro call site, where concrete field
/// types (or the declared generic bounds) are known. No extra props bounds.
#[doc(hidden)]
pub struct MemoCompare<'a, T>(pub &'a T);

#[doc(hidden)]
pub trait MemoCompareValue<T> {
    fn memo_eq(self, other: &T) -> bool;
}
impl<T: PartialEq> MemoCompareValue<T> for &&MemoCompare<'_, T> {
    fn memo_eq(self, other: &T) -> bool {
        self.0 == other
    }
}
impl<T> MemoCompareValue<T> for &MemoCompare<'_, T> {
    fn memo_eq(self, _other: &T) -> bool {
        false
    }
}

#[derive(Clone)]
struct MemoInput(Rc<ComponentNodeInner>);
impl PartialEq for MemoInput {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (&self.0, &other.0);
        if a.type_id != b.type_id
            || a.identity != b.identity
            || a.key != b.key
            || a.children.len() != b.children.len()
        {
            return false;
        }
        // Children are independent inputs. Do not recursively compare a new
        // lazy tree: unchanged shared children or equal text are sufficient.
        if !a.children.iter().zip(&b.children).all(same_child) {
            return false;
        }
        a.props_eq(b)
    }
}

/// Whether two children are one node, or copies of one. `rsx!` copies a node
/// that is in use elsewhere to note where it has it, so what such a node holds
/// is compared too, one level down.
fn same_child((a, b): (&RsxNode, &RsxNode)) -> bool {
    if RsxNode::ptr_eq(a, b) {
        return true;
    }
    if a.identity() != b.identity() || a.identity().source_place() != b.identity().source_place() {
        return false;
    }
    let same_nodes = |a: &[RsxNode], b: &[RsxNode]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| RsxNode::ptr_eq(a, b))
    };
    match (a, b) {
        (RsxNode::Text(a), RsxNode::Text(b)) => a == b,
        (RsxNode::Element(a), RsxNode::Element(b)) => {
            same_nodes(&a.children, &b.children)
                && a.tag == b.tag
                && a.tag_descriptor == b.tag_descriptor
                && a.props == b.props
        }
        (RsxNode::Fragment(a), RsxNode::Fragment(b)) => same_nodes(&a.children, &b.children),
        (RsxNode::Component(a), RsxNode::Component(b)) => {
            same_nodes(&a.children, &b.children) && a.shares_props(b)
        }
        (RsxNode::Provider(a), RsxNode::Provider(b)) => {
            a.type_id == b.type_id
                && Rc::ptr_eq(&a.value, &b.value)
                && RsxNode::ptr_eq(&a.child, &b.child)
        }
        (RsxNode::ErrorBoundary(a), RsxNode::ErrorBoundary(b)) => {
            Rc::ptr_eq(&a.on_error, &b.on_error) && RsxNode::ptr_eq(&a.child, &b.child)
        }
        _ => false,
    }
}

pub(super) fn render_deferred(inner: Rc<ComponentNodeInner>, place: Place) -> RsxNode {
    with_component_key(inner.key, || {
        if inner.is_memoized() {
            crate::ui::state::render_memoized_component_by_type_id(
                inner.tag_type_id(),
                place,
                MemoInput(inner),
                |input| render_resolved(input.0.clone()),
            )
        } else {
            // An explicitly volatile descendant must not be hidden by an
            // otherwise reusable ancestor's resolved output cache.
            crate::ui::state::record_volatile_render();
            crate::ui::state::render_component_by_type_id(inner.tag_type_id(), place, || {
                render_resolved(inner)
            })
        }
    })
}

fn render_resolved(mut inner: Rc<ComponentNodeInner>) -> RsxNode {
    crate::ui::work_profile::count(|p| p.component_renders += 1);
    // The node keeps its props and render borrows them, so a node the memo
    // cache shares renders without a copy. Children move unless shared.
    let children = match Rc::get_mut(&mut inner) {
        Some(unique) => std::mem::take(&mut unique.children),
        None => inner.children.clone(),
    };
    let rendered = inner.render(children);
    let mut walked = unwrap_components(rendered);
    walked.set_identity(inner.identity);
    if let RsxNode::Element(el) = &mut walked {
        let inner_builder = el.tag_descriptor.and_then(|d| d.host_builder);
        Rc::make_mut(el).tag_descriptor = Some(RsxTagDescriptor {
            type_id: inner.tag_type_id(),
            type_name: inner.identity.invocation_type,
            host_builder: inner_builder,
        });
    }
    walked
}

#[cfg(test)]
mod tests;
