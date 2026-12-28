use super::*;
use crate::ui::DragPayload;
use crate::view::render_pass::render_target::MEMORYLESS_USAGES;

/// The device scale factors a viewport accepts: from a 25% browser zoom on a
/// 1x screen to a 500% zoom on a 3x one.
const MIN_SCALE_FACTOR: f32 = 0.25;
const MAX_SCALE_FACTOR: f32 = 16.0;

impl Viewport {
    /// Attach a surface target to the viewport.
    ///
    /// Both example runners supply an owned window handle. Other hosts can
    /// implement the same portable handle traits without a windowing crate.
    pub async fn attach<T>(&mut self, target: T)
    where
        T: crate::platform::SurfaceTarget + 'static,
    {
        self.detach_surface();
        self.gpu.window = Some(Arc::new(target));
        self.create_surface().await;
    }

    /// Release the native surface before the host invalidates its window handle.
    /// The scene, application, scale and logical focus survive reattachment.
    pub fn detach_surface(&mut self) {
        self.gpu.surface = None;
        self.gpu.window = None;
        if self.gpu.device.is_some() {
            self.release_render_resource_caches();
        }
        self.gpu.depth_view = None;
        self.gpu.scratch_depth_view = None;
        self.gpu.depth_texture = None;
        self.gpu.queue = None;
        self.gpu.device = None;
        self.gpu.instance = None;
        self.needs_reconfigure = false;
        self.pending_pointer_move = None;
        self.frame.render_required = true;
    }

    /// Whether attachment succeeded and a host surface is available.
    pub fn has_surface(&self) -> bool {
        self.gpu.surface.is_some()
    }

    pub fn set_surface_format_preference(&mut self, pref: SurfaceFormatPreference) {
        self.gpu.surface_format_preference = pref;
    }

    pub fn set_size(&mut self, mut width: u32, mut height: u32) {
        if width == 0 {
            width = 1;
        }
        if height == 0 {
            height = 1;
        }
        self.update_logical_size(width, height);
        if self.gpu.surface_config.width == width
            && self.gpu.surface_config.height == height
            && self.pending_size.is_none()
        {
            return;
        }
        self.pending_size = Some((width, height));
        self.needs_reconfigure = true;
    }

    pub fn set_style(&mut self, style: Style) {
        self.style = style;
        self.scene.last_rsx_root = None;
        self.request_redraw();
    }

    pub fn style(&self) -> &Style {
        &self.style
    }

    pub fn set_clear_color(&mut self, clear_color: Box<dyn ColorLike>) {
        self.clear_color = clear_color;
        self.frame.render_required = true;
    }

    /// Show this cursor everywhere, until set to `None`.
    pub fn set_cursor(&mut self, cursor: Option<Cursor>) {
        self.cursor_override = cursor;
    }

    /// Put text on the platform's clipboard, along with its other requests.
    pub fn set_clipboard_text(&mut self, text: impl Into<String>) {
        self.set_clipboard_items(vec![DragPayload::Text(text.into())]);
    }

    /// Put one thing in several forms on the platform's clipboard, along with
    /// its other requests.
    /// See [`write_clipboard_items`](crate::ui::EventViewport::write_clipboard_items).
    pub fn set_clipboard_items(&mut self, items: Vec<DragPayload>) {
        self.pending_platform_requests.clipboard_write = Some(items);
    }

    /// The text on the platform's clipboard, or what is about to be.
    pub fn clipboard_text(&mut self) -> Option<String> {
        match &self.pending_platform_requests.clipboard_write {
            Some(written) => crate::ui::DataTransfer::from(written.clone()).text(),
            None => self.platform.clipboard().get(),
        }
    }

    /// Everything on the platform's clipboard, or what is about to be. Leaves
    /// out empty text.
    pub fn clipboard_items(&mut self) -> Vec<DragPayload> {
        let written = self.pending_platform_requests.clipboard_write.clone();
        let mut items = written.unwrap_or_else(|| self.platform.clipboard().read());
        items.retain(|item| !matches!(item, DragPayload::Text(text) if text.is_empty()));
        items
    }

    /// Sets the device scale factor. A value outside `MIN_SCALE_FACTOR` and
    /// `MAX_SCALE_FACTOR` takes the nearest bound, and one that is not a
    /// number takes the minimum, with a warning.
    pub fn set_scale_factor(&mut self, scale_factor: f32) {
        let kept = scale_factor.max(MIN_SCALE_FACTOR).min(MAX_SCALE_FACTOR);
        if kept != scale_factor {
            eprintln!(
                "[warn] scale factor {scale_factor} is outside \
                 {MIN_SCALE_FACTOR}..={MAX_SCALE_FACTOR}; using {kept}"
            );
        }
        self.scale_factor = kept;
        // A resize and a scale change can both arrive before the next
        // surface acquisition. Hit testing already uses the pending size.
        let (width, height) = self.pending_size.unwrap_or_else(|| self.surface_size());
        self.update_logical_size(width, height);
    }

    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    pub fn logical_size(&self) -> (f32, f32) {
        (self.logical_width, self.logical_height)
    }

