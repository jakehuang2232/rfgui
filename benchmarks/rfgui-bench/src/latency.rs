//! `bench-latency`: how long one operation on a dashboard takes, from its
//! input event until the GPU has finished the frame that shows the result.
//! Offscreen, so nothing of a window, a compositor or vsync is in it. See
//! `../README.md`.

mod dashboard;
mod offscreen;

use bench_harness::{WINDOW_HEIGHT, WINDOW_WIDTH, process_work};
use dashboard::{Dashboard, at};
use offscreen::{Gpu, hash};
use rfgui::platform::input::{Key, Modifiers};
use rfgui::platform::{
    PlatformKeyEvent, PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind,
    PlatformWheelEvent, PointerType, WheelDeltaMode, WheelPhase,
};
use rfgui::time::{Duration, Instant};
use rfgui::ui::{RsxNode, batch_state_updates, peek_state_dirty, render_root, rsx};
use rfgui::view::Viewport;
use rfgui::view::viewport::RendererTestFrame;
use std::path::PathBuf;

const DEFAULT_ROWS: [usize; 4] = [30, 300, 1000, 3000];
const DEFAULT_SAMPLES: usize = 40;
/// Round trips before the measured ones.
const WARMUP: usize = 5;
/// The result of an operation has to be on screen within this many frames.
const MAX_FRAMES: usize = 5;
/// Frames after an operation in which what it started, such as a fading
/// scrollbar, has to end.
const MAX_SETTLE: usize = 600;
const REST: Duration = Duration::from_secs(5);
const FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

type Point = (f32, f32);

#[derive(Clone, Copy)]
enum Input {
    Move(Point),
    /// The release that makes a click. The press comes before the clock starts.
    Click(Point),
    /// Types a character into whatever has focus.
    Type(&'static str),
    Backspace,
    /// One wheel event of this many pixels over a row.
    Wheel(f32),
    /// Resizes the window to this width.
    Width(f32),
}

struct Operation {
    name: &'static str,
    /// Clicked once, long before the measurement.
    focus: Option<Point>,
    /// What the two directions are called, and their input. The second undoes
    /// the first.
    ways: [(&'static str, Input); 2],
}

fn operations() -> Vec<Operation> {
    let operation = |name, ways| Operation {
        name,
        focus: None,
        ways,
    };
    let there_and_back =
        |there, back, point| [(there, Input::Click(point)), (back, Input::Click(point))];
    vec![
        operation(
            "hover-row",
            [
                ("down", Input::Move(at::row(6))),
                ("up", Input::Move(at::row(5))),
            ],
        ),
        operation(
            "hover-nav",
            [
                ("down", Input::Move(at::nav(4))),
                ("up", Input::Move(at::nav(3))),
            ],
        ),
        Operation {
            name: "type",
            focus: Some(at::toolbar(1)),
            ways: [("insert", Input::Type("x")), ("delete", Input::Backspace)],
        },
        operation("select", there_and_back("on", "off", at::row(4))),
        operation("menu", there_and_back("open", "close", at::toolbar(3))),
        operation(
            "scroll",
            [("down", Input::Wheel(120.0)), ("up", Input::Wheel(-120.0))],
        ),
        operation(
            "sort",
            there_and_back("sort", "restore", at::amount_header()),
        ),
        operation("filter", there_and_back("on", "off", at::toolbar(2))),
        Operation {
            name: "search",
            focus: Some(at::toolbar(0)),
            ways: [
                ("hide-all", Input::Type("~")),
                ("restore", Input::Backspace),
            ],
        },
        operation(
            "page",
            [
                ("away", Input::Click(at::nav(1))),
                ("back", Input::Click(at::nav(0))),
            ],
        ),
        operation(
            "resize",
            [
                ("narrow", Input::Width(WINDOW_WIDTH - 100.0)),
                ("widen", Input::Width(WINDOW_WIDTH)),
            ],
        ),
    ]
}

struct Options {
    rows: Vec<usize>,
    samples: usize,
    only: Vec<String>,
    dpr: f32,
    json: Option<PathBuf>,
    png_dir: Option<PathBuf>,
}

fn usage() -> ! {
    eprintln!(
        "usage: bench-latency [--rows N]... [--samples K] [--op NAME]... [--dpr D] \
         [--json FILE] [--png-dir DIR]"
    );
    std::process::exit(2);
}

fn options() -> Options {
    let mut options = Options {
        rows: Vec::new(),
        samples: DEFAULT_SAMPLES,
        only: Vec::new(),
        dpr: 2.0,
        json: None,
        png_dir: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().unwrap_or_else(|| usage());
        match flag.as_str() {
            "--rows" => options.rows.push(value.parse().unwrap_or_else(|_| usage())),
            "--samples" => options.samples = value.parse().unwrap_or_else(|_| usage()),
            "--op" => options.only.push(value),
            "--dpr" => options.dpr = value.parse().unwrap_or_else(|_| usage()),
            "--json" => options.json = Some(value.into()),
            "--png-dir" => options.png_dir = Some(value.into()),
            _ => usage(),
        }
    }
    if options.rows.is_empty() {
        options.rows = DEFAULT_ROWS.to_vec();
    }
    let known = operations();
    if options.samples == 0
        || options
            .only
            .iter()
            .any(|only| !known.iter().any(|operation| operation.name == only))
    {
        usage();
    }
    options
}

/// One dashboard in one viewport.
struct Page<'a> {
    gpu: &'a Gpu,
    n: usize,
    dpr: f32,
    width: f32,
    /// Animation time. It runs ahead of the clock while frames that would be
    /// apart on screen follow each other at once.
    now: Instant,
    /// Keeps `now` on the clock. A caret blinks from the time of the last key,
    /// so ahead of the clock it would be on or off at random.
    on_clock: bool,
    viewport: Viewport,
    root: Option<RsxNode>,
}

impl<'a> Page<'a> {
    fn new(gpu: &'a Gpu, n: usize, dpr: f32, on_clock: bool) -> Self {
        let mut viewport = Viewport::new();
        viewport.set_host_focus(true);
        let mut page = Self {
            gpu,
            n,
            dpr,
            width: WINDOW_WIDTH,
            now: Instant::now(),
            on_clock,
            viewport,
            root: None,
        };
        page.settle();
        page
    }

