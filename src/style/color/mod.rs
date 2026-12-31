#![allow(missing_docs)]

//! Typed color APIs used throughout parsed style, computed style, and rendering.

use std::num::NonZeroU16;

use once_cell::sync::Lazy;

mod hex_color;
pub(crate) mod highlights;
mod oklch_color;
mod stored_color;

pub use hex_color::*;
pub use oklch_color::*;
pub(crate) use stored_color::StoredColor;

/// A color value. The colors that sRGB has are packed sRGBA; those that it does
/// not have, such as most of the vivid ones of Display P3, keep what they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color(Channels);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Channels {
    Srgb([u8; 4]),
    /// In units of 1 / [`WIDE_ONE`].
    Wide {
        /// Encoded as sRGB encodes it, but on below 0 and above 1.
        rgb: [i16; 3],
        /// Without any, the packed color does. Never being 0, it also tells
        /// the two apart, which keeps a color at 8 bytes.
        alpha: NonZeroU16,
    },
}

const WIDE_ONE: i16 = 1 << 13;

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(Channels::Srgb([r, g, b, a]))
    }

    /// A color of Display P3, with channels from 0 to 1 as design tools and
    /// `color(display-p3 r g b)` of CSS give them. On a screen that supports HDR,
    /// a window that shows one sRGB does not have puts out 16-bit color.
    /// Elsewhere it is shown as the nearest one of sRGB.
    pub fn display_p3(r: f32, g: f32, b: f32) -> Self {
        Self::display_p3a(r, g, b, 1.0)
    }

    /// [`display_p3`](Self::display_p3) with an alpha from 0 to 1.
    pub fn display_p3a(r: f32, g: f32, b: f32, a: f32) -> Self {
        let linear = [r, g, b].map(|channel| srgb_to_linear_f32(channel.clamp(0.0, 1.0)));
        let [r, g, b] = display_p3_to_srgb(linear);
        Self::from_linear([r, g, b, a])
    }

    /// From linear sRGB.
    pub(crate) fn from_linear(rgba: [f32; 4]) -> Self {
        if !exceeds_srgb(rgba) {
            return Self(Channels::Srgb(linear_to_rgba_u8(rgba)));
        }
        let [r, g, b, a] = rgba;
        let one = f32::from(WIDE_ONE);
        let encoded = |channel: f32| (encode_signed(channel) * one).round() as i16;
        let alpha = (a.clamp(0.0, 1.0) * one).round() as u16;
        Self(Channels::Wide {
            rgb: [encoded(r), encoded(g), encoded(b)],
            alpha: NonZeroU16::new(alpha).unwrap_or(NonZeroU16::MIN),
        })
    }

    /// The same color with an alpha from 0 to 255.
    pub const fn with_alpha(self, alpha: u8) -> Self {
        let wide_alpha = (alpha as u32 * WIDE_ONE as u32 + 127) / 255;
        match (self.0, NonZeroU16::new(wide_alpha as u16)) {
            (Channels::Wide { rgb, .. }, Some(alpha)) => Self(Channels::Wide { rgb, alpha }),
            _ => {
                let [r, g, b, _] = self.to_rgba_u8();
                Self::rgba(r, g, b, alpha)
            }
        }
    }

    /// The color as sRGB has it, or the nearest one that sRGB has.
    pub const fn to_rgba_u8(self) -> [u8; 4] {
        const fn channel(value: i16) -> u8 {
            let one = WIDE_ONE as i32;
            let value = (value as i32 * 255 + one / 2) / one;
            if value < 0 {
                0
            } else if value > 255 {
                255
            } else {
                value as u8
            }
        }
        match self.0 {
            Channels::Srgb(rgba) => rgba,
            Channels::Wide {
                rgb: [r, g, b],
                alpha,
            } => [
                channel(r),
                channel(g),
                channel(b),
                channel(alpha.get() as i16),
            ],
        }
    }

    pub fn hex(raw: &str) -> HexColor<'_> {
        HexColor::new(raw)
    }

    pub fn transparent() -> Self {
        Self::rgba(0, 0, 0, 0)
    }
}

/// Encodes a linear channel, on both sides of 0.
fn encode_signed(linear: f32) -> f32 {
    linear_to_srgb_f32(linear.abs()).copysign(linear)
}

fn linear_to_rgba_u8([r, g, b, a]: [f32; 4]) -> [u8; 4] {
    let channel = |value: f32| (linear_to_srgb_f32(value.clamp(0.0, 1.0)) * 255.0).round() as u8;
    let alpha = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    [channel(r), channel(g), channel(b), alpha]
}

/// Whether a linear color can be drawn. Below 0 and above 1 are the colors that
/// sRGB does not have.
pub(crate) fn is_drawable(&[r, g, b, a]: &[f32; 4]) -> bool {
    // Looks at every channel, which takes less than stopping at a bad one.
    r.is_finite() & g.is_finite() & b.is_finite() & (a >= 0.0) & (a <= 1.0)
}

/// Whether 8-bit sRGB does not have this linear color: the nearest one it has
/// is more than half a step away. A transparent color shows nothing.
pub(crate) fn exceeds_srgb([r, g, b, a]: [f32; 4]) -> bool {
    // Half a step below black, and half a step above white.
    const RANGE: std::ops::RangeInclusive<f32> = -0.000_152..=1.004_5;
    let outside = |channel: f32| channel < *RANGE.start() || channel > *RANGE.end();
    a > 0.0 && [r, g, b].into_iter().any(outside)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StyleColor {
    Srgb(Color),
    Oklch(OklchColor),
}

impl StyleColor {
    pub fn to_color(&self) -> Color {
        ColorLike::to_color(self)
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
        match self.as_oklch() {
            Some(oklch) => StyleColor::Oklch(*oklch),
            None => StyleColor::Srgb(self.to_color()),
        }
    }
    /// The color as a plain value.
    fn to_color(&self) -> Color {
        let linear = self.to_rgba_f32();
        if exceeds_srgb(linear) {
            return Color::from_linear(linear);
        }
        let [r, g, b, a] = self.to_rgba_u8();
        Color::rgba(r, g, b, a)
    }
    /// The nearest color that 8-bit sRGB has.
    fn to_rgba_u8(&self) -> [u8; 4] {
        linear_to_rgba_u8(self.to_rgba_f32())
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

    fn to_color(&self) -> Color {
        (**self).to_color()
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
        match self.0 {
            Channels::Srgb([r, g, b, a]) => [
                srgb_to_linear(r),
                srgb_to_linear(g),
                srgb_to_linear(b),
                a as f32 / 255.0,
            ],
            Channels::Wide { rgb, alpha } => {
                let one = f32::from(WIDE_ONE);
                let [r, g, b] = rgb.map(|channel| {
                    let encoded = f32::from(channel) / one;
                    srgb_to_linear_f32(encoded.abs()).copysign(encoded)
                });
                [r, g, b, f32::from(alpha.get()) / one]
            }
        }
    }

    fn to_color(&self) -> Color {
        *self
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
        self.to_color()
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

#[cfg(test)]
mod tests;
