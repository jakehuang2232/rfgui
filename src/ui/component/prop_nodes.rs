//! Components among the nodes an element holds in its props.
//!
//! They render where the element is, so they see its context and keep state
//! like any other component. What the `loading` and `error` of an `<Image>` or
//! `<Svg>` hold is there only while that slot shows, so an `error` component
//! does not run for a picture that loads.
use super::unwrap_components;
use crate::ui::place::Place;
use crate::ui::state::{render_prop, render_prop_host};
use crate::ui::{PropValue, RsxElementNode, RsxNode, SharedPropValue, use_state};
use crate::view::base_component::{RESOURCE_SLOTS_PROP, ResourceSlots, SlotSource};
use std::rc::Rc;

pub(super) fn unwrap(element: &mut RsxElementNode, place: Place) {
    let deferred = |value: &PropValue| matches!(value, PropValue::Node(node) if node.is_deferred());
    if !element.props.iter().any(|(_, value)| deferred(value)) {
        return;
    }
    render_prop_host(place, || {
        let slots = SlotSource::of(element).map(|source| {
            let slots = use_state(|| Rc::new(ResourceSlots::new(source.clone()))).get();
            slots.follow(source);
            slots
        });
        for (name, value) in &mut element.props {
            if !deferred(value) {
                continue;
            }
            let PropValue::Node(node) = value else {
                continue;
            };
            let node = std::mem::replace(node, RsxNode::fragment(Vec::new()));
            if slots.as_ref().is_none_or(|slots| slots.shows(name)) {
                *value = PropValue::Node(render_prop(name, || unwrap_components(node)));
            }
        }
        // The host tells through this which of its slots shows.
        if let Some(slots) = slots {
            let slots = PropValue::Shared(SharedPropValue::new(slots));
            element.props.push((RESOURCE_SLOTS_PROP, slots));
        }
    });
}
