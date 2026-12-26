#![allow(missing_docs)]

//! Background value types used by the typed style system.

use crate::style::color::{Color, ColorLike, HexColor, OklchColor, StyleColor};
use crate::style::gradient::{ConicBuilder, Gradient, LinearBuilder, RadialBuilder};

/// A typed background declaration — accepts either a solid color or a gradient.
#[derive(Clone)]
#[non_exhaustive]
pub enum Background {
    Color(StyleColor),
    Gradient(Gradient),
}

impl From<Gradient> for Background {
    fn from(value: Gradient) -> Self {
        Self::Gradient(value)
    }
}

impl From<LinearBuilder> for Background {
    fn from(value: LinearBuilder) -> Self {
        Self::Gradient(value.build())
    }
}

impl From<RadialBuilder> for Background {
    fn from(value: RadialBuilder) -> Self {
        Self::Gradient(value.build())
    }
}

impl From<ConicBuilder> for Background {
    fn from(value: ConicBuilder) -> Self {
        Self::Gradient(value.build())
    }
}

impl From<Box<dyn ColorLike>> for Background {
    fn from(value: Box<dyn ColorLike>) -> Self {
        Self::Color(value.to_style_color())
    }
}

impl From<Color> for Background {
    fn from(value: Color) -> Self {
        Self::Color(value.into())
    }
}

impl From<OklchColor> for Background {
    fn from(value: OklchColor) -> Self {
        Self::Color(value.into())
    }
}

impl From<HexColor<'_>> for Background {
    fn from(value: HexColor<'_>) -> Self {
        Self::Color(value.into())
    }
}

impl From<&str> for Background {
    fn from(value: &str) -> Self {
        Color::hex(value).into()
    }
}

impl From<String> for Background {
    fn from(value: String) -> Self {
        value.as_str().into()
    }
}
