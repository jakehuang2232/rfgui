use super::slot::ResourceType;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureDesc {
    exact_extent: bool,
    width: u32,
    height: u32,
    origin_x: u32,
    origin_y: u32,
    label: Option<String>,
    format: wgpu::TextureFormat,
    dimension: wgpu::TextureDimension,
    usage: wgpu::TextureUsages,
    sample_count: u32,
    /// Physical pixels per logical pixel drawn into this texture, when it
    /// differs from the viewport's, as a raster at its displayed resolution.
    raster_scale_bits: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureHandle(pub(crate) u32);

#[derive(Clone, Copy)]
pub struct TextureResource;

impl ResourceType for TextureResource {
    type Handle = TextureHandle;
}

impl TextureDesc {
    pub fn new(
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        dimension: wgpu::TextureDimension,
    ) -> Self {
        Self {
            exact_extent: false,
            width,
            height,
            origin_x: 0,
            origin_y: 0,
            label: None,
            format,
            dimension,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            sample_count: 1,
            raster_scale_bits: None,
        }
    }

    /// Draws into this texture at `scale` physical pixels per logical pixel.
    pub(crate) fn with_raster_scale(mut self, scale: f32) -> Self {
        self.raster_scale_bits = Some(scale.to_bits());
        self
    }

    /// The scale drawing into this texture uses, if not the viewport's.
    pub(crate) fn raster_scale(&self) -> Option<f32> {
        self.raster_scale_bits.map(f32::from_bits)
    }

    /// Allocates this texture at exactly its size, never rounded up.
    ///
    /// A transient texture is otherwise allocated at the next power of two in
    /// each dimension, and a pass drawing in clip space would cover the whole
    /// allocation instead of the content. Exact textures share fewer pool
    /// entries. Included in descriptor and cache equality.
    pub fn with_exact_extent(mut self) -> Self {
        self.exact_extent = true;
        self
    }
    pub(crate) fn requires_exact_extent(&self) -> bool {
        self.exact_extent
    }

    pub fn with_usage(mut self, usage: wgpu::TextureUsages) -> Self {
        self.usage = usage;
        self
    }

    pub fn with_origin(mut self, origin_x: u32, origin_y: u32) -> Self {
        self.origin_x = origin_x;
        self.origin_y = origin_y;
        self
    }

    pub fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = width.max(1);
        self.height = height.max(1);
        self
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_sample_count(mut self, sample_count: u32) -> Self {
        self.sample_count = sample_count.max(1);
        self
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn origin(&self) -> (u32, u32) {
        (self.origin_x, self.origin_y)
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub fn dimension(&self) -> wgpu::TextureDimension {
        self.dimension
    }

    pub fn usage(&self) -> wgpu::TextureUsages {
        self.usage
    }

    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }
}
