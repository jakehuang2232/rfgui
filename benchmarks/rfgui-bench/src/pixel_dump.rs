//! `bench-pixel-dump`: renders every scenario offscreen for a fixed
//! number of frames and writes one hash of the RGBA pixels per frame, so two
//! builds can be compared with `diff`. See `../README.md`.
//!
//! Each (scene, device pixel ratio) runs in one viewport, so every frame after
//! the first goes through the retained, incremental path. Frames are driven
//! the way the window host drives them: the host input for frame `k` first,
//! then a rebuild only when state asks for one, then the frame itself.
//!
//! `--measure` runs the same frames without reading them back and reports
//! the instructions each one took, for comparing the work of two builds
//! where no window can be shown.

mod scenes;

/// Instructions per frame phase, for `--measure` in a `phases` build. Counts
/// do not depend on when a profiler happens to look, unlike samples of a
/// loop this regular.
#[cfg(feature = "phases")]
mod phases {
    use std::cell::RefCell;
    use std::fmt::Write as _;

    #[derive(Default)]
    struct Phases {
        counting: bool,
        current: &'static str,
        since: u64,
        totals: Vec<(&'static str, u64)>,
    }

    thread_local! {
        static PHASES: RefCell<Phases> = RefCell::default();
    }

    /// The start of `name`: what ran since the last mark belongs to the
    /// phase that mark named.
    pub fn mark(name: &'static str) {
        let now = bench_harness::process_work().0;
        PHASES.with_borrow_mut(|phases| {
            if phases.counting {
                let spent = now - phases.since;
                let current = phases.current;
                match phases.totals.iter_mut().find(|(name, _)| *name == current) {
                    Some((_, total)) => *total += spent,
                    None => phases.totals.push((current, spent)),
                }
            }
            phases.current = name;
            phases.since = now;
        });
    }

    /// Starts counting, in the host's own phase.
    pub fn start() {
        let since = bench_harness::process_work().0;
        PHASES.with_borrow_mut(|phases| {
            *phases = Phases {
                counting: true,
                current: "host",
                since,
                totals: Vec::new(),
            }
        });
    }

    /// One line per phase, largest first, and stops counting.
    pub fn report(frames: f64, report: &mut String) {
        mark("host");
        let mut totals = PHASES.with_borrow_mut(|phases| std::mem::take(phases).totals);
        totals.sort_by_key(|(_, total)| std::cmp::Reverse(*total));
        let all = totals.iter().map(|(_, total)| total).sum::<u64>().max(1);
        for (name, total) in totals {
            let _ = writeln!(
                report,
                "  phase {name:<16} minstr/frame={:>8.3} {:>5.1}%",
                total as f64 / frames / 1e6,
                total as f64 * 100.0 / all as f64,
            );
        }
    }
}

use bench_harness::{WINDOW_HEIGHT, WINDOW_WIDTH, scene};
use rfgui::platform::{WheelDeltaMode, WheelPhase};
use rfgui::style::{
    Angle, Border, BorderRadius, BoxShadow, Color, Gradient, Layout, Length, Padding, Position,
    Rotate, Scale, ScrollDirection, SideOrCorner, Transform, TransformOrigin, Translate,
};
use rfgui::time::{Duration, Instant};
use rfgui::ui::{RsxNode, component, global_state, peek_state_dirty, render_root, rsx};
use rfgui::view::viewport::set_scroll_offset_by_id;
use rfgui::view::{Element, NodeArena, NodeKey, Text, TextArea, Viewport};
use scenes::{Frame, Root};
use std::fmt::Write as _;
use std::path::PathBuf;

/// Device pixel ratios every scene renders at. 1.5 exercises fractional
/// pixel snapping.
const DPRS: [f32; 3] = [1.0, 2.0, 1.5];
const DEFAULT_FRAMES: u64 = 12;
const MEASURED_FRAMES: u64 = 300;
const MEASURE_WARMUP: u64 = 60;
const MEASURE_DPR: f32 = 2.0;
/// Semantic time between frames.
const FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

/// (scenario, variant, n). `coverage`, `moves`, `inside` and `turns` exist only
/// here.
const SCENES: [(&str, &str, usize); 19] = [
    ("anim", "", 200),
    ("anim", "opaque", 200),
    ("anim", "transform", 200),
    ("list", "full", 300),
    ("list", "virtual", 300),
    ("partial", "", 500),
    ("partial", "rows", 500),
    ("text-layout", "", 60),
    ("text-recolor", "", 60),
    ("pages", "", 16),
    ("table", "", 60),
    ("feed", "", 40),
    ("split", "", 12),
    ("min", "", 0),
    ("medium", "", scene::MEDIUM_ROWS),
    ("coverage", "", 0),
    ("moves", "", 0),
    ("inside", "", 0),
    ("turns", "", 0),
];

struct Options {
    out: Option<PathBuf>,
    stats: Option<PathBuf>,
    frames: u64,
    /// `scenario` or `scenario:variant`; empty runs every scene.
    only: Vec<String>,
    png_dir: Option<PathBuf>,
    /// Frames saved to `png_dir`; empty saves every frame.
    png_frames: Vec<u64>,
    /// Render every frame in a viewport of its own.
    fresh: bool,
    /// Report instructions per frame instead of pixel hashes.
    measure: bool,
    /// Frames rendered before the measured ones.
    warmup: u64,
    /// Sleep a varying time after every frame, so that a sampling profiler's
    /// fixed interval does not lock onto the frame period.
    jitter: bool,
    /// Replaces every selected scene's own `n`.
    n: Option<usize>,
    /// Replaces the device pixel ratios a scene runs at.
    dpr: Option<f32>,
}

fn usage() -> ! {
    eprintln!(
        "usage: bench-pixel-dump [--out FILE] [--stats FILE] [--frames K] \
         [--fresh] [--scene NAME[:VARIANT]]... [--png-dir DIR [--png-frame K]...]\n       \
         bench-pixel-dump --measure [--out FILE] [--frames K] [--warmup W] \
         [--jitter] [--n N] [--dpr D] [--scene NAME[:VARIANT]]..."
    );
    std::process::exit(2);
}

fn options() -> Options {
    let mut options = Options {
        out: None,
        stats: None,
        frames: DEFAULT_FRAMES,
        only: Vec::new(),
        png_dir: None,
        png_frames: Vec::new(),
        fresh: false,
        measure: false,
        warmup: MEASURE_WARMUP,
        jitter: false,
        n: None,
        dpr: None,
    };
    let mut frames = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match flag.as_str() {
            "--out" => options.out = Some(value().into()),
            "--stats" => options.stats = Some(value().into()),
            "--frames" => frames = Some(value().parse().unwrap_or_else(|_| usage())),
            "--fresh" => options.fresh = true,
            "--measure" => options.measure = true,
            "--jitter" => options.jitter = true,
            "--warmup" => options.warmup = value().parse().unwrap_or_else(|_| usage()),
            "--n" => options.n = Some(value().parse().unwrap_or_else(|_| usage())),
            "--dpr" => options.dpr = Some(value().parse().unwrap_or_else(|_| usage())),
            "--scene" => options.only.push(value()),
            "--png-dir" => options.png_dir = Some(value().into()),
            "--png-frame" => options
                .png_frames
                .push(value().parse().unwrap_or_else(|_| usage())),
            _ => usage(),
        }
    }
    options.frames = frames.unwrap_or(if options.measure {
        MEASURED_FRAMES
    } else {
        DEFAULT_FRAMES
    });
    options
}

