//! What the GPU draws, read back.

use super::*;

use crate::view::base_component::{DirtyPassMask, Size};
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::frame_graph::{ExternalSinkKind, TextureDesc};
use crate::view::render_pass::draw_rect_pass::{RenderTargetIn, RenderTargetOut};
use crate::view::render_pass::present_surface_pass::{
    PresentSurfaceInput, PresentSurfaceOutput, PresentSurfaceParams, PresentSurfacePass,
};
use crate::view::render_pass::render_target::GraphicsPassContext;
use crate::view::viewport::Viewport;

const WIDTH: u32 = 67;
const HEIGHT: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const BYTES_PER_PIXEL: u32 = 4;
const COPY_BYTES_PER_ROW_ALIGNMENT: u32 = 256;

struct NativeGpu {
    _instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: wgpu::AdapterInfo,
}

fn is_hardware_gpu_adapter_type(device_type: wgpu::DeviceType) -> bool {
    matches!(
        device_type,
        wgpu::DeviceType::IntegratedGpu
            | wgpu::DeviceType::DiscreteGpu
            // wgpu defines VirtualGpu as "Virtual / Hosted" rather than CPU
            // software rendering. Allow it for hardware-backed passthrough
            // runners; Cpu and unknown Other adapters cannot prove this gate.
            | wgpu::DeviceType::VirtualGpu
    )
}

fn native_gpu_test_context() -> Result<std::sync::MutexGuard<'static, Option<NativeGpu>>, String> {
    static GPU: std::sync::Mutex<Option<NativeGpu>> = std::sync::Mutex::new(None);
    let mut gpu = GPU.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if gpu.is_none() {
        *gpu = Some(NativeGpu::request()?);
    }
    Ok(gpu)
}

impl NativeGpu {
    fn request() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            flags: wgpu::InstanceFlags::empty(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|error| format!("native GPU adapter is required for pixel parity: {error:?}"))?;
        let adapter_info = adapter.get_info();
        if !is_hardware_gpu_adapter_type(adapter_info.device_type) {
            return Err(format!(
                "hardware GPU adapter is required for the native release gate: name={}, backend={:?}, device_type={:?}, driver={}",
                adapter_info.name,
                adapter_info.backend,
                adapter_info.device_type,
                adapter_info.driver,
            ));
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rfgui native pixel parity device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            default_queue: wgpu::QueueDescriptor::default(),
            experimental_features: wgpu::ExperimentalFeatures::default(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
        }))
        .map_err(|error| format!("failed to create pixel parity device: {error:?}"))?;
        Ok(Self {
            _instance: instance,
            device,
            queue,
            adapter_info,
        })
    }

    fn label(&self) -> String {
        format!(
            "{} ({:?}, {:?}, driver={})",
            self.adapter_info.name,
            self.adapter_info.backend,
            self.adapter_info.device_type,
            self.adapter_info.driver
        )
    }
}

