//! Input modality, keyboard defaults and paint-only focus decorations.
use super::{IntoPropValue, PropValue, SharedPropValue};
use crate::style::Color;
use std::rc::Rc;

/// Most recent deliberate interaction in one viewport. Programmatic focus
/// inherits it, including when a callback redirects a keyboard request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputModality {
    #[default]
    Unspecified,
    Pointer,
    Keyboard,
}

/// Default click behavior for a focused element. Focusability is independent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardActivation {
    /// Enter on press, Space on release. Ignore auto-repeat.
    Button,
    /// Space on release only, for checkable controls.
    Space,
    /// Enter or Space on press and on each host auto-repeat.
    RepeatButton,
}

/// One sequential stop per group. Direct focus moves the stop to that item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RovingFocus {
    /// Own descendant items up to the next group or item boundary.
    Group,
    /// Keep independent controls in this subtree out of the enclosing group.
    Boundary,
    /// An item that may receive focus within the nearest group.
    Item,
    /// Initial stop if enabled, until an item receives focus.
    Preferred,
}

pub(super) fn interaction_prop<T: PartialEq + 'static>(value: T) -> PropValue {
    PropValue::Shared(SharedPropValue::with_value_eq(Rc::new(value), |a, b| {
        matches!((a.downcast_ref::<T>(), b.downcast_ref::<T>()),
            (Some(left), Some(right)) if left == right)
    }))
}

impl IntoPropValue for KeyboardActivation {
    fn into_prop_value(self) -> PropValue {
        interaction_prop(self)
    }
}

impl IntoPropValue for RovingFocus {
    fn into_prop_value(self) -> PropValue {
        interaction_prop(self)
    }
}

/// Outline in logical pixels. Text inputs draw it outside the content,
/// other hosts draw it inside. A zero width disables this decoration.
/// The outline never changes layout, hit testing, or the scroll extent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusRing {
    pub color: Color,
    pub width: u8,
}

impl FocusRing {
    pub const fn new(color: Color, width: u8) -> Self {
        Self { color, width }
    }

    pub const NONE: Self = Self::new(Color::rgba(0, 0, 0, 0), 0);
}

impl Default for FocusRing {
    fn default() -> Self {
        Self::new(Color::rgb(37, 99, 235), 2)
    }
}

impl IntoPropValue for FocusRing {
    fn into_prop_value(self) -> PropValue {
        interaction_prop(self)
    }
}

impl From<FocusRing> for PropValue {
    fn from(ring: FocusRing) -> Self {
        ring.into_prop_value()
    }
}
