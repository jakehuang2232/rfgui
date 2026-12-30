//! Starting the graphics API: for a window, or ahead of the first one.

use super::Window;
use super::gpu_errors::DeviceReports;
use super::visuals::{self, CompositionVisuals};
use crate::view::render_pass::text_pass::TextPipelines;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// How much memory of the GPU to set aside, and with it that of the system
/// through which data gets there.
///
/// The graphics API asks for memory in blocks, and rarely gives back the last
/// one of a kind. It makes a difference with DX12 and Vulkan. Metal, OpenGL
/// and WebGPU have no such setting.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GpuMemory {
    /// Large blocks, which are seldom asked for: 128 MB and more.
    #[default]
    Standard,
    /// Blocks of 8 MB and more. New content asks for memory more often, which
    /// can hold up a frame.
    Low,
}

/// What a window needs of a device. An early one with other settings is of no
/// use to it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct GraphicsSettings {
    /// Whether the instance can give a window an alpha channel.
    pub(super) transparent: bool,
    pub(super) memory: GpuMemory,
}

impl GraphicsSettings {
    fn device(self) -> wgpu::DeviceDescriptor<'static> {
        wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            default_queue: wgpu::QueueDescriptor::default(),
            experimental_features: wgpu::ExperimentalFeatures::default(),
            memory_hints: match self.memory {
                GpuMemory::Standard => wgpu::MemoryHints::Performance,
                GpuMemory::Low => wgpu::MemoryHints::MemoryUsage,
            },
            trace: wgpu::Trace::Off,
        }
    }
}

/// A device and what it was made from.
pub(super) struct Graphics {
    pub(super) instance: wgpu::Instance,
    pub(super) adapter: wgpu::Adapter,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) reports: DeviceReports,
    settings: GraphicsSettings,
    /// Those requested ahead of the window.
    pub(super) text_pipelines: TextPipelines,
}

/// Whether the content of a window reaches the screen through DirectComposition
/// if [`Viewport::set_transparent`](super::Viewport::set_transparent) says
/// `transparent`. That is so on Windows with the feature `dx12`, which such a
/// window then uses even if there are other graphics APIs.
///
/// Create the window with `WS_EX_NOREDIRECTIONBITMAP` in that case. Otherwise
/// what Windows itself draws there, such as a title bar, shows through.
pub fn uses_direct_composition(transparent: bool) -> bool {
    transparent && wgpu::Instance::enabled_backend_features().contains(wgpu::Backends::DX12)
}

/// The graphics API, starting in the background while the host sets up its
/// first window. Hand it to the viewport of that window with
/// [`Viewport::use_early_graphics`](super::Viewport::use_early_graphics).
///
/// It is only a head start. If the start fails, or does not suit the window,
/// the viewport starts the graphics API as it does without this. On the
/// web and without the feature `background-workers` that is always so.
pub struct EarlyGraphics {
    thread: Option<std::thread::JoinHandle<Option<Graphics>>>,
    ready: Arc<AtomicBool>,
}

/// Nothing to wait for, and nothing to use.
impl Default for EarlyGraphics {
    fn default() -> Self {
        Self {
            thread: None,
            ready: Arc::new(AtomicBool::new(true)),
        }
    }
}

/// Reports the end of the start, also if that panics.
#[cfg(all(feature = "background-workers", not(target_arch = "wasm32")))]
struct Finished<F: FnOnce()>(Arc<AtomicBool>, Option<F>);

#[cfg(all(feature = "background-workers", not(target_arch = "wasm32")))]
impl<F: FnOnce()> Drop for Finished<F> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
        if let Some(done) = self.1.take() {
            done();
        }
    }
}

impl EarlyGraphics {
    /// What a window usually has, as `Viewport::pick_surface_format` finds it.
    /// After a wrong guess the text pipelines are built again.
    #[cfg(all(feature = "background-workers", not(target_arch = "wasm32")))]
    const EXPECTED_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

    /// `transparent` and `memory` are what
    /// [`Viewport::set_transparent`](super::Viewport::set_transparent) and
    /// [`Viewport::set_gpu_memory`](super::Viewport::set_gpu_memory) will say
    /// about the window. `done` runs on another thread once there is
    /// nothing left to wait for, unless that is so from the beginning.
    #[cfg(all(feature = "background-workers", not(target_arch = "wasm32")))]
    pub fn start(
        transparent: bool,
        memory: GpuMemory,
        done: impl FnOnce() + Send + 'static,
    ) -> Self {
        let settings = GraphicsSettings {
            transparent,
            memory,
        };
        let ready = Arc::<AtomicBool>::default();
        let finished = Finished(ready.clone(), Some(done));
        let start = move || {
            let _finished = finished;
            let mut graphics = Graphics::start_without_window(transparent, settings).ok()?;
            graphics
                .text_pipelines
                .prewarm(&graphics.device, Self::EXPECTED_FORMAT, 1);
            Some(graphics)
        };
        let thread = std::thread::Builder::new().name("rfgui-graphics".to_owned());
        Self {
            // Without a thread, `finished` is dropped right here.
            thread: thread.spawn(start).ok(),
            ready,
        }
    }