    fn size(&self) -> [u32; 2] {
        [self.width, WINDOW_HEIGHT].map(|logical| (logical * self.dpr).round() as u32)
    }

    /// Builds if state asks for it, as a host does, and submits one frame.
    fn submit(&mut self) -> RendererTestFrame {
        self.now = if self.on_clock {
            Instant::now()
        } else {
            (self.now + FRAME_INTERVAL).max(Instant::now())
        };
        let (n, now, size, dpr) = (self.n, self.now, self.size(), self.dpr);
        let (viewport, root) = (&mut self.viewport, &mut self.root);
        let (device, queue) = (self.gpu.device.clone(), self.gpu.queue.clone());
        let output = batch_state_updates(|| {
            if root.is_none() || viewport.with_ui_runtime(|| peek_state_dirty().needs_rebuild()) {
                *root =
                    Some(viewport.with_ui_runtime(|| render_root(|| rsx! { <Dashboard n={n} /> })));
            }
            viewport.render_rsx_offscreen_for_test(
                root.as_ref().unwrap(),
                device,
                queue,
                size,
                dpr,
                now,
            )
        })
        .unwrap_or_else(|error| panic!("render: {error}"));
        self.viewport.flush_platform();
        assert_eq!(
            self.viewport.omitted_paint_count_for_test(),
            0,
            "the renderer left something out"
        );
        output
    }

    fn wait(&self) {
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll frame");
    }

    fn frame(&mut self) {
        let output = self.submit();
        self.wait();
        self.viewport
            .return_offscreen_texture_for_test(output.texture);
    }

    fn pixels(&mut self) -> Vec<u8> {
        let output = self.submit();
        let rgba = self.gpu.read(&output.texture, self.size());
        self.viewport
            .return_offscreen_texture_for_test(output.texture);
        rgba
    }