fn main() {
    let options = options();
    let gpu = Gpu::new();
    if let Some(dir) = &options.png_dir {
        std::fs::create_dir_all(dir).expect("create --png-dir");
    }
    let mut pixels = String::new();
    let mut stats = String::new();
    for (scenario, variant, n) in SCENES {
        let selected = options.only.is_empty()
            || options
                .only
                .iter()
                .any(|only| only == scenario || *only == format!("{scenario}:{variant}"));
        if !selected {
            continue;
        }
        let n = options.n.unwrap_or(n);
        if options.measure {
            let dpr = options.dpr.unwrap_or(MEASURE_DPR);
            measure(&gpu, &options, scenario, variant, n, dpr, &mut pixels);
            continue;
        }
        // Host input and elapsed time shape these two scenes, so a frame of
        // theirs cannot be rendered on its own.
        if options.fresh && matches!(scenario, "list" | "coverage") {
            continue;
        }
        let dprs = options.dpr.map(|dpr| vec![dpr]).unwrap_or(DPRS.to_vec());
        for dpr in dprs {
            run(
                &gpu,
                &options,
                scenario,
                variant,
                n,
                dpr,
                &mut pixels,
                &mut stats,
            );
        }
    }
    match &options.out {
        Some(path) => std::fs::write(path, &pixels).expect("write --out"),
        None => print!("{pixels}"),
    }
    match &options.stats {
        Some(path) => std::fs::write(path, &stats).expect("write --stats"),
        None => eprint!("{stats}"),
    }
}

/// Renders `options.frames` frames of one scene at one DPR in one viewport.
#[allow(clippy::too_many_arguments)]
fn run(
    gpu: &Gpu,
    options: &Options,
    scenario: &str,
    variant: &str,
    n: usize,
    dpr: f32,
    pixels: &mut String,
    stats: &mut String,
) {
    let size = [
        (WINDOW_WIDTH * dpr).round() as u32,
        (WINDOW_HEIGHT * dpr).round() as u32,
    ];
    let label = format!(
        "{scenario} {} dpr={dpr}",
        if variant.is_empty() { "-" } else { variant }
    );
    let mut scene_run = SceneRun::new(scenario, variant, n, dpr);
    for frame in 0..options.frames {
        if options.fresh && frame > 0 {
            end(std::mem::replace(
                &mut scene_run,
                SceneRun::new(scenario, variant, n, dpr),
            ));
        }
        let (output, rebuild) = scene_run.frame(gpu, frame);
        let viewport = &scene_run.viewport;
        let rgba = gpu.read(&output.texture, size);
        let _ = writeln!(pixels, "{label} frame={frame} {:016x}", hash(&rgba));
        let _ = writeln!(
            stats,
            "{label} frame={frame} rebuilt={rebuild} left_out={} reraster={} reuse={} \
             command_replays={}",
            viewport.omitted_paint_count_for_test(),
            output.rerasterizations,
            output.reuses,
            output.command_replays,
        );
        if let Some(dir) = &options.png_dir
            && (options.png_frames.is_empty() || options.png_frames.contains(&frame))
        {
            let name = format!(
                "{scenario}-{}-dpr{dpr}-f{frame}.png",
                if variant.is_empty() { "-" } else { variant }
            );
            image::save_buffer(
                dir.join(name),
                &rgba,
                size[0],
                size[1],
                image::ColorType::Rgba8,
            )
            .expect("write PNG");
        }
    }
    end(scene_run);
}

