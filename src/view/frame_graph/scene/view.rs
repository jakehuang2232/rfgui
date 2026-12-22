/// What a frame draws into, and where in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    /// Physical pixels per logical pixel, finite and positive. The resolver
    /// must use the same.
    pub scale: f32,
    /// How far the host moves everything that lands in the root target.
    pub host_offset: [f32; 2],
    /// Clips the root target from outside the scene, in logical pixels.
    pub incoming_scissor: Option<[u32; 4]>,
    /// Of the root target, in physical pixels.
    pub target_size: [u32; 2],
    /// The longest side a texture of the device can have.
    pub max_texture_dimension: u32,
}
