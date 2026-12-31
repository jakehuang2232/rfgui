//! What to send to a screen so that it shows the colors of sRGB, where the
//! system does not take care of it.
use crate::platform::ColorProfile;
use half::f16;

/// The numbers for the screen, for colors of sRGB in even steps. Both are as in
/// a picture, and not linear.
pub(crate) struct ScreenTable {
    /// Red changes with every texel, and blue the least.
    texels: Vec<[f16; 4]>,
}

impl ScreenTable {
    /// Steps of each color.
    pub(crate) const SIZE: u32 = 33;

    /// `None` if there is nothing to change, or no way to know: without the
    /// `screen-correction` feature, or if the profile is not one of a screen.
    #[cfg(feature = "screen-correction")]
    pub(crate) fn new(profile: &ColorProfile) -> Option<Self> {
        use moxcms::{DataColorSpace, Layout, TransformOptions};
        let screen = moxcms::ColorProfile::new_from_slice(profile.icc()).ok()?;
        if screen.color_space != DataColorSpace::Rgb {
            return None;
        }
        let step = |index: u32| (index * u32::from(u16::MAX) / (Self::SIZE - 1)) as u16;
        let steps = || (0..Self::SIZE).map(step);
        let colors: Vec<_> = steps()
            .flat_map(|b| steps().flat_map(move |g| steps().map(move |r| [r, g, b, u16::MAX])))
            .collect();
        let mut shown = vec![[0; 4]; colors.len()];
        let (layout, options) = (Layout::Rgba, TransformOptions::default());
        (moxcms::ColorProfile::new_srgb())
            .create_transform_16bit(layout, &screen, layout, options)
            .and_then(|it| it.transform(colors.as_flattened(), shown.as_flattened_mut()))
            .ok()?;
        // Not more than a step of an 8-bit color.
        let mut pairs = colors.as_flattened().iter().zip(shown.as_flattened());
        if pairs.all(|(color, shown)| color.abs_diff(*shown) <= 257) {
            return None;
        }
        let part = |part| f16::from_f32(f32::from(part) / f32::from(u16::MAX));
        Some(Self {
            texels: shown.into_iter().map(|color| color.map(part)).collect(),
        })
    }

    #[cfg(not(feature = "screen-correction"))]
    pub(crate) fn new(_: &ColorProfile) -> Option<Self> {
        None
    }

    pub(crate) fn texture(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        let parts = self.texels.as_flattened().iter();
        let bytes: Vec<_> = parts.flat_map(|part| part.to_le_bytes()).collect();
        let descriptor = wgpu::TextureDescriptor {
            label: Some("Screen Table"),
            size: wgpu::Extent3d {
                width: Self::SIZE,
                height: Self::SIZE,
                depth_or_array_layers: Self::SIZE,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };
        device.create_texture_with_data(queue, &descriptor, Default::default(), &bytes)
    }
}

#[cfg(all(test, feature = "screen-correction"))]
mod tests;