/// Renders `options.warmup` frames, then `options.frames` more, and writes
/// what one of the latter cost: instructions and cycles of the whole process,
/// and wall time. Nothing paces the frames, so the time is not a frame time.
fn measure(
    gpu: &Gpu,
    options: &Options,
    scenario: &str,
    variant: &str,
    n: usize,
    dpr: f32,
    report: &mut String,
) {
    let mut scene_run = SceneRun::new(scenario, variant, n, dpr);
    #[cfg(feature = "phases")]
    scene_run
        .viewport
        .set_frame_phase_observer(Some(phases::mark));
    let mut start = None;
    let mut jitter = 1_u64;
    for frame in 0..options.warmup + options.frames {
        if frame == options.warmup {
            start = Some((bench_harness::process_work(), std::time::Instant::now()));
            #[cfg(feature = "phases")]
            phases::start();
        }
        let (output, _) = scene_run.frame(gpu, frame);
        #[cfg(feature = "phases")]
        phases::mark("host");
        // The frame's GPU work finishes before the next one is submitted.
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll frame");
        // As a window does, and not a new texture every frame.
        scene_run
            .viewport
            .return_offscreen_texture_for_test(output.texture);
        if options.jitter {
            // 0 to 2 ms, from a fixed sequence.
            jitter = jitter.wrapping_mul(6364136223846793005).wrapping_add(1);
            std::thread::sleep(std::time::Duration::from_micros((jitter >> 33) % 2000));
        }
    }
    let ((instructions, cycles), started) = start.expect("measured frames");
    let (instructions_end, cycles_end) = bench_harness::process_work();
    let frames = options.frames as f64;
    let _ = writeln!(
        report,
        "{} n={n} frames={} minstr/frame={:.3} mcycles/frame={:.3} ms/frame={:.3}",
        scene_run.label,
        options.frames,
        (instructions_end - instructions) as f64 / frames / 1e6,
        (cycles_end - cycles) as f64 / frames / 1e6,
        started.elapsed().as_secs_f64() * 1e3 / frames,
    );
    #[cfg(feature = "phases")]
    phases::report(frames, report);
    end(scene_run);
}

/// One scene at one DPR in one viewport, a frame at a time.
struct SceneRun<'a> {
    scenario: &'a str,
    variant: &'a str,
    n: usize,
    dpr: f32,
    size: [u32; 2],
    label: String,
    epoch: Instant,
    viewport: Viewport,
    root: Option<RsxNode>,
    scrolled: f32,
}

impl<'a> SceneRun<'a> {
    fn new(scenario: &'a str, variant: &'a str, n: usize, dpr: f32) -> Self {
        let mut viewport = Viewport::new();
        // Input is synthetic and must reach the scene, as in the window host.
        viewport.set_host_focus(true);
        Self {
            scenario,
            variant,
            n,
            dpr,
            size: [
                (WINDOW_WIDTH * dpr).round() as u32,
                (WINDOW_HEIGHT * dpr).round() as u32,
            ],
            label: format!(
                "{scenario} {} dpr={dpr}",
                if variant.is_empty() { "-" } else { variant }
            ),
            epoch: Instant::now(),
            viewport,
            root: None,
            scrolled: 0.0,
        }
    }

    /// Renders `frame` and says whether it rebuilt the tree first.
    fn frame(&mut self, gpu: &Gpu, frame: u64) -> (rfgui::view::viewport::RendererTestFrame, bool) {
        let (scenario, variant, n) = (self.scenario, self.variant, self.n);
        drive(&mut self.viewport, scenario, n, frame, &mut self.scrolled);
        let rebuild = self.root.is_none()
            || self
                .viewport
                .with_ui_runtime(|| peek_state_dirty().needs_rebuild());
        if rebuild {
            #[cfg(feature = "phases")]
            phases::mark("rsx");
            self.root = Some(self.viewport.with_ui_runtime(|| {
                render_root(|| {
                    let content = match scenario {
                        "coverage" => rsx! { <Coverage /> },
                        "moves" => rsx! { <Moves /> },
                        "inside" => rsx! { <Inside /> },
                        "turns" => rsx! { <Turns /> },
                        _ => scenes::content(scenario, variant, n),
                    };
                    rsx! { <Root>{content}</Root> }
                })
            }));
        }
        let now = self.epoch + FRAME_INTERVAL * frame as u32;
        let output = self
            .viewport
            .render_rsx_offscreen_for_test(
                self.root.as_ref().unwrap(),
                gpu.device.clone(),
                gpu.queue.clone(),
                self.size,
                self.dpr,
                now,
            )
            .unwrap_or_else(|error| panic!("{} frame={frame}: {error}", self.label));
        let _ = self.viewport.drain_platform_requests();
        (output, rebuild)
    }
}

/// Ends a run. The next one starts from the same glyph atlas, so a subset of
/// scenes hashes as it does in a full run.
fn end(scene_run: SceneRun) {
    drop(scene_run);
    rfgui::view::render_pass::text_pass::clear_text_resources_cache();
}

/// The host input of `frame`, as `Host::frame` in `main.rs` gives it.
fn drive(viewport: &mut Viewport, scenario: &str, n: usize, frame: u64, scrolled: &mut f32) {
    match scenario {
        "list" => {
            let offset = scene::list_scroll_offset(frame, n);
            viewport.set_pointer_position_viewport(WINDOW_WIDTH / 2.0, WINDOW_HEIGHT / 2.0);
            viewport.dispatch_pointer_wheel_event_full(
                0.0,
                offset - *scrolled,
                WheelDeltaMode::Pixel,
                WheelPhase::Momentum,
            );
            *scrolled = offset;
        }
        "coverage" => {
            viewport.with_ui_runtime(|| global_state(|| Frame(0)).set(Frame(frame)));
            // The first frame has no layout to scroll or hover yet.
            if frame > 0 {
                let t = frame as f32;
                let arena = viewport.node_arena();
                let [outer, inner, carried] = coverage_scrollers(arena);
                set_scroll(arena, outer, 7.3 * t + 0.25);
                set_scroll(arena, inner, 3.7 * t + 0.5);
                set_scroll(arena, carried, 2.9 * t + 0.75);
                // Hovering must not matter to what the scrolling shows.
                let (x, y) = COVERAGE_HOVER;
                viewport.set_pointer_position_viewport(x, y);
                viewport.dispatch_pointer_move_event();
            }
        }
        _ => viewport.with_ui_runtime(|| global_state(|| Frame(0)).set(Frame(frame))),
    }
}

