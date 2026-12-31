/// How a window puts out colors. The defaults suit an app that does nothing
/// about it.
///
/// Give it to a new window with [`AppConfig::colors`](super::AppConfig::colors),
/// and change it later with
/// [`ViewportHandle::set_color_config`](crate::ui::ViewportHandle::set_color_config).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorConfig {
    pub output: ColorOutput,
    /// How many times as bright as white a picture may get, for an app in which
    /// HDR photos should not outshine everything else. The parts that are
    /// brighter are fitted under it, and not cut off. 1 shows nothing brighter
    /// than white, and `None` leaves it to
    /// [`Screen::max_brightness`](crate::platform::Screen::max_brightness).
    ///
    /// It is for `<Image>` and for a
    /// [`GpuPaintSource`](crate::view::gpu_paint::GpuPaintSource) with extended
    /// output.
    pub max_brightness: Option<f32>,
    /// Turns the colors of the window into those of the screen where the system
    /// does not: with a [`Screen`](crate::platform::Screen) that has a
    /// `color_profile` and is not `color_managed`, as on Windows without HDR.
    /// Else a screen with stronger colors than sRGB shows all of them too
    /// strong. It takes some time of the graphics card for each frame. On by
    /// default, and needs the `screen-correction` feature.
    pub screen_correction: bool,
}

impl Default for ColorConfig {
    fn default() -> Self {
        Self {
            output: ColorOutput::default(),
            max_brightness: None,
            screen_correction: true,
        }
    }
}

/// How many colors the output of a window has room for.
///
/// 16-bit output can hold every color, also one that is brighter than white,
/// but takes twice the memory. Only a screen with
/// [`Screen::hdr`](crate::platform::Screen::hdr) gets it. Everywhere else a
/// color that sRGB does not have becomes the nearest one that it has.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColorOutput {
    /// 16-bit while the window shows something with colors that sRGB does not
    /// have, such as a photo in Display P3, and 8-bit otherwise.
    #[default]
    Auto,
    /// Always 8-bit sRGB. Saves memory and power.
    Srgb,
    /// Always 16-bit, so that nothing changes on the screen when such content
    /// comes and goes. For an app that shows pictures.
    Extended,
}
