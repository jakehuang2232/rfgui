//! What the window gets to show: 8-bit sRGB, or 16-bit output with room for
//! the colors that sRGB does not have.
//!
//! The rule is the same on every system. The output is 16-bit when the screen
//! supports HDR and something in the frame asks for it. What asks is a color
//! outside of sRGB, whether it is brighter than white or only more colorful.

use super::Viewport;
use crate::app::{ColorConfig, ColorOutput};
use crate::platform::ColorProfile;
use crate::time::{Duration, Instant};
use crate::view::base_component::AnimationFrameRequest;
use crate::view::screen_table::ScreenTable;
use std::sync::Arc;

/// Holds linear sRGB, in which other colors are below 0 or above 1.
const EXTENDED_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The output stays 16-bit until nothing has asked for it for this long. Else
/// it would change all the time while pictures scroll in and out.
const HOLD: Duration = Duration::from_secs(2);

pub(super) struct Output {
    config: ColorConfig,
    /// Whether the surface takes 16-bit output.
    pub can_extend: bool,
    /// Whether it goes to a screen. A picture in a file stays in sRGB.
    pub can_correct: bool,
    is_extended: bool,
    /// The configured format and view formats of 8-bit output, while the
    /// output is 16-bit.
    usual_config: (wgpu::TextureFormat, Vec<wgpu::TextureFormat>),
    /// What 8-bit targets have.
    pub usual_format: wgpu::TextureFormat,
    /// What the output takes for plain white.
    white: f32,
    /// How many times as bright as white anything can get.
    limit: f32,
    /// What the output has to be corrected for, and how. No table if it is fine
    /// as it is.
    corrected_for: Option<ColorProfile>,
    table: Option<Arc<ScreenTable>>,
    /// The first of the last frames that did not ask for 16-bit output.
    quiet_since: Option<Instant>,
    /// Something was drawn on this device. Until then there is nothing to show
    /// while pipelines are built.
    pub has_shown: bool,
}

impl Output {
    pub(super) fn new(usual_format: wgpu::TextureFormat) -> Self {
        Self {
            config: ColorConfig::default(),
            can_extend: false,
            can_correct: false,
            is_extended: false,
            usual_config: (usual_format, Vec::new()),
            usual_format,
            white: 1.,
            limit: 1.,
            corrected_for: None,
            table: None,
            quiet_since: None,
            has_shown: false,
        }
    }

    /// Until when the output stays 16-bit although nothing asks for it.
    fn holds_until(&self) -> Option<Instant> {
        let since = self.quiet_since.filter(|_| self.is_extended);
        since.map(|since| since + HOLD)
    }

    /// For a surface that was just set up with 8-bit output.
    pub(super) fn reset(&mut self, usual_format: wgpu::TextureFormat, can_extend: bool) {
        *self = Self {
            config: self.config,
            can_extend,
            ..Self::new(usual_format)
        };
    }
}

/// Whether a surface takes 16-bit output.
pub(super) fn can_extend(capabilities: &wgpu::SurfaceCapabilities) -> bool {
    capabilities
        .color_spaces(EXTENDED_FORMAT)
        .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR)
}

impl Viewport {
    /// Change how the window puts out colors, from the next frame on.
    pub fn set_color_config(&mut self, config: ColorConfig) {
        if self.gpu.output.config != config {
            self.gpu.output.config = config;
            self.frame.render_required = true;
            self.request_redraw();
        }
    }

    pub fn color_config(&self) -> ColorConfig {
        self.gpu.output.config
    }

    /// The format of targets that show colors sRGB does not have, if they may
    /// have another one than the rest.
    pub(super) fn extended_format(&self) -> Option<wgpu::TextureFormat> {
        self.gpu.output.is_extended.then_some(EXTENDED_FORMAT)
    }

    /// What to multiply the linear colors of a finished frame with.
    pub(super) fn output_white(&self) -> f32 {
        self.gpu.output.white
    }

    /// How to turn the colors of a finished frame into those of the screen.
    pub(super) fn screen_table(&self) -> Option<Arc<ScreenTable>> {
        self.gpu.output.table.clone()
    }

    /// How many times as bright as white the output shows anything.
    pub(crate) fn output_limit(&self) -> f32 {
        self.gpu.output.limit
    }