fn set_scroll(arena: &NodeArena, key: NodeKey, offset: f32) {
    let root = arena.root_for(key);
    let id = arena.get(key).unwrap().element.stable_id();
    assert!(set_scroll_offset_by_id(arena, root, id, (0.0, offset)));
}

/// 64-bit FNV-1a over little-endian 8-byte words, with the length mixed in.
/// Fixed constants: stable across builds and processes.
fn hash(bytes: &[u8]) -> u64 {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut state: u64 = 0xcbf2_9ce4_8422_2325 ^ bytes.len() as u64;
    let mut words = bytes.chunks_exact(8);
    for word in &mut words {
        state ^= u64::from_le_bytes(word.try_into().unwrap());
        state = state.wrapping_mul(PRIME);
    }
    for &byte in words.remainder() {
        state ^= u64::from(byte);
        state = state.wrapping_mul(PRIME);
    }
    state
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    fn new() -> Self {
        pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .expect("graphics adapter");
            eprintln!("pixel-dump adapter: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .expect("graphics device");
            Self { device, queue }
        })
    }

    /// Tightly packed RGBA rows of `texture`.
    fn read(&self, texture: &wgpu::Texture, [width, height]: [u32; 2]) -> Vec<u8> {
        let stride = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pixel-dump readback"),
            size: u64::from(stride * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll readback");
        receiver.recv().unwrap().expect("map readback");
        let data = buffer
            .slice(..)
            .get_mapped_range()
            .expect("mapped readback");
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        for row in data.chunks_exact(stride as usize) {
            out.extend_from_slice(&row[..width as usize * 4]);
        }
        drop(data);
        buffer.unmap();
        out
    }
}

// The coverage scene: what the benchmark scenes leave out, moving by
// fractional amounts every frame. Everything derives from the frame number.

const OUTER_SCROLL: (f32, f32) = (380.0, 320.0);
const INNER_SCROLL: (f32, f32) = (300.0, 140.0);
const CARRIED_SCROLL: (f32, f32) = (240.0, 70.0);
const OUTER_LEFT: f32 = 560.0;
const OUTER_TOP: f32 = 40.0;
/// A point over the outer scroller and outside the inner one.
const COVERAGE_HOVER: (f32, f32) = (OUTER_LEFT + 200.0, OUTER_TOP + 280.0);

/// The outer and inner scroll containers and the one the moving card carries.
/// The scene is Root > Coverage element > [card, transformed, outer scroller,
/// ...]; the inner scroller is the outer scroller's second child and the
/// carried one the card's sixth.
fn coverage_scrollers(arena: &NodeArena) -> [NodeKey; 3] {
    let root = arena.roots()[0];
    let coverage = arena.child_key_at(root, 0).expect("coverage element");
    let card = arena.child_key_at(coverage, 0).expect("card");
    let outer = arena.child_key_at(coverage, 2).expect("outer scroller");
    let inner = arena.child_key_at(outer, 1).expect("inner scroller");
    let carried = arena.child_key_at(card, 5).expect("carried scroller");
    for (key, size) in [
        (outer, OUTER_SCROLL),
        (inner, INNER_SCROLL),
        (carried, CARRIED_SCROLL),
    ] {
        let measured = arena.get(key).unwrap().element.measured_size();
        assert_eq!(measured, size, "the coverage scene changed shape");
    }
    [outer, inner, carried]
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::rgba(r, g, b, a)
}

fn shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new()
            .color(rgba(0, 0, 0, 150))
            .offset_y(5.0)
            .blur(14.0),
    ]
}

fn scroll_rows(count: usize, width: f32, prefix: &str) -> Vec<RsxNode> {
    (0..count)
        .map(|index| {
            let [r, g, b] = scene::palette(index);
            rsx! {
                <Element key={index} style={{
                    width: Length::px(width),
                    height: Length::px(26.0),
                    layout: Layout::flex().row(),
                    gap: Length::px(8.0),
                    padding: Padding::new().x(Length::px(6.0)),
                    background: if index % 2 == 0 { rgba(30, 34, 40, 255) } else { rgba(45, 50, 60, 255) },
                }}>
                    <Element style={{
                        width: Length::px(14.0),
                        height: Length::px(14.0),
                        border_radius: Length::px(7.0),
                        background: Color::rgb(r, g, b),
                    }} />
                    <Text>{format!("{prefix} row {index}")}</Text>
                </Element>
            }
        })
        .collect()
}