    /// Frames until nothing asks for another.
    fn settle(&mut self) {
        for _ in 0..MAX_SETTLE {
            self.frame();
            if !self.viewport.redraw_requested() && !self.viewport.is_animating() {
                return;
            }
        }
        panic!("still animating after {MAX_SETTLE} frames");
    }

    /// Lets what waits on a timer, such as hiding a scrollbar, happen.
    fn rest(&mut self) {
        self.now += REST;
        self.settle();
    }

    fn pointer(&mut self, kind: PlatformPointerEventKind) {
        self.viewport.dispatch_app_pointer(&PlatformPointerEvent {
            kind,
            pointer_id: 0,
            pointer_type: PointerType::Mouse,
            pressure: 0.0,
        });
    }

    fn move_to(&mut self, (x, y): Point) {
        // The frame of a window delivers a move; this harness has no such frame.
        self.viewport.set_pointer_position_viewport(x, y);
        self.viewport.dispatch_pointer_move_event();
    }

    fn click(&mut self, point: Point) {
        self.prepare(Input::Click(point));
        self.apply(Input::Click(point));
        self.settle();
    }

    /// Everything about `input` that comes before the event to measure.
    fn prepare(&mut self, input: Input) {
        match input {
            Input::Click(point) => {
                self.move_to(point);
                self.settle();
                self.pointer(PlatformPointerEventKind::Down(PlatformPointerButton::Left));
                self.settle();
            }
            Input::Wheel(_) => {
                self.move_to(at::row(4));
                self.settle();
            }
            _ => {}
        }
    }

    /// The event to measure.
    fn apply(&mut self, input: Input) {
        match input {
            Input::Move(point) => self.move_to(point),
            Input::Click(_) => {
                self.pointer(PlatformPointerEventKind::Up(PlatformPointerButton::Left))
            }
            Input::Type(text) => self.key(Key::KeyX, Some(text)),
            Input::Backspace => self.key(Key::Backspace, None),
            Input::Wheel(delta_y) => {
                self.viewport.dispatch_app_wheel(&PlatformWheelEvent {
                    delta_x: 0.0,
                    delta_y,
                    position: at::row(4),
                    modifiers: Modifiers::default(),
                    delta_mode: WheelDeltaMode::Pixel,
                    phase: WheelPhase::Momentum,
                    timestamp: Instant::now(),
                });
            }
            Input::Width(width) => self.width = width,
        }
    }

    fn key(&mut self, key: Key, text: Option<&str>) {
        for pressed in [true, false] {
            self.viewport.dispatch_app_key(
                &PlatformKeyEvent {
                    key,
                    characters: text.map(Into::into),
                    modifiers: Modifiers::default(),
                    repeat: false,
                    is_composing: false,
                    pressed,
                    timestamp: Instant::now(),
                },
                text.filter(|_| pressed),
            );
        }
    }
}

#[derive(Default)]
struct Samples {
    /// Until the GPU was done, in milliseconds.
    done: Vec<f64>,
    /// Until the frame was submitted.
    submitted: Vec<f64>,
    /// Millions of instructions of the whole process.
    instructions: Vec<f64>,
}

fn percentile(values: &[f64], percent: usize) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(sorted.len() * percent).div_ceil(100) - 1]
}

/// Applies `input` with the pixels read back, and returns how many frames it
/// took until they changed and what they were then.
fn check(page: &mut Page, name: &str, input: Input) -> (usize, u64) {
    page.rest();
    page.prepare(input);
    let before = hash(&page.pixels());
    page.apply(input);
    let (frames, shown) = (1..=MAX_FRAMES)
        .map(|frame| (frame, hash(&page.pixels())))
        .find(|(_, pixels)| *pixels != before)
        .unwrap_or_else(|| panic!("{name}: no change on screen within {MAX_FRAMES} frames"));
    page.settle();
    if hash(&page.pixels()) != shown {
        eprintln!(
            "{} {name}: went on changing after the measured frame",
            page.n
        );
    }
    (frames, shown)
}

