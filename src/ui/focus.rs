//! Input modality and paint-only focus decorations shared by all hosts.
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
        PropValue::Shared(SharedPropValue::with_value_eq(Rc::new(self), |a, b| {
            matches!((a.downcast_ref::<FocusRing>(), b.downcast_ref::<FocusRing>()),
                (Some(left), Some(right)) if left == right)
        }))
    }
}

impl From<FocusRing> for PropValue {
    fn from(ring: FocusRing) -> Self {
        ring.into_prop_value()
    }
}