/// A graph with one target, transparent at first, and the command list that
/// draws it. The list comes before every pass added later.
fn target_graph(
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> (FrameGraph, TargetId, RenderTargetOut) {
    let mut graph = FrameGraph::new();
    let desc = TextureDesc::new(width, height, format, wgpu::TextureDimension::D2);
    let color = graph.declare_texture(desc);
    let list = graph.add_target(color.handle().unwrap(), [0.0; 4]);
    graph.place_target(list);
    (graph, list, color)
}

/// Every target of a scene has a depth and stencil attachment.
fn pass_context() -> GraphicsPassContext {
    GraphicsPassContext {
        uses_depth_stencil: true,
        ..Default::default()
    }
}

fn rect_input(pass_context: GraphicsPassContext) -> DrawRectInput {
    DrawRectInput {
        pass_context,
        ..Default::default()
    }
}

fn add_present(graph: &mut FrameGraph, target: &RenderTargetOut) -> Result<(), String> {
    let handle = target
        .handle()
        .ok_or_else(|| "pixel parity target has no texture handle".to_string())?;
    let present = PresentSurfacePass::new(
        PresentSurfaceParams {
            conversion: crate::view::frame_graph::CopyConversion::Unpremultiply,
            white: 1.,
            table: None,
        },
        PresentSurfaceInput {
            source: RenderTargetIn::with_handle(handle),
        },
        PresentSurfaceOutput,
    );
    let present_handle = graph.add_graphics_pass(present);
    graph
        .add_pass_sink(present_handle, ExternalSinkKind::SurfacePresent)
        .map_err(|error| format!("failed to register pixel parity sink: {error:?}"))?;
    Ok(())
}

fn premultiply(color: [f32; 4]) -> [f32; 4] {
    [
        color[0] * color[3],
        color[1] * color[3],
        color[2] * color[3],
        color[3],
    ]
}

fn source_over(source: [f32; 4], destination: [f32; 4]) -> [f32; 4] {
    let destination_factor = 1.0 - source[3];
    [
        source[0] + destination[0] * destination_factor,
        source[1] + destination[1] * destination_factor,
        source[2] + destination[2] * destination_factor,
        source[3] + destination[3] * destination_factor,
    ]
}

fn scale_premultiplied(color: [f32; 4], opacity: f32) -> [f32; 4] {
    color.map(|channel| channel * opacity.clamp(0.0, 1.0))
}

fn premultiplied_to_readback_rgba8(color: [f32; 4]) -> [u8; 4] {
    if color[3] <= 0.000_001 {
        return [0; 4];
    }
    let straight = [
        color[0] / color[3],
        color[1] / color[3],
        color[2] / color[3],
        color[3],
    ];
    straight.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn quantize_premultiplied_rgba8(color: [f32; 4]) -> [f32; 4] {
    // Preserve the supplied f32 value while evaluating the UNORM conversion:
    // f32 multiplication by 255 can itself round a value just below a half
    // code onto the tie before the actual quantization (e.g. alpha 0.7).
    color.map(|v| ((f64::from(v.clamp(0.0, 1.0)) * 255.0).round() / 255.0) as f32)
}

fn padded_bytes_per_row(width: u32) -> u32 {
    let unpadded = width.saturating_mul(BYTES_PER_PIXEL);
    unpadded.div_ceil(COPY_BYTES_PER_ROW_ALIGNMENT) * COPY_BYTES_PER_ROW_ALIGNMENT
}

fn remove_row_padding(
    mapped: &[u8],
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
) -> Result<Vec<u8>, String> {
    let row_bytes = width.saturating_mul(BYTES_PER_PIXEL) as usize;
    let padded = padded_bytes_per_row as usize;
    if padded < row_bytes {
        return Err(format!(
            "padded row is smaller than pixel payload: padded={padded}, payload={row_bytes}"
        ));
    }
    let required = padded.saturating_mul(height as usize);
    if mapped.len() < required {
        return Err(format!(
            "mapped readback is too small: mapped={}, required={required}",
            mapped.len()
        ));
    }
    let mut pixels = Vec::with_capacity(row_bytes.saturating_mul(height as usize));
    for row in 0..height as usize {
        let start = row * padded;
        pixels.extend_from_slice(&mapped[start..start + row_bytes]);
    }
    Ok(pixels)
}

fn render(graph: FrameGraph, gpu: &NativeGpu) -> Result<Vec<u8>, String> {
    render_with_config(graph, gpu, 1.0, FORMAT)
}

fn render_with_config(
    graph: FrameGraph,
    gpu: &NativeGpu,
    scale_factor: f32,
    format: wgpu::TextureFormat,
) -> Result<Vec<u8>, String> {
    let mut viewport = Viewport::new();
    render_on_viewport(graph, gpu, &mut viewport, scale_factor, format)
}

fn render_on_viewport(
    graph: FrameGraph,
    gpu: &NativeGpu,
    viewport: &mut Viewport,
    scale_factor: f32,
    format: wgpu::TextureFormat,
) -> Result<Vec<u8>, String> {
    render_on_viewport_with_size(graph, gpu, viewport, scale_factor, format, [WIDTH, HEIGHT])
}

fn render_on_viewport_with_size(
    mut graph: FrameGraph,
    gpu: &NativeGpu,
    viewport: &mut Viewport,
    scale_factor: f32,
    format: wgpu::TextureFormat,
    size: [u32; 2],
) -> Result<Vec<u8>, String> {
    let draw = |viewport: &mut Viewport| execute(&mut graph, viewport);
    read_back_frame(draw, gpu, viewport, scale_factor, format, size)
}

fn execute(graph: &mut FrameGraph, viewport: &mut Viewport) -> Result<(), String> {
    graph.set_surface_desc(viewport.frame_surface_desc());
    let mut scheduled = graph
        .compile_scheduled(viewport)
        .map_err(|error| format!("pixel graph compile failed: {error:?}"))?;
    graph
        .execute_scheduled(viewport, &mut scheduled)
        .map_err(|error| format!("pixel graph execute failed: {error:?}"))
}

/// Draws one frame with `draw` and returns its pixels.
fn read_back_frame(
    draw: impl FnOnce(&mut Viewport) -> Result<(), String>,
    gpu: &NativeGpu,
    viewport: &mut Viewport,
    scale_factor: f32,
    format: wgpu::TextureFormat,
    [width, height]: [u32; 2],
) -> Result<Vec<u8>, String> {
    let padded_bytes_per_row = padded_bytes_per_row(width);
    let buffer_size = padded_bytes_per_row as u64 * height as u64;
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rfgui pixel parity readback"),
        size: buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    viewport.begin_offscreen_test_frame(
        gpu.device.clone(),
        gpu.queue.clone(),
        width,
        height,
        format,
    )?;
    viewport.set_scale_factor(scale_factor);
    draw(viewport)?;
    viewport.encode_offscreen_test_readback(&readback, padded_bytes_per_row, width, height)?;
    viewport.end_offscreen_test_frame()?;

    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    readback.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ = sender.send(result);
    });
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| format!("GPU wait failed during pixel readback: {error:?}"))?;
    receiver
        .recv()
        .map_err(|error| format!("pixel readback callback was lost: {error}"))?
        .map_err(|error| format!("pixel readback map failed: {error:?}"))?;

    let mapped = readback
        .slice(..)
        .get_mapped_range()
        .map_err(|error| format!("failed to access mapped pixel buffer: {error:?}"))?;
    let pixels = remove_row_padding(&mapped, width, height, padded_bytes_per_row)?;
    drop(mapped);
    readback.unmap();
    Ok(pixels)
}