    pub fn logical_scissor_to_physical(
        &self,
        scissor_rect: [u32; 4],
        target_size: (u32, u32),
    ) -> Option<[u32; 4]> {
        let scale = self.scale_factor.max(0.0001);
        let [x, y, width, height] = scissor_rect;
        let left = (x as f32 * scale).floor().max(0.0) as i64;
        let top = (y as f32 * scale).floor().max(0.0) as i64;
        let right = ((x as f32 + width as f32) * scale).ceil().max(0.0) as i64;
        let bottom = ((y as f32 + height as f32) * scale).ceil().max(0.0) as i64;
        let max_w = target_size.0 as i64;
        let max_h = target_size.1 as i64;

        let clamped_left = left.clamp(0, max_w);
        let clamped_top = top.clamp(0, max_h);
        let clamped_right = right.clamp(0, max_w);
        let clamped_bottom = bottom.clamp(0, max_h);
        if clamped_right <= clamped_left || clamped_bottom <= clamped_top {
            return None;
        }

        Some([
            clamped_left as u32,
            clamped_top as u32,
            (clamped_right - clamped_left) as u32,
            (clamped_bottom - clamped_top) as u32,
        ])
    }

    pub fn physical_to_logical_point(&self, x: f32, y: f32) -> (f32, f32) {
        let scale = self.scale_factor.max(0.0001);
        (x / scale, y / scale)
    }

    pub fn logical_to_physical_rect(&self, x: f32, y: f32, w: f32, h: f32) -> (i32, i32, u32, u32) {
        let scale = self.scale_factor.max(0.0001);
        (
            (x.max(0.0) * scale).round() as i32,
            (y.max(0.0) * scale).round() as i32,
            (w.max(1.0) * scale).ceil() as u32,
            (h.max(1.0) * scale).ceil() as u32,
        )
    }