#[component]
fn Coverage() -> RsxNode {
    let t = scenes::frame() as f32;
    // A moving ancestor: everything inside moves with it.
    let card = rsx! {
        <Element style={{
            position: Position::absolute()
                .left(Length::px(24.0 + 3.37 * t))
                .top(Length::px(30.0 + 1.61 * t)),
            width: Length::px(420.0),
            layout: Layout::flow().column().no_wrap(),
            gap: Length::px(12.0),
            padding: Padding::uniform(Length::px(14.0)),
            background: Gradient::linear(SideOrCorner::Right)
                .stop(rgba(52, 60, 82, 255), None)
                .stop(rgba(84, 52, 90, 255), None),
            border: Border::uniform(Length::px(2.0), &rgba(140, 160, 220, 255)),
            border_radius: Length::px(14.0),
            box_shadow: shadow(),
        }}>
            <Text style={{ font_size: 18.0 }}>Moving card</Text>
            <Text>{format!("Frame {} text inside a moving container", t as u64)}</Text>
            // An opacity group with text and a rounded child.
            <Element style={{
                layout: Layout::flex().row(),
                gap: Length::px(10.0),
                padding: Padding::uniform(Length::px(8.0)),
                background: rgba(220, 120, 60, 255),
                border_radius: Length::px(6.0),
                opacity: 0.55,
            }}>
                <Element style={{
                    width: Length::px(40.0),
                    height: Length::px(24.0),
                    background: rgba(40, 160, 220, 255),
                    border_radius: Length::px(5.0),
                }} />
                <Text>Opacity group</Text>
            </Element>
            // A rounded clip whose oversized child moves inside it.
            <Element style={{
                width: Length::px(180.0),
                height: Length::px(90.0),
                border_radius: BorderRadius::uniform(Length::px(22.0)),
                border: Border::uniform(Length::px(3.0), &rgba(240, 240, 240, 255)),
                background: rgba(20, 24, 30, 255),
            }}>
                <Element style={{
                    position: Position::absolute()
                        .left(Length::px(-30.0 - 2.13 * t))
                        .top(Length::px(-20.0 + 0.77 * t)),
                    width: Length::px(260.0),
                    height: Length::px(160.0),
                    padding: Padding::new().top(Length::px(40.0)).left(Length::px(36.0)),
                    color: rgba(20, 20, 20, 255),
                    background: Gradient::linear(Angle::deg(35.0))
                        .stop(rgba(250, 200, 60, 255), None)
                        .stop(rgba(60, 200, 120, 255), None)
                        .stop(rgba(60, 90, 240, 255), None),
                }}>
                    <Text>Clipped text that runs past the rounded corners</Text>
                </Element>
            </Element>
            // An inline run with a decorated span in the middle of the text.
            <Element>
                <Text>Inline text with a </Text>
                <Element style={{
                    padding: Padding::new().x(Length::px(5.0)),
                    background: rgba(90, 60, 150, 255),
                    border: Border::uniform(Length::px(1.0), &rgba(220, 200, 255, 255)),
                    border_radius: Length::px(4.0),
                }}>
                    <Text>decorated span</Text>
                </Element>
                <Text> that wraps onto a second line of the card</Text>
            </Element>
            // A scroll container the card carries along, scrolled every frame.
            <Element style={{
                width: Length::px(CARRIED_SCROLL.0),
                height: Length::px(CARRIED_SCROLL.1),
                layout: Layout::flow().column().no_wrap(),
                scroll_direction: ScrollDirection::Vertical,
                background: rgba(24, 40, 44, 255),
                border_radius: Length::px(6.0),
            }}>
                {scroll_rows(10, 220.0, "Carried")}
            </Element>
            <TextArea content="Text area in the moving card" style={{
                width: Length::px(260.0),
                height: Length::px(34.0),
            }} />
        </Element>
    };
    // A transformed element: translate, rotate and scale all change.
    let transformed = rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(120.0)).top(Length::px(470.0)),
            width: Length::px(220.0),
            height: Length::px(90.0),
            padding: Padding::uniform(Length::px(10.0)),
            background: rgba(60, 140, 110, 255),
            border: Border::uniform(Length::px(2.0), &rgba(200, 255, 220, 255)),
            border_radius: Length::px(10.0),
            box_shadow: shadow(),
            transform: Transform::new([
                Translate::xy(Length::px(1.29 * t), Length::px(-0.83 * t)),
                Rotate::z(Angle::deg(4.0 + 1.7 * t)),
                Scale::uniform(1.0 + 0.013 * t),
            ]),
        }}>
            <Text>Transformed text</Text>
        </Element>
    };
    // An outer scroll container, scrolled by the host every frame, holding a
    // nested scroll container and content taller than itself.
    let scroller = rsx! {
        <Element style={{
            position: Position::absolute()
                .left(Length::px(OUTER_LEFT))
                .top(Length::px(OUTER_TOP)),
            width: Length::px(OUTER_SCROLL.0),
            height: Length::px(OUTER_SCROLL.1),
            layout: Layout::flow().column().no_wrap(),
            gap: Length::px(6.0),
            padding: Padding::uniform(Length::px(8.0)),
            scroll_direction: ScrollDirection::Vertical,
            background: rgba(26, 28, 34, 255),
            border_radius: Length::px(8.0),
        }}>
            <Element style={{
                width: Length::px(340.0),
                height: Length::px(30.0),
                background: rgba(70, 80, 110, 255),
                border_radius: Length::px(6.0),
            }}>
                <Text>Scrolled header</Text>
            </Element>
            <Element style={{
                width: Length::px(INNER_SCROLL.0),
                height: Length::px(INNER_SCROLL.1),
                layout: Layout::flow().column().no_wrap(),
                scroll_direction: ScrollDirection::Vertical,
                background: rgba(50, 40, 40, 255),
                border: Border::uniform(Length::px(1.0), &rgba(200, 120, 120, 255)),
            }}>
                {scroll_rows(16, 280.0, "Inner")}
            </Element>
            // A rotated element with a shadow that scrolls with the content.
            <Element style={{
                width: Length::px(150.0),
                height: Length::px(40.0),
                padding: Padding::uniform(Length::px(8.0)),
                background: rgba(150, 70, 90, 255),
                border_radius: Length::px(8.0),
                box_shadow: shadow(),
                transform: Transform::new([Rotate::z(Angle::deg(-6.0))]),
            }}>
                <Text>Scrolled, rotated</Text>
            </Element>
            {scroll_rows(24, 340.0, "Outer")}
        </Element>
    };
    // A static panel whose absolutely positioned badge moves by itself.
    let badge_panel = rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(560.0)).top(Length::px(400.0)),
            width: Length::px(380.0),
            height: Length::px(160.0),
            background: rgba(36, 40, 48, 255),
            border: Border::uniform(Length::px(1.0), &rgba(90, 100, 120, 255)),
        }}>
            <Text>Static panel</Text>
            <Element style={{
                position: Position::absolute()
                    .left(Length::px(10.0 + 6.71 * t))
                    .top(Length::px(30.0 + 2.29 * t)),
                width: Length::px(96.0),
                height: Length::px(36.0),
                padding: Padding::uniform(Length::px(6.0)),
                background: rgba(229, 192, 123, 255),
                border_radius: Length::px(18.0),
                box_shadow: shadow(),
                color: rgba(30, 30, 30, 255),
            }}>
                <Text>Badge</Text>
            </Element>
        </Element>
    };
    rsx! {
        <Element style={{ width: Length::percent(100.0), height: Length::percent(100.0) }}>
            {card}
            {transformed}
            {scroller}
            {badge_panel}
        </Element>
    }
}