fn direct_sampled_image_graph(
    upload: crate::view::sampled_texture::SampledTextureUpload,
    params: crate::view::render_pass::texture_composite_pass::TextureCompositeParams,
    format: wgpu::TextureFormat,
) -> Result<FrameGraph, String> {
    use crate::view::render_pass::{TextureCompositeInput, TextureCompositePass};
    let (mut graph, list, target) = target_graph([WIDTH, HEIGHT], format);
    let input =
        TextureCompositeInput::from_sampled_texture(upload, Default::default(), pass_context());
    graph.draw_texture(
        list,
        TextureCompositePass::new(params, input, Default::default()),
    );
    add_present(&mut graph, &target)?;
    Ok(graph)
}

fn pixel_at(pixels: &[u8], x: u32, y: u32) -> Result<[u8; 4], String> {
    if x >= WIDTH || y >= HEIGHT {
        return Err(format!("pixel coordinate is outside output: ({x},{y})"));
    }
    let offset = ((y * WIDTH + x) * BYTES_PER_PIXEL) as usize;
    let slice = pixels
        .get(offset..offset + BYTES_PER_PIXEL as usize)
        .ok_or_else(|| format!("pixel buffer is truncated at ({x},{y})"))?;
    Ok([slice[0], slice[1], slice[2], slice[3]])
}

