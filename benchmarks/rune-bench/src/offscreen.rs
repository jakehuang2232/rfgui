//! Renders a scenario without a window and reports what one frame cost, as
//! `bench-pixel-dump --measure` does for RFGUI. See `../README.md`.

mod scenes;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use bench_harness::{Config, WINDOW_HEIGHT, WINDOW_WIDTH};
use rune::render::{Gpu, Offscreen, Renderer, OFFSCREEN_FORMAT};
use rune::{App, AppSpec, Env};
use scenes::State;

const FRAME_INTERVAL: f64 = 1.0 / 60.0;

static FRAMES: AtomicU64 = AtomicU64::new(0);

fn usage() -> ! {
    eprintln!(
        "usage: bench-rune-offscreen --scene NAME[:VARIANT] [--n N] [--frames K] [--warmup W] \
         [--dpr D] [--png FILE]"
    );
    std::process::exit(2);
}

fn main() {
    let (mut scene, mut n, mut frames, mut warmup, mut dpr, mut png) =
        (String::new(), 0, 300_u64, 60_u64, 2.0_f32, None);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().unwrap_or_else(|| usage());
        match flag.as_str() {
            "--scene" => scene = value,
            "--n" => n = value.parse().unwrap_or_else(|_| usage()),
            "--frames" => frames = value.parse().unwrap_or_else(|_| usage()),
            "--warmup" => warmup = value.parse().unwrap_or_else(|_| usage()),
            "--dpr" => dpr = value.parse().unwrap_or_else(|_| usage()),
            "--png" => png = Some(value),
            _ => usage(),
        }
    }
    if scene.is_empty() || frames == 0 {
        usage();
    }
    let (scenario, variant) = scene.split_once(':').unwrap_or((&scene, ""));
    if n == 0 {
        n = bench_harness::scene::default_n(scenario);
    }
    let config = Config {
        framework: "rune",
        scenario: scenario.into(),
        n,
        variant: variant.into(),
        seconds: 0.0,
        warmup_frames: warmup,
    };

    let gpu = Gpu::headless();
    eprintln!("bench-rune-offscreen adapter: {:?}", gpu.adapter.get_info());
    let size = (WINDOW_WIDTH, WINDOW_HEIGHT);
    let mut spec = AppSpec::without_init("bench-rune-offscreen", size, scenes::view);
    spec.poll = Some(scenes::poll);
    let mut runtime = App::new(spec)
        .with_state(State::new(&config, || {
            FRAMES.fetch_add(1, Ordering::Relaxed)
        }))
        .headless_runtime(size, Env::new(true, dpr));
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(
        &gpu.device,
        (WINDOW_WIDTH * dpr).round() as u32,
        (WINDOW_HEIGHT * dpr).round() as u32,
    );

    let mut start = None;
    for frame in 0..warmup + frames {
        if frame == warmup {
            start = Some((bench_harness::process_work(), Instant::now()));
        }
        runtime.frame(if frame == 0 { 0.0 } else { FRAME_INTERVAL });
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut runtime);
        // The frame's GPU work finishes before the next one is submitted.
        gpu.device
            .poll(rune_gpu::PollType::wait_indefinitely())
            .expect("poll frame");
    }
    let ((instructions, cycles), started) = start.expect("measured frames");
    let elapsed = started.elapsed();
    let (instructions_end, cycles_end) = bench_harness::process_work();
    assert_eq!(
        FRAMES.load(Ordering::Relaxed),
        warmup + frames,
        "every frame advances the scene once"
    );
    let per_frame = |total: u64| total as f64 / frames as f64 / 1e6;
    println!(
        "{scenario} {} dpr={dpr} n={n} frames={frames} minstr/frame={:.3} mcycles/frame={:.3} \
         ms/frame={:.3}",
        if variant.is_empty() { "-" } else { variant },
        per_frame(instructions_end - instructions),
        per_frame(cycles_end - cycles),
        elapsed.as_secs_f64() * 1e3 / frames as f64,
    );
    if let Some(path) = png {
        let rgba = target.read(&gpu.device);
        rune::render::write_png(path.as_ref(), target.width, target.height, &rgba)
            .expect("write --png");
    }
}