// The moves scene: ways an element's position changes between frames, alone
// and together with other changes. Everything derives from the frame number
// and nothing from input or elapsed time, so `--fresh` renders the same
// frames.

fn label(text: String) -> RsxNode {
    rsx! { <Text>{text}</Text> }
}

fn plate(left: f32, top: f32, width: f32, height: f32, color: Color, child: RsxNode) -> RsxNode {
    rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(left)).top(Length::px(top)),
            width: Length::px(width),
            height: Length::px(height),
            padding: Padding::uniform(Length::px(4.0)),
            background: color,
            border_radius: Length::px(6.0),
        }}>
            {child}
        </Element>
    }
}

#[component]
fn Moves() -> RsxNode {
    let frame = scenes::frame();
    let t = frame as f32;
    // Leaves the viewport on the right, comes back in from the left.
    let walker_x = -140.0 + ((frame * 373) % 1560) as f32;
    // Moves on even frames, recolors on odd ones, resizes every third.
    let alternator_x = 40.0 + 23.5 * (frame / 2) as f32;
    let alternator_shade = 80 + 30 * (frame.div_ceil(2) % 5) as u8;
    let alternator_width = 90.0 + 12.0 * (frame / 3) as f32;
    // Moves, rests, moves again.
    let stepper_steps = match frame {
        0..=3 => frame,
        4..=7 => 3,
        _ => frame - 4,
    };
    // Static siblings of the movers; one changes its text once.
    let siblings: Vec<RsxNode> = (0..6)
        .map(|index| {
            let [r, g, b] = scene::palette(index);
            let text = if index == 2 && frame >= 5 {
                "Changed".to_string()
            } else {
                format!("Still {index}")
            };
            rsx! {
                <Element key={index} style={{
                    position: Position::absolute()
                        .left(Length::px(40.0 + 150.0 * index as f32))
                        .top(Length::px(20.0)),
                    width: Length::px(130.0),
                    height: Length::px(34.0),
                    padding: Padding::uniform(Length::px(6.0)),
                    background: Color::rgb(r / 2, g / 2, b / 2),
                }}>
                    {label(text)}
                </Element>
            }
        })
        .collect();
    // A moving parent whose child moves against it, holding an opacity
    // group in flow.
    let nested = rsx! {
        <Element style={{
            position: Position::absolute()
                .left(Length::px(60.0 + 2.5 * t))
                .top(Length::px(300.0 + 1.25 * t)),
            width: Length::px(320.0),
            height: Length::px(150.0),
            background: rgba(40, 60, 90, 255),
            border: Border::uniform(Length::px(2.0), &rgba(120, 170, 230, 255)),
            box_shadow: shadow(),
        }}>
            <Text>Moving parent</Text>
            <Element style={{
                position: Position::absolute()
                    .left(Length::px(200.0 - 14.5 * t))
                    .top(Length::px(50.0 + 3.75 * t)),
                width: Length::px(110.0),
                height: Length::px(60.0),
                layout: Layout::flow().column().no_wrap(),
                padding: Padding::uniform(Length::px(6.0)),
                background: rgba(200, 90, 60, 255),
                border_radius: Length::px(8.0),
            }}>
                <Text>Child</Text>
                <Element style={{
                    width: Length::px(70.0),
                    height: Length::px(18.0),
                    background: rgba(250, 230, 120, 255),
                    opacity: 0.7,
                }}>
                    <Text style={{ font_size: 10.0 }}>Group</Text>
                </Element>
            </Element>
        </Element>
    };
    // A rounded clip its child crosses: inside, straddling, outside.
    let clip = rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(460.0)).top(Length::px(300.0)),
            width: Length::px(200.0),
            height: Length::px(120.0),
            background: rgba(24, 28, 34, 255),
            border_radius: BorderRadius::uniform(Length::px(18.0)),
            border: Border::uniform(Length::px(2.0), &rgba(230, 230, 230, 255)),
        }}>
            {plate(-150.0 + 41.0 * t, 30.0, 110.0, 50.0, rgba(90, 200, 140, 255), label("Crossing".to_string()))}
        </Element>
    };
    // A transformed element whose own left edge also moves.
    let transformed = rsx! {
        <Element style={{
            position: Position::absolute()
                .left(Length::px(720.0 + 9.5 * t))
                .top(Length::px(300.0)),
            width: Length::px(150.0),
            height: Length::px(70.0),
            padding: Padding::uniform(Length::px(8.0)),
            background: rgba(120, 90, 190, 255),
            border_radius: Length::px(10.0),
            transform: Transform::new([
                Translate::xy(Length::px(0.0), Length::px(4.5 * t)),
                Rotate::z(Angle::deg(8.0)),
            ]),
        }}>
            <Text>Moved and turned</Text>
        </Element>
    };
    // A flow container that moves; its wrapped text stays the same.
    let paragraph = rsx! {
        <Element style={{
            position: Position::absolute()
                .left(Length::px(60.0 + 0.75 * t))
                .top(Length::px(520.0 - 6.25 * t)),
            width: Length::px(260.0),
            padding: Padding::uniform(Length::px(10.0)),
            background: rgba(50, 50, 56, 255),
        }}>
            <Text>A paragraph that wraps over several lines while its container moves by a fraction of a pixel</Text>
        </Element>
    };
    rsx! {
        <Element style={{ width: Length::percent(100.0), height: Length::percent(100.0) }}>
            {siblings}
            {plate(walker_x, 80.0, 120.0, 40.0, rgba(97, 175, 239, 255), label("Walker".to_string()))}
            {plate(
                alternator_x,
                140.0,
                alternator_width,
                40.0,
                Color::rgb(alternator_shade, 120, 200 - alternator_shade / 2),
                label("Alternator".to_string()),
            )}
            {plate(
                40.0 + 31.25 * stepper_steps as f32,
                200.0,
                110.0,
                40.0,
                rgba(152, 195, 121, 255),
                label(format!("Step {stepper_steps}")),
            )}
            {nested}
            {clip}
            {transformed}
            {paragraph}
        </Element>
    }
}