    pub fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }

    pub fn redraw_requested(&self) -> bool {
        self.redraw_requested
            || self.animation_redraw_pending.get()
            || self.resource_redraw.requested()
    }

    /// Returns true when the most recent render reported that one or
    /// more transition / animation plugins still wanted additional
    /// frames. Hosts use this to decide whether to pump the next frame
    /// immediately or sleep until the next user event.
    pub fn is_animating(&self) -> bool {
        self.is_animating
    }

    pub(super) fn take_redraw_request(&mut self) -> bool {
        let animation = self.animation_redraw_pending.replace(false);
        let resource = self.resource_redraw.take_request();
        std::mem::take(&mut self.redraw_requested) || animation || resource
    }

    pub async fn create_surface(&mut self) {
        let Some(surface_target) = self.gpu.window.clone() else {
            return;
        };
        {
            assert!(
                !Instance::enabled_backend_features().is_empty(),
                "rfgui was built without a graphics API for this system. Turn on one of its \
                 features `dx12`, `vulkan`, `gles`, `metal` or `webgpu`."
            );
            let backends = wgpu::Backends::all();

            let instance = Instance::new(wgpu::InstanceDescriptor {
                backends,
                flags: wgpu::InstanceFlags::empty(),
                memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
                backend_options: wgpu::BackendOptions::default(),
                display: None,
            });

            let surface = match instance.create_surface(surface_target) {
                Ok(surface) => surface,
                Err(error) => {
                    eprintln!("[warn] surface creation failed: {error}");
                    return;
                }
            };

            let Ok(adapter) = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::default(),
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                })
                .await
            else {
                eprintln!("[warn] failed to acquire a GPU adapter");
                return;
            };

            let (device, queue) = match adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: None,
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    experimental_features: wgpu::ExperimentalFeatures::default(),
                    memory_hints: wgpu::MemoryHints::default(),
                    trace: wgpu::Trace::Off,
                })
                .await
            {
                Ok(pair) => pair,
                Err(error) => {
                    eprintln!("[warn] device request failed: {error}");
                    return;
                }
            };

            let caps = surface.get_capabilities(&adapter);
            let format = Self::pick_surface_format(
                &caps.formats,
                self.gpu.surface_format_preference,
                self.gpu.surface_config.format,
            );
            let Some(format) = format else {
                eprintln!("[warn] surface reported no supported formats");
                return;
            };
            // On adapters that only expose a non-sRGB canvas format (notably
            // WebGPU on the browser), we keep the non-sRGB format for storage
            // but add the sRGB variant to `view_formats` so the per-frame
            // surface view can perform linear→sRGB encoding on store. Pipelines
            // that write to the surface compile against `surface_target_format`,
            // which equals the sRGB variant when we want that encoding.
            let wants_srgb = matches!(
                self.gpu.surface_format_preference,
                SurfaceFormatPreference::PreferSrgb
            );
            let (storage_format, target_format) = if wants_srgb && !format.is_srgb() {
                let srgb = format.add_srgb_suffix();
                (format, srgb)
            } else {
                (format, format)
            };
            self.gpu.surface_config.format = storage_format;
            self.gpu.surface_target_format = target_format;
            self.gpu.surface_config.alpha_mode =
                Self::alpha_mode_from_capabilities(&caps.alpha_modes);
            self.gpu.surface_alpha = SurfaceAlpha::of_surface(
                self.gpu.surface_config.alpha_mode,
                adapter.get_info().backend,
            );
            self.gpu.surface_config.view_formats = if storage_format == target_format {
                vec![storage_format]
            } else {
                vec![storage_format, target_format]
            };
            if let Some((width, height)) = self.pending_size.take() {
                self.gpu.surface_config.width = width;
                self.gpu.surface_config.height = height;
            }

            self.gpu.errors.watch(&device);
            surface.configure(&device, &self.gpu.surface_config);

            self.gpu.instance = Some(instance);
            self.gpu.surface = Some(surface);
            self.gpu.device = Some(device);
            self.gpu.queue = Some(queue);
            self.frame.render_required = true;
            self.release_render_resource_caches();
            self.create_frame_attachments();
            self.needs_reconfigure = false;
            if let Some(device) = self.gpu.device.as_ref() {
                if let Some(queue) = self.gpu.queue.as_ref() {
                    crate::view::render_pass::text_pass::prewarm_text_pipeline_for_scope(
                        self.render_resource_scope_id(),
                        device,
                        queue,
                        self.gpu.surface_target_format,
                        1,
                    );
                }
            }
        }
    }

    /// Data-driven surface format selection. `preference` decides whether
    /// sRGB or non-sRGB formats win in the tiebreaker; `current` is kept if
    /// it's present in the capability list, otherwise the first matching
    /// format by preference wins. No `cfg` — the viewport has no platform
    /// knowledge; callers supply the preference.
    fn pick_surface_format(
        available: &[wgpu::TextureFormat],
        preference: SurfaceFormatPreference,
        current: wgpu::TextureFormat,
    ) -> Option<wgpu::TextureFormat> {
        match preference {
            // Native default. Match the pre-phase-2 behavior exactly: first
            // srgb format, else first available. The caller's `current`
            // default (`Bgra8Unorm`) is ignored on purpose — it's
            // non-srgb and would wash out colors if picked on a device
            // that also advertises the srgb variant.
            SurfaceFormatPreference::PreferSrgb => available
                .iter()
                .copied()
                .find(|f| f.is_srgb())
                .or_else(|| available.first().copied()),
            // Web/wasm default. Prefer a non-srgb format so the browser
            // compositor doesn't double-apply gamma. Honors `current` if it
            // is advertised by the surface (matches pre-phase-2 wasm code).
            SurfaceFormatPreference::PreferNonSrgb => available
                .iter()
                .copied()
                .find(|f| *f == current)
                .or_else(|| available.iter().copied().find(|f| !f.is_srgb()))
                .or_else(|| available.iter().copied().find(|f| f.is_srgb()))
                .or_else(|| available.first().copied()),
        }
    }

    pub(super) fn apply_pending_reconfigure(&mut self) -> bool {
        if !self.needs_reconfigure {
            return true;
        }
        if let Some((width, height)) = self.pending_size.take() {
            self.gpu.surface_config.width = width;
            self.gpu.surface_config.height = height;
        }
        let surface = match &self.gpu.surface {
            Some(surface) => surface,
            None => return false,
        };
        let device = match &self.gpu.device {
            Some(device) => device,
            None => return false,
        };
        surface.configure(device, &self.gpu.surface_config);
        self.finish_surface_reconfigure();
        true
    }

    fn finish_surface_reconfigure(&mut self) {
        // Resize (and surface recovery) does not change the device or the
        // offscreen pipeline format. Keep glyphs, uploaded sources, pipelines,
        // and retained residents; their descriptor/stamp checks own reuse.
        // A new device/format is installed by create_surface, which releases
        // the scoped caches before prewarming the actual offscreen key.
        self.create_frame_attachments();
        self.frame.shown_background = None;
        self.needs_reconfigure = false;
    }

    /// Offscreen tests supply the configured output dimensions in place of a
    /// window surface; all post-configure resource lifetime work is shared.
    #[cfg(test)]
    pub(crate) fn finish_offscreen_reconfigure_for_test(&mut self) {
        self.finish_surface_reconfigure();
    }

    pub(super) fn create_frame_attachments(&mut self) {
        self.create_depth_texture();
    }

    fn create_depth_texture(&mut self) {
        let device = match &self.gpu.device {
            Some(d) => d,
            None => return,
        };

        let size = wgpu::Extent3d {
            width: self.gpu.surface_config.width,
            height: self.gpu.surface_config.height,
            depth_or_array_layers: 1,
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("Depth Texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        let texture = device.create_texture(&desc);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // On other devices the usage gains nothing, or is not even known.
        let saves_memory = device.adapter_info().transient_saves_memory == Some(true);
        self.gpu.scratch_depth_view = saves_memory.then(|| {
            let scratch = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Scratch Depth Texture"),
                usage: MEMORYLESS_USAGES,
                ..desc
            });
            scratch.create_view(&wgpu::TextureViewDescriptor::default())
        });

        if let Some(old) = self.gpu.depth_texture.take() {
            old.destroy();
        }
        self.gpu.depth_view = None;
        self.gpu.depth_texture = Some(texture);
        self.gpu.depth_view = Some(view);
    }
}
