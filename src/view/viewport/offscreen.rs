//! Running an app without a window: its time, and pictures of it.

use super::graphics::Graphics;
use super::{SurfaceAlpha, Viewport};
use crate::platform::ImageData;
use crate::time::{Duration, Instant};
use std::fmt;

/// Why there is no picture of a viewport.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureError {
    /// The viewport draws to a window.
    HasWindow,
    /// There is no GPU, or it does not start.
    NoGraphics(String),
    /// The GPU draws at most this many pixels in each direction.
    TooLarge(u32),
    /// Nothing was rendered yet, or drawing it failed. Standard error says
    /// what went wrong with the GPU.
    NotDrawn,
}

impl fmt::Display for PictureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HasWindow => f.write_str("the viewport draws to a window"),
            Self::NoGraphics(reason) => write!(f, "no graphics: {reason}"),
            Self::TooLarge(limit) => {
                write!(f, "the GPU draws at most {limit} pixels in each direction")
            }
            Self::NotDrawn => f.write_str("nothing was drawn"),
        }
    }
}

impl std::error::Error for PictureError {}

impl Viewport {
    /// What a display usually takes.
    const FRAME: Duration = Duration::from_nanos(16_666_667);
    const DRAW_ATTEMPTS: usize = 3;
    const LONGEST_LOAD: Duration = Duration::from_secs(10);

    /// The time that this viewport goes by, for the timestamps of events that
    /// a test makes up. It is the real one until [`advance`](Self::advance)
    /// is called.
    pub fn now(&self) -> Instant {
        self.runtime.now()
    }

    /// Lets this much time pass at once, for a viewport without a window. From
    /// the first call on, the time of this viewport stands still except here.
    ///
    /// Renders the frames that a display would show in that time, and one at
    /// its end. Animations and timers do what they would have done, however
    /// long they go on. Zero renders what has changed.
    ///
    /// Images and SVGs that are loading take none of that time: this waits for
    /// them. It does not wait for threads of the app.
    pub fn advance(&mut self, by: Duration) {
        let mut now = self.now();
        let end = now + by;
        loop {
            self.runtime.stop_clock_at(now);
            self.redraw_was_requested = false;
            self.run_own_timers();
            self.render_again();
            while self.wait_for_resources() {
                self.render_again();
            }
            if now >= end {
                return;
            }
            let frame = now + Self::FRAME;
            let mut next = end;
            if self.redraw_was_requested || self.runtime.wants_frame() {
                next = next.min(frame);
            }
            if let Some(timer) = self.runtime.next_timer() {
                // One that is due again at once waits for the next frame.
                next = next.min(if timer > now { timer } else { frame });
            }
            now = next;
        }
    }

    /// A picture of what the app shows now, for a viewport without a window.
    /// It has the size in pixels that [`set_size`](Self::set_size) sets.
    ///
    /// The first call starts the graphics API. Waits for the images and SVGs
    /// that are loading. Something that fades in is not to be seen before
    /// [`advance`](Self::advance) has let the time for that pass.
    pub fn picture(&mut self) -> Result<ImageData, PictureError> {
        if self.gpu.window.is_some() || self.has_early_graphics() {
            return Err(PictureError::HasWindow);
        }
        self.start_offscreen_graphics()?;
        let config = &self.gpu.surface_config;
        let (width, height) = self.pending_size.unwrap_or((config.width, config.height));
        let limit = self.max_texture_dimension_2d();
        if width.max(height) > limit {
            return Err(PictureError::TooLarge(limit));
        }
        self.draw_picture()?;
        while self.wait_for_resources() {
            self.draw_picture()?;
        }
        self.read_picture().ok_or(PictureError::NotDrawn)
    }

    fn start_offscreen_graphics(&mut self) -> Result<(), PictureError> {
        if self.gpu.device.is_some() {
            return Ok(());
        }
        let graphics =
            Graphics::start_offscreen(self.gpu.settings).map_err(PictureError::NoGraphics)?;
        // What `ImageData` holds.
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        self.gpu.surface_config.format = format;
        self.gpu.surface_target_format = format;
        self.gpu.output.reset(format, false);
        self.gpu.surface_alpha = SurfaceAlpha::Straight;
        self.take_pending_size();
        self.use_graphics(graphics);
        Ok(())
    }

    fn draw_picture(&mut self) -> Result<(), PictureError> {
        for _ in 0..Self::DRAW_ATTEMPTS {
            self.frame.render_required = true;
            self.frame.draws_picture = true;
            self.render_again();
            self.frame.draws_picture = false;
            let Some(device) = &self.gpu.device else {
                break;
            };
            if !self.frame.render_required {
                return Ok(());
            }
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        Err(PictureError::NotDrawn)
    }

    fn read_picture(&self) -> Option<ImageData> {
        let device = self.gpu.device.as_ref()?;
        let texture = self.frame.offscreen_texture.as_ref()?;
        let row = texture.width() * 4;
        let padded_row = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Picture"),
            size: u64::from(padded_row) * u64::from(texture.height()),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.gpu.queue.as_ref()?.submit([encoder.finish()]);
        let (sender, mapped) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        mapped.try_recv().ok()?.ok()?;
        let data = buffer.get_mapped_range(..).ok()?;
        let pixels: Vec<u8> = data
            .chunks_exact(padded_row as usize)
            .flat_map(|padded| &padded[..row as usize])
            .copied()
            .collect();
        ImageData::new(texture.width(), texture.height(), pixels)
    }

    /// The next frame of the app, or of the tree that a host without one
    /// rendered last.
    fn render_again(&mut self) {
        match self.scene.last_rsx_root.clone() {
            Some(root) if self.app.is_none() => {
                let _ = self.render_rsx(&root);
            }
            _ => {
                self.render_frame();
            }
        }
    }

    fn run_own_timers(&self) {
        let _runtime = self.runtime.enter();
        crate::ui::run_due_timers(self.runtime.now());
    }

    /// Waits for what the last frame found loading. Whether there is something
    /// new to show.
    fn wait_for_resources(&mut self) -> bool {
        if !self.resource_redraw.loading() {
            return false;
        }
        let longest = if std::mem::take(&mut self.stopped_waiting) {
            Duration::ZERO
        } else {
            Self::LONGEST_LOAD
        };
        let start = Instant::now();
        while !self.resource_redraw.dirty() {
            if start.elapsed() >= longest {
                // Not again for each frame.
                self.stopped_waiting = true;
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
            // A loader of the app may answer from here.
            self.run_own_timers();
        }
        true
    }
}

#[cfg(test)]
mod tests;
