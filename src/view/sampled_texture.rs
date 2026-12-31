use crate::style::color::highlights::Highlights;
use crate::view::{ImageColors, ImageSampling, PixelFormat};
use std::num::NonZeroU64;
use std::sync::Arc;

/// Stable identity of an image registry entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ImageAssetId(NonZeroU64);

impl ImageAssetId {
    pub(super) const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }

    #[cfg(test)]
    pub(crate) const fn for_test(raw: u64) -> Self {
        match Self::new(raw) {
            Some(id) => id,
            None => panic!("ImageAssetId must be non-zero"),
        }
    }
}

/// Stable identity of an SVG raster registry entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SvgRasterAssetId(NonZeroU64);

impl SvgRasterAssetId {
    pub(super) const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }

    #[cfg(test)]
    pub(crate) const fn for_test(raw: u64) -> Self {
        match Self::new(raw) {
            Some(id) => id,
            None => panic!("SvgRasterAssetId must be non-zero"),
        }
    }
}

/// GPU cache key. The enum discriminant keeps Image and SVG raster namespaces
/// distinct even when their registry-local numeric IDs are equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SampledTextureId {
    Image(ImageAssetId),
    SvgRaster(SvgRasterAssetId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampledTextureAlphaMode {
    Straight,
}

/// Immutable, owning CPU-side upload truth carried by a render pass.
///
/// A Viewport may outlive or reset its GPU cache independently of the global
/// asset registries, so execute must never rely on a registry-global
/// "already uploaded" bit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SampledTextureUpload {
    pub(crate) id: SampledTextureId,
    pub(crate) generation: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: PixelFormat,
    pub(crate) alpha_mode: SampledTextureAlphaMode,
    pub(crate) pixels: Arc<[u8]>,
    pub(crate) sampling: ImageSampling,
    pub(crate) colors: ImageColors,
    /// How many times as bright as white its brightest part is, if it has
    /// colors that sRGB does not have.
    pub(crate) peak: Option<f32>,
}

impl SampledTextureUpload {
    pub(crate) fn extent(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether it can show colors that sRGB does not have.
    pub(crate) fn exceeds_srgb(&self) -> bool {
        self.peak.is_some() && self.colors != ImageColors::Srgb
    }

    /// What to do for a target that shows nothing brighter than `limit`.
    pub(crate) fn highlights(&self, limit: f32) -> Option<Highlights> {
        let limit = match self.colors {
            ImageColors::Srgb => 1.0,
            ImageColors::Full => limit,
        };
        Highlights::new(self.peak?, limit)
    }

    pub(crate) fn validate(&self) -> Option<ValidatedUpload> {
        if self.generation == 0 || self.width == 0 || self.height == 0 {
            return None;
        }
        let bytes_per_row = self.width.checked_mul(self.format.bytes_per_pixel())?;
        let expected_len = (bytes_per_row as usize).checked_mul(self.height as usize)?;
        (self.pixels.len() == expected_len).then_some(ValidatedUpload {
            width: self.width,
            height: self.height,
            bytes_per_row,
        })
    }
}

pub(crate) struct ValidatedUpload {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes_per_row: u32,
}

#[cfg(test)]
mod tests;
