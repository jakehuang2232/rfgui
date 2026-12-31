use std::any::Any;

use super::{Color, ColorLike, OklchColor};

/// A color its owner keeps: in place if it is a [`Color`], as nearly all
/// are, and allocated if it is any other [`ColorLike`].
pub(crate) enum StoredColor {
    Plain(Color),
    Custom(Box<dyn ColorLike>),
}

impl StoredColor {
    pub(crate) fn new<T: ColorLike + 'static>(color: T) -> Self {
        match (&color as &dyn Any).downcast_ref::<Color>() {
            Some(&color) => Self::Plain(color),
            None => Self::Custom(Box::new(color)),
        }
    }

    fn get(&self) -> &dyn ColorLike {
        match self {
            Self::Plain(color) => color,
            Self::Custom(color) => color.as_ref(),
        }
    }
}

/// A custom color may change on its own, so it equals none.
impl PartialEq for StoredColor {
    fn eq(&self, other: &Self) -> bool {
        matches!((self, other), (Self::Plain(a), Self::Plain(b)) if a == b)
    }
}

impl ColorLike for StoredColor {
    fn is_immutable(&self) -> bool {
        self.get().is_immutable()
    }

    fn box_clone(&self) -> Box<dyn ColorLike> {
        self.get().box_clone()
    }

    fn to_rgba_f32(&self) -> [f32; 4] {
        self.get().to_rgba_f32()
    }

    fn to_rgba_u8(&self) -> [u8; 4] {
        self.get().to_rgba_u8()
    }

    fn to_color(&self) -> Color {
        self.get().to_color()
    }

    fn as_oklch(&self) -> Option<&OklchColor> {
        self.get().as_oklch()
    }
}