// The inside scene: elements that move inside containers whose own paint
// depends on where their children are. The containers stay where they are,
// at whole pixels. Like `moves`, everything derives from the frame number.

fn panel(left: f32, top: f32, title: &str, style_child: RsxNode) -> RsxNode {
    rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(left)).top(Length::px(top)),
            width: Length::px(300.0),
            height: Length::px(170.0),
            background: rgba(30, 34, 42, 255),
            border: Border::uniform(Length::px(1.0), &rgba(90, 100, 120, 255)),
        }}>
            <Text>{title.to_string()}</Text>
            {style_child}
        </Element>
    }
}

#[component]
fn Inside() -> RsxNode {
    let frame = scenes::frame();
    let t = frame as f32;
    // Rests on frames 3 to 5.
    let paused = match frame {
        0..=2 => frame,
        3..=5 => 2,
        _ => frame - 3,
    } as f32;
    let mover = |left: f32, top: f32, text: &str| {
        plate(
            left,
            top,
            90.0,
            34.0,
            rgba(229, 192, 123, 255),
            label(text.to_string()),
        )
    };
    // An opacity group that stays, around a child that moves.
    let group = rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(40.0)).top(Length::px(40.0)),
            width: Length::px(300.0),
            height: Length::px(170.0),
            background: rgba(60, 90, 140, 255),
            opacity: 0.8,
        }}>
            <Text>Opacity group</Text>
            {mover(10.0 + 13.3 * t, 40.0 + 6.7 * paused, "In group")}
        </Element>
    };
    // A scroll container whose content grows as a child moves down.
    let scroller = panel(
        380.0,
        40.0,
        "Scroller",
        rsx! {
            <Element style={{
                position: Position::absolute().left(Length::px(10.0)).top(Length::px(30.0)),
                width: Length::px(280.0),
                height: Length::px(130.0),
                background: rgba(20, 22, 28, 255),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <Element style={{ width: Length::px(200.0), height: Length::px(220.0), background: rgba(50, 60, 50, 255) }} />
                {mover(20.0 + 4.5 * t, 10.0 + 31.5 * t, "Pushes")}
            </Element>
        },
    );
    // A rotated container that stays, around a child that moves.
    let turned = rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(720.0)).top(Length::px(40.0)),
            width: Length::px(300.0),
            height: Length::px(170.0),
            background: rgba(90, 60, 120, 255),
            transform: Transform::new([Rotate::z(Angle::deg(6.0))]),
        }}>
            <Text>Turned</Text>
            {mover(10.0 + 11.25 * paused, 50.0 + 5.5 * t, "In turned")}
        </Element>
    };
    // A flow column: one row grows and pushes the rows below it, while an
    // absolute child moves over them.
    let grows = 20.0 + 9.5 * (frame / 4) as f32;
    let rows: Vec<RsxNode> = (0..4)
        .map(|index| {
            let [r, g, b] = scene::palette(index);
            rsx! {
                <Element key={index} style={{
                    width: Length::px(200.0),
                    height: Length::px(if index == 1 { grows } else { 20.0 }),
                    background: Color::rgb(r / 2, g / 2, b / 2),
                }}>
                    <Text style={{ font_size: 10.0 }}>{format!("Row {index}")}</Text>
                </Element>
            }
        })
        .collect();
    let flow = panel(
        40.0,
        250.0,
        "Flow",
        rsx! {
            <Element style={{
                position: Position::absolute().left(Length::px(10.0)).top(Length::px(30.0)),
                width: Length::px(280.0),
                layout: Layout::flow().column().no_wrap(),
            }}>
                {rows}
                {mover(150.0 - 7.75 * t, 5.0 + 4.25 * t, "Over rows")}
            </Element>
        },
    );
    // Insets that change which edges place the box, and insets on both
    // sides that size it.
    let anchored = if frame < 6 {
        Position::absolute()
            .left(Length::px(10.0 + 8.5 * t))
            .top(Length::px(30.0))
    } else {
        Position::absolute()
            .right(Length::px(10.0 + 8.5 * t))
            .bottom(Length::px(70.0))
    };
    let edges = panel(
        380.0,
        250.0,
        "Edges",
        rsx! {
            <Element style={{
                position: anchored,
                width: Length::px(80.0),
                height: Length::px(30.0),
                background: rgba(224, 108, 117, 255),
            }}>
                <Text>Edge</Text>
            </Element>
            <Element style={{
                position: Position::absolute()
                    .left(Length::px(10.0 + 6.25 * t))
                    .right(Length::px(10.0 + 3.5 * paused))
                    .top(Length::px(110.0)),
                height: Length::px(30.0),
                background: rgba(86, 182, 194, 255),
            }}>
                <Text>Stretched</Text>
            </Element>
        },
    );
    // A parent that rests while its child keeps moving, and the reverse,
    // inside a rounded clip.
    let relay = rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(720.0)).top(Length::px(250.0)),
            width: Length::px(300.0),
            height: Length::px(170.0),
            background: rgba(24, 28, 34, 255),
            border_radius: BorderRadius::uniform(Length::px(16.0)),
        }}>
            <Element style={{
                position: Position::absolute()
                    .left(Length::px(20.0 + 17.5 * paused))
                    .top(Length::px(30.0)),
                width: Length::px(160.0),
                height: Length::px(110.0),
                background: rgba(70, 80, 100, 255),
            }}>
                <Text>Carrier</Text>
                {mover(10.0 + 9.75 * (frame / 2) as f32, 40.0 + 2.5 * t, "Rider")}
            </Element>
        </Element>
    };
    rsx! {
        <Element style={{ width: Length::percent(100.0), height: Length::percent(100.0) }}>
            {group}
            {scroller}
            {turned}
            {flow}
            {edges}
            {relay}
        </Element>
    }
}