fn rgba8_unorm(color: Color) -> [u8; 4] {
    color
        .to_rgba_f32()
        .map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn assert_pixel_near(
    pixels: &[u8],
    x: u32,
    y: u32,
    expected: [u8; 4],
    tolerance: u8,
    case: &str,
) -> Result<(), String> {
    let actual = pixel_at(pixels, x, y)?;
    if actual
        .iter()
        .zip(expected)
        .any(|(actual, expected)| actual.abs_diff(expected) > tolerance)
    {
        return Err(format!(
            "{case} oracle failed at ({x},{y}): actual={actual:?}, expected={expected:?}, tolerance={tolerance}"
        ));
    }
    Ok(())
}

fn solid_upload(
    id: crate::view::sampled_texture::SampledTextureId,
    generation: u64,
    rgba: [u8; 4],
) -> crate::view::sampled_texture::SampledTextureUpload {
    let mut pixels = Vec::with_capacity(16);
    for _ in 0..4 {
        pixels.extend_from_slice(&rgba);
    }
    crate::view::sampled_texture::SampledTextureUpload {
        id,
        generation,
        width: 2,
        height: 2,
        format: crate::view::PixelFormat::Srgb,
        alpha_mode: crate::view::sampled_texture::SampledTextureAlphaMode::Straight,
        pixels: Arc::from(pixels),
        sampling: crate::view::ImageSampling::Nearest,
        colors: Default::default(),
        peak: None,
    }
}

fn direct_sampled_params(
    bounds: [f32; 4],
) -> crate::view::render_pass::texture_composite_pass::TextureCompositeParams {
    crate::view::render_pass::texture_composite_pass::TextureCompositeParams {
        bounds,
        uv_bounds: Some([0.0, 0.0, 2.0, 2.0]),
        opacity: 1.0,
        ..Default::default()
    }
}

fn srgb_byte_to_linear_surface_byte(channel: u8) -> u8 {
    let encoded = f32::from(channel) / 255.0;
    let linear = if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    };
    (linear * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Geometry oracle for an axis-aligned rect on whole pixels: pixels at least
/// one pixel inside `rect` read `inside(x, y)` exactly (`None` skips one), and
/// pixels at least one pixel outside it read transparent. The pixel on each
/// side of an edge is left to coverage and filtering.
fn assert_rect_geometry(
    pixels: &[u8],
    rect: [u32; 4],
    inside: impl Fn(u32, u32) -> Option<[u8; 4]>,
    adapter: &str,
    case: &str,
) -> Result<(), String> {
    let [left, top, width, height] = rect.map(i64::from);
    let (right, bottom) = (left + width, top + height);
    let mut mismatches = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (px, py) = (i64::from(x), i64::from(y));
            let expected = if px > left && px + 1 < right && py > top && py + 1 < bottom {
                inside(x, y)
            } else if px + 1 < left || px > right || py + 1 < top || py > bottom {
                Some([0, 0, 0, 0])
            } else {
                None
            };
            let Some(expected) = expected else {
                continue;
            };
            let actual = pixel_at(pixels, x, y)?;
            if actual != expected {
                mismatches.push(([x, y], actual, expected));
            }
        }
    }
    match mismatches.first() {
        None => Ok(()),
        Some((at, actual, expected)) => Err(format!(
            "{case}: {} pixels break the {rect:?} geometry on {adapter}, first at {at:?}: actual={actual:?}, expected={expected:?}",
            mismatches.len()
        )),
    }
}

mod buffer_binding_tests;
mod command_list_tests;
mod native_artifact_scroll_content_tests;
mod native_artifact_surface_materialization_tests;
mod native_artifact_surface_tests;
mod native_pixel_oracle_tests;
mod native_svg_pixel_tests;
mod oracle_tests;
mod rect_instancing_tests;
mod scene_pixel_tests;
mod scene_renderer;
mod skipped_render_pass_tests;
mod text_batch_tests;
mod text_buffer_tests;
