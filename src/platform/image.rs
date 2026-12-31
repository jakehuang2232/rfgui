#[cfg(feature = "image-codecs")]
use crate::platform::image_decode::{KeptColors, decode};
use crate::view::ImageSource;
#[cfg(feature = "image-codecs")]
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use std::fmt;
use std::sync::Arc;

/// The pixels of a picture that came from the clipboard or goes there.
/// [`ImageSource`] takes one, to show it.
#[derive(Clone, PartialEq, Eq)]
pub struct ImageData {
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
}

impl ImageData {
    /// Rows from the top, each pixel as red, green, blue and alpha in sRGB.
    /// The alpha is not multiplied into the colors. `None` if the number of
    /// bytes does not fit the size.
    pub fn new(width: u32, height: u32, pixels: impl Into<Arc<[u8]>>) -> Option<Self> {
        let pixels = pixels.into();
        let bytes = u64::from(width) * u64::from(height) * 4;
        (bytes > 0 && bytes == pixels.len() as u64).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    /// Reads a PNG, a JPEG or any other format that the `image` crate was
    /// built with, and converts its colors to sRGB if it has a profile. Needs
    /// the `image-codecs` feature.
    #[cfg(feature = "image-codecs")]
    pub fn decode(file: &[u8]) -> Option<Self> {
        let image = decode(file, None, KeptColors::Srgb).ok()?;
        Self::new(image.width, image.height, image.pixels)
    }

    /// Needs the `image-codecs` feature.
    #[cfg(feature = "image-codecs")]
    pub fn to_png(&self) -> Vec<u8> {
        let mut file = Vec::new();
        PngEncoder::new(&mut file)
            .write_image(
                &self.pixels,
                self.width,
                self.height,
                ExtendedColorType::Rgba8,
            )
            .expect("the size matches the pixels, and memory takes them");
        file
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

impl fmt::Debug for ImageData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ImageData({} x {})", self.width, self.height)
    }
}

impl From<ImageData> for ImageSource {
    fn from(image: ImageData) -> Self {
        Self::Rgba {
            width: image.width,
            height: image.height,
            pixels: image.pixels,
        }
    }
}

#[cfg(test)]
mod tests;