// The turns scene: transforms that change between frames, alone and together
// with other changes. Every box sits at whole pixels and only its transform
// carries it elsewhere. Like `moves`, everything derives from the frame
// number.

fn turned(left: f32, top: f32, color: Color, transform: Transform, child: RsxNode) -> RsxNode {
    rsx! {
        <Element style={{
            position: Position::absolute().left(Length::px(left)).top(Length::px(top)),
            width: Length::px(130.0),
            height: Length::px(70.0),
            padding: Padding::uniform(Length::px(6.0)),
            background: color,
            border_radius: Length::px(8.0),
            transform: transform,
        }}>
            {child}
        </Element>
    }
}

#[component]
fn Turns() -> RsxNode {
    let frame = scenes::frame();
    let t = frame as f32;
    // Rests on frames 3 to 5.
    let paused = match frame {
        0..=2 => frame,
        3..=5 => 2,
        _ => frame - 3,
    } as f32;
    let shift = |x: f32, y: f32| Translate::xy(Length::px(x), Length::px(y));
    // Carried by a translation, out of the viewport and back.
    let carried_x = -200.0 + ((frame * 419) % 1700) as f32;
    // Turns on even frames, recolors on odd ones.
    let alternating = 80 + 30 * (frame.div_ceil(2) % 5) as u8;
    // A transform that comes and goes.
    let sometimes = if (4..8).contains(&frame) {
        Transform::new([Rotate::z(Angle::deg(12.0))])
    } else {
        Transform::default()
    };
    // A turning parent around a child with a transform of its own, and a
    // parent that stays turned around a child whose transform changes.
    let nested = |left: f32, outer: Transform, inner: Transform, title: &str| {
        rsx! {
            <Element style={{
                position: Position::absolute().left(Length::px(left)).top(Length::px(330.0)),
                width: Length::px(260.0),
                height: Length::px(150.0),
                background: rgba(36, 44, 60, 255),
                border: Border::uniform(Length::px(2.0), &rgba(120, 170, 230, 255)),
                transform: outer,
            }}>
                <Text>{title.to_string()}</Text>
                {turned(60.0, 50.0, rgba(200, 120, 60, 255), inner, label("Inner".to_string()))}
            </Element>
        }
    };
    rsx! {
        <Element style={{ width: Length::percent(100.0), height: Length::percent(100.0) }}>
            {turned(
                40.0,
                30.0,
                rgba(97, 175, 239, 255),
                Transform::new([shift(carried_x, 0.0)]),
                label("Carried".to_string()),
            )}
            {turned(
                40.0,
                130.0,
                rgba(152, 195, 121, 255),
                Transform::new([Rotate::z(Angle::deg(7.5 * paused))]),
                label("Turning".to_string()),
            )}
            {turned(
                240.0,
                130.0,
                rgba(229, 192, 123, 255),
                Transform::new([Scale::uniform(1.0 + 0.04 * t)]),
                label("Growing".to_string()),
            )}
            {turned(
                460.0,
                130.0,
                Color::rgb(alternating, 110, 190),
                Transform::new([Rotate::z(Angle::deg(9.0 * (frame / 2) as f32))]),
                label(format!("Step {}", frame / 3)),
            )}
            {turned(680.0, 130.0, rgba(198, 120, 221, 255), sometimes, label("Sometimes".to_string()))}
            <Element style={{
                position: Position::absolute().left(Length::px(900.0)).top(Length::px(130.0)),
                width: Length::px(130.0),
                height: Length::px(70.0),
                background: rgba(86, 182, 194, 255),
                transform: Transform::new([Rotate::z(Angle::deg(15.0))]),
                transform_origin: if frame < 6 {
                    TransformOrigin::center()
                } else {
                    TransformOrigin::percent(0.0, 0.0)
                },
            }}>
                <Text>Origin</Text>
            </Element>
            {nested(
                40.0,
                Transform::new([Rotate::z(Angle::deg(-2.5 * t))]),
                Transform::new([shift(20.0, 0.0), Rotate::z(Angle::deg(10.0))]),
                "Parent turns",
            )}
            {nested(
                360.0,
                Transform::new([Rotate::z(Angle::deg(5.0))]),
                Transform::new([shift(6.5 * t, 2.25 * paused)]),
                "Child shifts",
            )}
            <Element style={{
                position: Position::absolute().left(Length::px(700.0)).top(Length::px(330.0)),
                width: Length::px(260.0),
                height: Length::px(150.0),
                background: rgba(24, 28, 34, 255),
                border_radius: BorderRadius::uniform(Length::px(16.0)),
                opacity: 0.85,
                transform: Transform::new([shift(3.0 * t, 0.0), Rotate::z(Angle::deg(1.5 * t))]),
            }}>
                <Text>Clip, opacity and turn</Text>
                {plate(150.0 + 9.5 * t, 60.0, 90.0, 40.0, rgba(224, 108, 117, 255), label("Rider".to_string()))}
            </Element>
        </Element>
    }
}