    #[cfg(any(not(feature = "background-workers"), target_arch = "wasm32"))]
    pub fn start(
        _transparent: bool,
        _memory: GpuMemory,
        _done: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self::default()
    }

    /// One that is ready as soon as `ready` says so.
    #[cfg(test)]
    pub(crate) fn pending(ready: Arc<AtomicBool>) -> Self {
        Self {
            thread: None,
            ready,
        }
    }

    pub(super) fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// Waits for the start. `None` if there is nothing to use.
    pub(super) fn finish(self) -> Option<Graphics> {
        self.thread?.join().ok()?
    }
}

impl Graphics {
    fn instance(transparent: bool) -> wgpu::Instance {
        let mut backend_options = wgpu::BackendOptions::default();
        let mut backends = wgpu::Backends::all();
        if uses_direct_composition(transparent) {
            // DX12 leaves out alpha when it draws to the window itself. This
            // way RenderDoc cannot capture it. The other graphics APIs cannot
            // draw to a window that is made for this.
            backends = wgpu::Backends::DX12;
            backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        }
        wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::empty(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options,
            display: None,
        })
    }

    /// For pictures, which need nothing of what a window does.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn start_offscreen(settings: GraphicsSettings) -> Result<Self, String> {
        Self::start_without_window(false, settings)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_without_window(transparent: bool, settings: GraphicsSettings) -> Result<Self, String> {
        if wgpu::Instance::enabled_backend_features().is_empty() {
            return Err("rfgui was built without a graphics API for this system".to_owned());
        }
        // Only browsers let this wait.
        let start = std::pin::pin!(Self::start(Self::instance(transparent), settings, None));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        match start.poll(&mut context) {
            std::task::Poll::Ready(started) => started,
            std::task::Poll::Pending => Err("the graphics API does not answer".to_owned()),
        }
    }

    /// Without a window this takes the first GPU there is. With one, wgpu
    /// takes the first that can draw to it.
    async fn start(
        instance: wgpu::Instance,
        settings: GraphicsSettings,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, String> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: surface,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| "failed to acquire a GPU adapter".to_owned())?;
        let (device, queue) = adapter
            .request_device(&settings.device())
            .await
            .map_err(|error| format!("device request failed: {error}"))?;
        let reports = DeviceReports::of(&device);
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            reports,
            settings,
            text_pipelines: TextPipelines::default(),
        })
    }

    /// On a visual if there are any. If that fails, takes them away.
    fn surface(
        instance: &wgpu::Instance,
        window: &Window,
        visuals: &mut Option<Box<dyn CompositionVisuals>>,
    ) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError> {
        let visual = visuals.as_mut().and_then(|visuals| visuals.create());
        if let Some(surface) = visual.and_then(|visual| visuals::surface_on(instance, visual)) {
            return Ok(surface);
        }
        // They would be in the way of those that wgpu makes for the window.
        *visuals = None;
        instance.create_surface(window.clone())
    }

    /// The surface of `window` and a device that draws to it, which is the
    /// early one if that can. If there are `visuals` afterwards, the surface
    /// is on the last of them.
    pub(super) async fn open(
        window: Window,
        settings: GraphicsSettings,
        early: Option<EarlyGraphics>,
        visuals: &mut Option<Box<dyn CompositionVisuals>>,
    ) -> Result<(wgpu::Surface<'static>, Self), String> {
        assert!(
            !wgpu::Instance::enabled_backend_features().is_empty(),
            "rfgui was built without a graphics API for this system. Turn on one of its \
             features `dx12`, `vulkan`, `gles`, `metal` or `webgpu`."
        );
        if let Some(early) = early.and_then(EarlyGraphics::finish)
            && early.settings == settings
            && let Ok(surface) = Self::surface(&early.instance, &window, visuals)
            && early.adapter.is_surface_supported(&surface)
            && !early.reports.device_is_lost()
        {
            return Ok((surface, early));
        }
        let instance = Self::instance(settings.transparent);
        let surface = Self::surface(&instance, &window, visuals)
            .map_err(|error| format!("surface creation failed: {error}"))?;
        let graphics = Self::start(instance, settings, Some(&surface)).await?;
        Ok((surface, graphics))
    }
}

#[cfg(test)]
mod tests;