fn measure(page: &mut Page, input: Input, frames: usize, samples: &mut Samples) {
    page.prepare(input);
    let work = process_work().0;
    let start = Instant::now();
    page.apply(input);
    for _ in 1..frames {
        page.frame();
    }
    let output = page.submit();
    let submitted = start.elapsed();
    page.wait();
    let done = start.elapsed();
    let work = process_work().0 - work;
    page.viewport
        .return_offscreen_texture_for_test(output.texture);
    samples.done.push(done.as_secs_f64() * 1e3);
    samples.submitted.push(submitted.as_secs_f64() * 1e3);
    samples.instructions.push(work as f64 / 1e6);
    page.settle();
}

fn save(page: &mut Page, dir: &Option<PathBuf>, name: &str) {
    let Some(dir) = dir else { return };
    let rgba = page.pixels();
    let [width, height] = page.size();
    let path = dir.join(format!("{}-{name}.png", page.n));
    image::save_buffer(path, &rgba, width, height, image::ColorType::Rgba8).expect("write PNG");
}

fn main() {
    let options = options();
    if let Some(dir) = &options.png_dir {
        std::fs::create_dir_all(dir).expect("create --png-dir");
    }
    let gpu = Gpu::new();
    let mut json = Vec::new();
    println!(
        "{:>5} {:>6} {:<10} {:<9} {:>6} {:>8} {:>8} {:>8} {:>9}",
        "rows", "nodes", "operation", "way", "frames", "p50 ms", "p95 ms", "cpu p50", "p50 Minstr"
    );
    for &n in &options.rows {
        for operation in operations() {
            if !options.only.is_empty() && !options.only.iter().any(|only| only == operation.name) {
                continue;
            }
            let mut page = Page::new(&gpu, n, options.dpr, operation.focus.is_some());
            let nodes = page.viewport.node_arena().len();
            if let Some(point) = operation.focus {
                page.click(point);
            }
            let ways = operation.ways;
            // From here on, applying the first way makes a difference.
            if let Input::Move(point) = ways[1].1 {
                page.move_to(point);
                page.settle();
            }
            let checks = ways.map(|(way, input)| {
                let name = format!("{}-{way}", operation.name);
                let (frames, pixels) = check(&mut page, &name, input);
                save(&mut page, &options.png_dir, &name);
                (frames, pixels)
            });
            let frames = checks.map(|(frames, _)| frames);
            let mut samples: [Samples; 2] = Default::default();
            for round in 0..WARMUP + options.samples {
                if round == WARMUP {
                    samples = Default::default();
                }
                for (way, (_, input)) in ways.into_iter().enumerate() {
                    measure(&mut page, input, frames[way], &mut samples[way]);
                }
            }
            // The same operation still does the same thing.
            for ((way, input), (_, pixels)) in ways.into_iter().zip(checks) {
                let name = format!("{}-{way}", operation.name);
                if check(&mut page, &name, input).1 != pixels {
                    eprintln!("{n} {name}: the pixels differ from those of the first time");
                }
            }
            for (way, (name, _)) in ways.into_iter().enumerate() {
                let (frames, samples) = (frames[way], &samples[way]);
                let [p50, p95] = [50, 95].map(|percent| percentile(&samples.done, percent));
                let cpu = percentile(&samples.submitted, 50);
                let instructions = percentile(&samples.instructions, 50);
                println!(
                    "{n:>5} {nodes:>6} {:<10} {name:<9} {frames:>6} {p50:>8.2} {p95:>8.2} {cpu:>8.2} {instructions:>9.1}",
                    operation.name,
                );
                json.push(format!(
                    "{{\"rows\":{n},\"nodes\":{nodes},\"operation\":\"{}\",\"way\":\"{name}\",\
                     \"frames\":{frames},\"p50_ms\":{p50:.4},\"p95_ms\":{p95:.4},\
                     \"cpu_p50_ms\":{cpu:.4},\"p50_minstr\":{instructions:.4}}}",
                    operation.name,
                ));
            }
        }
    }
    if let Some(path) = &options.json {
        std::fs::write(path, json.join("\n") + "\n").expect("write --json");
    }
}