    /// Settles the output of a frame before anything is added to its graph.
    /// `asks` is whether it shows a color that sRGB does not have.
    pub(super) fn choose_output(&mut self, asks: bool, now: Instant) {
        let screen = self.runtime.host_state().screen.get();
        let output = &mut self.gpu.output;
        let supports = output.can_extend && screen.as_ref().is_some_and(|screen| screen.hdr);
        output.quiet_since = (!asks).then(|| output.quiet_since.unwrap_or(now));
        let extend = supports
            && match output.config.output {
                ColorOutput::Srgb => false,
                ColorOutput::Extended => true,
                ColorOutput::Auto => asks || output.holds_until().is_some_and(|until| now < until),
            };
        let was_extended = output.is_extended;
        if extend != output.is_extended
            && (!extend || !output.has_shown || self.extended_pipelines_are_ready())
        {
            self.set_extended(extend);
        }
        let output = &mut self.gpu.output;
        let (white, limit) = match &screen {
            Some(screen) if output.is_extended => {
                let limit = output.config.max_brightness.unwrap_or(f32::INFINITY);
                (screen.white_level, limit.min(screen.max_brightness).max(1.))
            }
            _ => (1., 1.),
        };
        let changed = (output.white != white, output.limit != limit);
        (output.white, output.limit) = (white, limit);
        if changed != (false, false) {
            self.frame.shown_background = None;
        }
        let profile = screen.and_then(|screen| {
            let corrects = output.can_correct
                && output.usual_format.has_srgb_suffix()
                && output.config.screen_correction
                && !output.is_extended
                && !screen.color_managed;
            screen.color_profile.filter(|_| corrects)
        });
        if output.corrected_for != profile {
            output.table = profile.as_ref().and_then(ScreenTable::new).map(Arc::new);
            self.frame.shown_background = None;
        }
        // Also if they are equal: two that share their bytes compare faster.
        output.corrected_for = profile;
        // With another format, a target is drawn again anyway.
        if changed.1 && output.is_extended && was_extended {
            let targets: Vec<_> = self.frame.scene_targets.held().collect();
            self.distrust_scene_targets(targets.into_iter().map(Into::into), false);
        }
    }

    fn set_extended(&mut self, extended: bool) {
        let gpu = &mut self.gpu;
        let (output, config) = (&mut gpu.output, &mut gpu.surface_config);
        output.is_extended = extended;
        if extended {
            let format = std::mem::replace(&mut config.format, EXTENDED_FORMAT);
            output.usual_config = (format, std::mem::take(&mut config.view_formats));
            config.color_space = wgpu::SurfaceColorSpace::ExtendedSrgbLinear;
            gpu.surface_target_format = EXTENDED_FORMAT;
        } else {
            (config.format, config.view_formats) = output.usual_config.clone();
            config.color_space = wgpu::SurfaceColorSpace::Auto;
            gpu.surface_target_format = output.usual_format;
        }
        gpu.configure_surface();
        self.frame.shown_background = None;
    }

    /// Whether everything drawn so far can be drawn to 16-bit targets without
    /// waiting for a pipeline. If not, a frame follows once more of them are
    /// built.
    #[cfg(not(target_arch = "wasm32"))]
    fn extended_pipelines_are_ready(&self) -> bool {
        let Some(device) = &self.gpu.device else {
            return true;
        };
        let scope = self.render_resource_scope_id();
        let pipelines = crate::view::render_pass::prepare_format(scope, device, EXTENDED_FORMAT);
        let missing = pipelines.iter().find(|pipeline| !pipeline.is_ready());
        if let Some(missing) = missing {
            missing.when_ready(self.resource_redraw.notifier());
        }
        missing.is_none()
    }

    /// They are built in place.
    #[cfg(target_arch = "wasm32")]
    fn extended_pipelines_are_ready(&self) -> bool {
        true
    }

    /// The frame in which the output goes back to 8 bits, unless something
    /// asks for more until then.
    pub(super) fn output_frame_request(&self) -> AnimationFrameRequest {
        let output = &self.gpu.output;
        match output.holds_until() {
            Some(until) if output.config.output == ColorOutput::Auto => {
                AnimationFrameRequest::At(until)
            }
            _ => AnimationFrameRequest::None,
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
