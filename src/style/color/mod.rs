#![allow(missing_docs)]

//! Typed color APIs used throughout parsed style, computed style, and rendering.

use once_cell::sync::Lazy;

mod hex_color;
mod oklch_color;
mod stored_color;

pub use hex_color::*;
pub use oklch_color::*;
pub(crate) use stored_color::StoredColor;

/// A packed sRGBA color value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn to_rgba_u8(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub fn hex(raw: &str) -> HexColor<'_> {
        HexColor::new(raw)
    }

    pub fn transparent() -> Self {
        Self::rgba(0, 0, 0, 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StyleColor {
    Srgb(Color),
    Oklch(OklchColor),
}

impl StyleColor {
    pub fn to_color(&self) -> Color {
        let [r, g, b, a] = self.to_rgba_u8();
        Color::rgba(r, g, b, a)
    }
}

/// A trait implemented by color values that can be resolved into RGBA output.
pub trait ColorLike {
    /// Whether every color conversion is a pure function of this value's
    /// owned storage. Return false for interior-mutable or externally backed
    /// colors. A true result permits observation reuse until mutable access
    /// to the containing component; the guarantee must hold for its lifetime.
    fn is_immutable(&self) -> bool {
        false
    }
    fn box_clone(&self) -> Box<dyn ColorLike>;
    fn to_rgba_f32(&self) -> [f32; 4];
    fn as_oklch(&self) -> Option<&OklchColor> {
        None
    }
    fn to_style_color(&self) -> StyleColor {
        if let Some(oklch) = self.as_oklch() {
            StyleColor::Oklch(oklch.clone())
        } else {
            let [r, g, b, a] = self.to_rgba_u8();
            StyleColor::Srgb(Color::rgba(r, g, b, a))
        }
    }
    fn to_rgba_u8(&self) -> [u8; 4] {
        let rgba_f32 = self.to_rgba_f32();
        [
            (linear_to_srgb_f32(rgba_f32[0].clamp(0.0, 1.0)) * 255.0).round() as u8,
            (linear_to_srgb_f32(rgba_f32[1].clamp(0.0, 1.0)) * 255.0).round() as u8,
            (linear_to_srgb_f32(rgba_f32[2].clamp(0.0, 1.0)) * 255.0).round() as u8,
            (rgba_f32[3].clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }
    fn to_wgpu_color(&self) -> wgpu::Color {
        let rgba = self.to_rgba_f32();
        wgpu::Color {
            r: rgba[0] as f64,
            g: rgba[1] as f64,
            b: rgba[2] as f64,
            a: rgba[3] as f64,
        }
    }

    fn is_transparent(&self) -> bool {
        self.to_rgba_u8()[3] != 255
    }
}

impl Clone for Box<dyn ColorLike> {
    fn clone(&self) -> Self {
        self.box_clone()
    }
}

impl ColorLike for Box<dyn ColorLike> {
    fn is_immutable(&self) -> bool {
        (**self).is_immutable()
    }
    fn box_clone(&self) -> Box<dyn ColorLike> {
        (**self).box_clone()
    }

    fn to_rgba_f32(&self) -> [f32; 4] {
        (**self).to_rgba_f32()
    }

    fn to_rgba_u8(&self) -> [u8; 4] {
        (**self).to_rgba_u8()
    }

    fn as_oklch(&self) -> Option<&OklchColor> {
        (**self).as_oklch()
    }
}

impl ColorLike for Color {
    fn is_immutable(&self) -> bool {
        true
    }
    fn box_clone(&self) -> Box<dyn ColorLike> {
        Box::new(*self)
    }

    fn to_rgba_f32(&self) -> [f32; 4] {
        [
            srgb_to_linear(self.r),
            srgb_to_linear(self.g),
            srgb_to_linear(self.b),
            self.a as f32 / 255.0,
        ]
    }

    /// The channels as they are: the way through linear light and back gives
    /// the same ones.
    fn to_rgba_u8(&self) -> [u8; 4] {
        Color::to_rgba_u8(*self)
    }
}

impl ColorLike for StyleColor {
    fn is_immutable(&self) -> bool {
        true
    }
    fn box_clone(&self) -> Box<dyn ColorLike> {
        Box::new(self.clone())
    }

    fn to_rgba_f32(&self) -> [f32; 4] {
        match self {
            Self::Srgb(color) => color.to_rgba_f32(),
            Self::Oklch(color) => color.to_rgba_f32(),
        }
    }

    fn to_rgba_u8(&self) -> [u8; 4] {
        match self {
            Self::Srgb(color) => Color::to_rgba_u8(*color),
            Self::Oklch(color) => color.to_rgba_u8(),
        }
    }

    fn as_oklch(&self) -> Option<&OklchColor> {
        match self {
            Self::Oklch(color) => Some(color),
            Self::Srgb(_) => None,
        }
    }

    fn to_style_color(&self) -> StyleColor {
        self.clone()
    }
}

impl Default for Box<dyn ColorLike> {
    fn default() -> Self {
        Box::new(Color::rgb(0, 0, 0))
    }
}

/// Converts a source value into a concrete color representation.
pub trait IntoColor<T> {
    fn into_color(self) -> T;
}

impl IntoColor<Color> for &str {
    fn into_color(self) -> Color {
        let [r, g, b, a] = Color::hex(self).to_rgba_u8();
        Color::rgba(r, g, b, a)
    }
}

impl IntoColor<Color> for String {
    fn into_color(self) -> Color {
        self.as_str().into_color()
    }
}

impl<'a> IntoColor<HexColor<'a>> for &'a str {
    fn into_color(self) -> HexColor<'a> {
        HexColor::new(self)
    }
}

impl IntoColor<HexColor<'static>> for String {
    fn into_color(self) -> HexColor<'static> {
        HexColor::new(self)
    }
}

impl<T> IntoColor<Color> for T
where
    T: ColorLike,
{
    fn into_color(self) -> Color {
        let [r, g, b, a] = self.to_rgba_u8();
        Color::rgba(r, g, b, a)
    }
}

impl From<Color> for StyleColor {
    fn from(value: Color) -> Self {
        Self::Srgb(value)
    }
}

impl From<HexColor<'_>> for StyleColor {
    fn from(value: HexColor<'_>) -> Self {
        Self::Srgb(value.into_color())
    }
}

impl From<OklchColor> for StyleColor {
    fn from(value: OklchColor) -> Self {
        Self::Oklch(value)
    }
}

static SRGB8_TO_LINEAR: Lazy<[f32; 256]> = Lazy::new(|| {
    let mut t = [0.0f32; 256];
    for i in 0..256 {
        let c = i as f32 / 255.0;
        t[i] = if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
    }
    t
});

/// From linear Display P3 to linear sRGB. What sRGB does not have gets parts
/// below 0 or above 1.
pub(crate) fn display_p3_to_srgb([r, g, b]: [f32; 3]) -> [f32; 3] {
    // `texture_composite.wgsl` has the same numbers.
    [
        1.224_940_2 * r - 0.224_940_2 * g,
        -0.042_056_95 * r + 1.042_057 * g,
        -0.019_637_55 * r - 0.078_636_04 * g + 1.098_273_6 * b,
    ]
}

pub fn srgb_to_linear(c: u8) -> f32 {
    SRGB8_TO_LINEAR[c as usize]
}

pub fn srgb_to_linear_f32(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb_f32(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}
