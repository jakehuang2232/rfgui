//! P6.1. Keep clocks and sample storage in the native benchmark host.
use rfgui::time::Instant;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write;

struct Mark {
    phase: &'static str,
    wall: Instant,
    cpu_ns: u64,
    thread_ns: Option<u64>,
}

#[derive(Default)]
struct Capture {
    presented: bool,
    compact: bool,
    width: u32,
    height: u32,
    timed: bool,
    active: bool,
    marks: Vec<Mark>,
    frames: usize,
    invalid_frames: usize,
    builds: usize,
    submits: usize,
    presents: usize,
    frame_counts: [usize; 3],
    surface_forwarding: bool,
}

pub fn set_surface(compact: bool, width: u32, height: u32) {
    CAPTURE.with_borrow_mut(|c| {
        c.compact = compact;
        c.width = width;
        c.height = height;
    });
}

pub fn set_surface_forwarding(enabled: bool) {
    CAPTURE.with_borrow_mut(|c| c.surface_forwarding = enabled);
}

thread_local! {
    static CAPTURE: RefCell<Capture> = RefCell::new(Capture {
        timed: std::env::var("BENCH_PHASES").as_deref() != Ok("0"),
        marks: Vec::with_capacity(32768),
        ..Capture::default()
    });
}

pub fn enter(phase: &'static str) {
    CAPTURE.with_borrow_mut(|c| {
        if phase == "present" {
            c.presented = true;
        }
        if !c.active {
            return;
        }
        match phase {
            "build" => c.frame_counts[0] += 1,
            "submit" => c.frame_counts[1] += 1,
            "present" => c.frame_counts[2] += 1,
            _ => {}
        }
        if c.timed {
            c.marks.push(Mark {
                phase,
                wall: Instant::now(),
                cpu_ns: bench_harness::process_cpu_ns(),
                thread_ns: bench_harness::thread_cpu_ns(),
            });
        }
    });
}

pub fn has_presented() -> bool {
    CAPTURE.with_borrow(|c| c.presented)
}

pub fn boundary(wall: Instant, cpu_ns: u64) {
    CAPTURE.with_borrow_mut(|c| {
        if c.active {
            let [builds, submits, presents] = std::mem::take(&mut c.frame_counts);
            c.frames += 1;
            c.builds += builds;
            c.submits += submits;
            c.presents += presents;
            let expected_builds = usize::from(bench_harness::config().variant == "move");
            if submits != 1 || presents != 1 || builds != expected_builds {
                c.invalid_frames += 1;
            }
        }
        c.active = true;
        if c.timed {
            c.marks.push(Mark {
                phase: "tick",
                wall,
                cpu_ns,
                thread_ns: bench_harness::thread_cpu_ns(),
            });
        }
    });
}

pub fn finish() -> Option<String> {
    Some(CAPTURE.with_borrow(report))
}

fn report(c: &Capture) -> String {
    let mut out = format!(
        "{{\"compact\":{},\"surface_forwarding\":{},\"surface_px\":[{},{}],\"timed\":{},\"frames\":{},\"invalid_frames\":{},\"builds\":{},\"submits\":{},\"presents\":{},\"phases\":{{",
        c.compact,
        c.surface_forwarding,
        c.width,
        c.height,
        c.timed,
        c.frames,
        c.invalid_frames,
        c.builds,
        c.submits,
        c.presents,
    );
    // Sum repeated visits (e.g. execute around surface acquisition) per
    // interval. A phase absent on a given frame contributes zero.
    let mut samples = BTreeMap::new();
    let have_thread_clock = c.marks.iter().all(|mark| mark.thread_ns.is_some());
    let mut frame = 0;
    for pair in c.marks.windows(2) {
        let (start, end) = (&pair[0], &pair[1]);
        let name = if start.phase == "tick" {
            "host"
        } else {
            start.phase
        };
        let (cpu, wall, thread) = samples
            .entry(name)
            .or_insert_with(|| (vec![0.; c.frames], vec![0.; c.frames], 0.0));
        if let (Some(a), Some(b)) = (start.thread_ns, end.thread_ns) {
            *thread += (b - a) as f64 / 1e6;
        }
        cpu[frame] += (end.cpu_ns - start.cpu_ns) as f64 / 1e6;
        wall[frame] += (end.wall - start.wall).as_secs_f64() * 1000.;
        if end.phase == "tick" {
            frame += 1;
        }
    }
    for (index, (name, (mut cpu, wall, thread))) in samples.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        cpu.sort_by(f64::total_cmp);
        let mean = |values: &[f64]| values.iter().sum::<f64>() / c.frames as f64;
        let rank = |percent: usize| (c.frames * percent).div_ceil(100) - 1;
        let thread_mean = if have_thread_clock {
            format!("{:.6}", thread / c.frames as f64)
        } else {
            String::from("null")
        };
        write!(out, "\"{name}\":{{\"cpu_mean_ms\":{:.6},\"cpu_p50_ms\":{:.6},\"cpu_p95_ms\":{:.6},\"wall_mean_ms\":{:.6},\"thread_mean_ms\":{thread_mean}}}",
            mean(&cpu), cpu[rank(50)], cpu[rank(95)], mean(&wall)).unwrap();
    }
    out.push_str("}}");
    out
}
