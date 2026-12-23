//! Per-frame text storage for [`Viewport`].
//!
//! Text preparation appends the fragments of each text, the glyph instances
//! of short ones, and one [`TextDrawUniform`], at a dynamic offset, whenever
//! it differs from the one before. A glyph kept here names its fragment in the
//! frame's fragments, so any run of consecutive glyphs can be one draw.
//! Everything flushes once after every pass has prepared. Recording resolves
//! the buffers, so one replaced by a later flush in the same frame is picked
//! up by every draw recorded after it.

use super::frame_streams::{FrameStream, FrameStreamUploader};
use super::*;
use crate::view::render_pass::text_pass::{
    FragmentUniform, TEXT_DRAW_BUFFER_INITIAL_CAPACITY, TEXT_DRAW_UNIFORM_BINDING_SIZE,
    TEXT_FRAGMENT_BUFFER_INITIAL_CAPACITY, TEXT_GLYPH_BUFFER_INITIAL_CAPACITY, TextDrawUniform,
    TextGlyphInstance,
};

pub(super) struct TextGlobalsFrame {
    draws: FrameStream<TextDrawUniform>,
    fragments: FrameStream<FragmentUniform>,
    glyphs: FrameStream<TextGlyphInstance>,
    /// Binds the current buffers for the layout it was made with, so
    /// replacing either buffer clears it.
    bind_group: Option<(wgpu::BindGroupLayout, wgpu::BindGroup)>,
}

impl Default for TextGlobalsFrame {
    fn default() -> Self {
        Self {
            draws: FrameStream::new(
                "Text Draw Uniform Buffer",
                TEXT_DRAW_BUFFER_INITIAL_CAPACITY,
                wgpu::BufferUsages::UNIFORM,
            ),
            fragments: FrameStream::new(
                "Text Fragment Storage Buffer",
                TEXT_FRAGMENT_BUFFER_INITIAL_CAPACITY,
                wgpu::BufferUsages::STORAGE,
            ),
            glyphs: FrameStream::new(
                "Text Glyph Instance Buffer",
                TEXT_GLYPH_BUFFER_INITIAL_CAPACITY,
                wgpu::BufferUsages::VERTEX,
            ),
            bind_group: None,
        }
    }
}

impl Viewport {
    /// Stages the uniform of a text draw and returns the dynamic offset it is
    /// bound at, or `None` past the range one can name.
    pub(crate) fn push_text_draw(&mut self, uniform: TextDrawUniform) -> Option<u32> {
        let draws = &mut self.frame.text_globals.draws.staged;
        if draws.last() != Some(&uniform) {
            draws.push(uniform);
        }
        let offset = (draws.len() - 1) as u64 * FrameStream::<TextDrawUniform>::STRIDE;
        u32::try_from(offset).ok()
    }

    /// Stages the fragments of one text and returns the index of the first.
    pub(crate) fn push_text_fragments(
        &mut self,
        fragments: impl IntoIterator<Item = FragmentUniform>,
    ) -> Option<u32> {
        let staged = &mut self.frame.text_globals.fragments.staged;
        let first = u32::try_from(staged.len()).ok()?;
        staged.extend(fragments);
        Some(first)
    }

    /// Stages glyphs and returns the instances that draw them.
    pub(crate) fn push_text_glyphs(
        &mut self,
        glyphs: impl IntoIterator<Item = TextGlyphInstance>,
    ) -> Option<std::ops::Range<u32>> {
        let staged = &mut self.frame.text_globals.glyphs.staged;
        let first = u32::try_from(staged.len()).ok()?;
        staged.extend(glyphs);
        Some(first..u32::try_from(staged.len()).ok()?)
    }

    /// Uploads the texts staged since the previous flush in this frame,
    /// one copy per buffer, before any graphics pass records.
    pub(crate) fn flush_text_globals_uploads(&mut self) -> bool {
        let frame_number = self.frame.frame_number;
        let text = &mut self.frame.text_globals;
        if text.draws.uploaded == text.draws.staged.len()
            && text.fragments.uploaded == text.fragments.staged.len()
            && text.glyphs.uploaded == text.glyphs.staged.len()
        {
            return true;
        }
        let Some(device) = self.gpu.device.clone() else {
            return false;
        };
        #[cfg(target_arch = "wasm32")]
        let mut uploader = {
            let Some(queue) = self.gpu.queue.as_ref() else {
                return false;
            };
            FrameStreamUploader { queue }
        };
        #[cfg(not(target_arch = "wasm32"))]
        let mut uploader = {
            let Some(frame) = self.frame.frame_state.as_mut() else {
                return false;
            };
            let staging_belt = self
                .gpu
                .upload_staging_belt
                .get_or_insert_with(|| StagingBelt::new(device.clone(), 1024 * 1024));
            FrameStreamUploader {
                staging_belt,
                encoder: &mut frame.encoder,
            }
        };
        let Some(draws_replaced) = text.draws.flush(&device, &mut uploader, frame_number) else {
            return false;
        };
        let Some(fragments_replaced) = text.fragments.flush(&device, &mut uploader, frame_number)
        else {
            return false;
        };
        if draws_replaced || fragments_replaced {
            text.bind_group = None;
        }
        let glyphs = text.glyphs.flush(&device, &mut uploader, frame_number);
        glyphs.is_some()
    }

    /// The buffer holding this frame's glyphs, once they were uploaded.
    pub(crate) fn text_glyph_buffer(&self) -> Option<wgpu::Buffer> {
        let glyphs = self.frame.text_globals.glyphs.buffer.as_ref()?;
        Some(glyphs.buffer.clone())
    }

    /// The bind group exposing this frame's text draw uniforms and fragments
    /// to a text pipeline with `layout`; draws pick theirs by dynamic offset.
    pub(crate) fn text_globals_bind_group(
        &mut self,
        layout: &wgpu::BindGroupLayout,
    ) -> Option<wgpu::BindGroup> {
        let frame_number = self.frame.frame_number;
        let text = &mut self.frame.text_globals;
        if let Some((cached_layout, bind_group)) = &text.bind_group
            && cached_layout == layout
        {
            return Some(bind_group.clone());
        }
        let device = self.gpu.device.as_ref()?;
        let draws = text.draws.buffer.as_ref()?.buffer.clone();
        let fragments = text.fragments.ensure_buffer(device, frame_number);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Text Globals Bind Group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &draws,
                        offset: 0,
                        size: wgpu::BufferSize::new(TEXT_DRAW_UNIFORM_BINDING_SIZE),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: fragments.as_entire_binding(),
                },
            ],
        });
        text.bind_group = Some((layout.clone(), bind_group.clone()));
        Some(bind_group)
    }

    /// Restarts the frame's texts. Buffers persist.
    pub(super) fn reset_text_globals_frame(&mut self) {
        let text = &mut self.frame.text_globals;
        text.draws.restart();
        text.fragments.restart();
        text.glyphs.restart();
    }

    pub(super) fn reclaim_idle_text_globals_buffers(&mut self) {
        let frame_number = self.frame.frame_number;
        let device = self.gpu.device.as_ref();
        let text = &mut self.frame.text_globals;
        let draws_changed = text.draws.reclaim(device, frame_number);
        let fragments_changed = text.fragments.reclaim(device, frame_number);
        text.glyphs.reclaim(device, frame_number);
        if draws_changed || fragments_changed {
            text.bind_group = None;
        }
    }

    pub(super) fn release_text_globals_buffers(&mut self) {
        let text = &mut self.frame.text_globals;
        text.draws.release();
        text.fragments.release();
        text.glyphs.release();
        text.bind_group = None;
    }

    /// The draw uniform, fragment and glyph buffers, once they exist.
    #[cfg(test)]
    pub(crate) fn text_globals_buffers_for_test(&self) -> Option<[wgpu::Buffer; 3]> {
        let text = &self.frame.text_globals;
        Some([
            text.draws.buffer.as_ref()?.buffer.clone(),
            text.fragments.buffer.as_ref()?.buffer.clone(),
            text.glyphs.buffer.as_ref()?.buffer.clone(),
        ])
    }
}
